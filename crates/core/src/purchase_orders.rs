//! Purchase orders (#115): goods asked of a supplier, priced like an invoice and posting
//! nothing. Until they arrive, an open order's quantities show on the item as incoming.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::currency::Rate;
use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, Result};
use crate::items::{BasisPoints, Quantity};
use crate::ledger::Piastres;
use crate::purchases::{
    assert_postable, document_rate, find_supplier, price_purchase, PurchaseLineInput, PurchaseMoney,
};
use crate::shares::next_number;
use crate::stock::{active_warehouse, StockOnHand, WarehouseQuantity};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderInput {
    pub date: IsoDate,
    pub supplier_id: i64,
    /** Where the goods are expected; a goods receipt may take them into another. */
    pub warehouse_id: i64,
    /** The supplier's quotation or our own request number. */
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub notes: String,
    /** EGP per unit of the supplier's currency, in millionths; required when they bill in another currency. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /** In the supplier's currency, VAT-exclusive. Serials, if sent, are ignored: an order moves no stock. */
    pub lines: Vec<PurchaseLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderLine {
    pub line_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    pub unit: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub quantity: Quantity,
    pub unit_price: Piastres,
    pub net: Piastres,
    pub vat_rate: BasisPoints,
    pub vat: Piastres,
    /** Taken in on goods receipts so far, in thousandths of the line's unit. */
    pub received: Quantity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrder {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub warehouse_id: i64,
    pub reference: String,
    pub notes: String,
    pub currency: String,
    pub rate: Rate,
    /**
     * "open", "partly_received" or "received" while open; once cancelled, "cancelled" if
     * nothing came in, else "closed" (the rest was cancelled).
     */
    pub status: String,
    pub prepared_by: String,
    /** In the order's currency. */
    pub net: Piastres,
    pub vat: Piastres,
    pub total: Piastres,
    pub lines: Vec<PurchaseOrderLine>,
}

/** Checks the order and writes its lines; the order row itself is the caller's. */
fn write_lines(
    conn: &Connection,
    order_id: i64,
    input: &PurchaseOrderInput,
    money: &PurchaseMoney,
) -> Result<()> {
    let lines: Vec<PurchaseLineInput> = input
        .lines
        .iter()
        .map(|l| PurchaseLineInput {
            serials: None,
            ..l.clone()
        })
        .collect();
    let priced = price_purchase(conn, &input.date, &lines, Some(money))?;
    for l in &priced.lines {
        conn.execute(
            "INSERT INTO purchase_order_lines (order_id, item_id, unit, quantity, base_quantity, unit_price, net, vat_rate, vat)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                order_id,
                l.line.item_id,
                l.line.unit,
                l.line.quantity,
                l.base_quantity,
                l.line.unit_price,
                l.line.net,
                l.line.vat_rate,
                l.line.vat
            ],
        )?;
    }
    Ok(())
}

/** The supplier, currency and rate of a valid order. */
fn checked(conn: &Connection, input: &PurchaseOrderInput) -> Result<(String, Rate)> {
    assert_iso_date(&input.date)?;
    let supplier = find_supplier(conn, input.supplier_id)?;
    assert_postable(&supplier)?;
    active_warehouse(conn, input.warehouse_id)?;
    if input.lines.is_empty() {
        return refuse("invoice_needs_lines", "An order needs at least one line");
    }
    let rate = document_rate(&supplier, input.rate)?;
    Ok((supplier.currency, rate))
}

/** Saves a new order; its number. */
pub fn save_purchase_order(
    conn: &Connection,
    input: &PurchaseOrderInput,
    user_id: i64,
) -> Result<i64> {
    let (currency, rate) = checked(conn, input)?;
    let number = next_number(conn, "purchase_orders")?;
    conn.execute(
        "INSERT INTO purchase_orders (number, date, supplier_id, warehouse_id, reference, notes, currency, rate, user_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            number,
            input.date,
            input.supplier_id,
            input.warehouse_id,
            input.reference.trim(),
            input.notes.trim(),
            currency,
            rate,
            user_id
        ],
    )?;
    let id = conn.last_insert_rowid();
    let money = PurchaseMoney {
        currency,
        rate: rate as f64,
    };
    write_lines(conn, id, input, &money)?;
    Ok(number)
}

/** The id of an open order, refusing a missing, cancelled or fully received one. */
pub fn open_order(conn: &Connection, number: i64) -> Result<i64> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, status FROM purchase_orders WHERE number = ?",
            [number],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => refuse(
            "order_not_found",
            format!("No purchase order number {number}"),
        ),
        Some((_, status)) if status != "open" => refuse(
            "order_not_open",
            format!("Purchase order {number} is {status}"),
        ),
        Some((id, _)) if still_expected(conn, id)? == 0 => refuse(
            "order_not_open",
            format!("Purchase order {number} is fully received"),
        ),
        Some((id, _)) => Ok(id),
    }
}

/** Base units the order's lines still expect. */
fn still_expected(conn: &Connection, order_id: i64) -> Result<Quantity> {
    Ok(conn.query_row(
        &format!("SELECT COALESCE(SUM(l.base_quantity - {RECEIVED_BASE}), 0) FROM purchase_order_lines l WHERE l.order_id = ?"),
        [order_id],
        |r| r.get(0),
    )?)
}

/** What goods receipts have taken from order line `l`, in base units. */
const RECEIVED_BASE: &str =
    "(SELECT COALESCE(SUM(k.base_quantity), 0) FROM goods_receipt_kept k WHERE k.order_line_id = l.id)";
/** The same, in the line's unit. */
const RECEIVED: &str =
    "(SELECT COALESCE(SUM(k.quantity), 0) FROM goods_receipt_kept k WHERE k.order_line_id = l.id)";

/** Replaces an open order's details and lines, keeping its number. */
pub fn update_purchase_order(
    conn: &Connection,
    number: i64,
    input: &PurchaseOrderInput,
) -> Result<()> {
    let id = open_order(conn, number)?;
    let received: i64 = conn.query_row(
        "SELECT COUNT(*) FROM goods_receipts WHERE order_id = ? AND voided_on IS NULL",
        [id],
        |r| r.get(0),
    )?;
    if received > 0 {
        return refuse(
            "order_has_receipts",
            format!("Goods have been received on purchase order {number}"),
        );
    }
    let (currency, rate) = checked(conn, input)?;
    conn.execute(
        "UPDATE purchase_orders SET date = ?, supplier_id = ?, warehouse_id = ?, reference = ?, notes = ?, currency = ?, rate = ?
          WHERE id = ?",
        params![
            input.date,
            input.supplier_id,
            input.warehouse_id,
            input.reference.trim(),
            input.notes.trim(),
            currency,
            rate,
            id
        ],
    )?;
    conn.execute("DELETE FROM purchase_order_lines WHERE order_id = ?", [id])?;
    let money = PurchaseMoney {
        currency,
        rate: rate as f64,
    };
    write_lines(conn, id, input, &money)
}

/** Cancels an open order, or closes a part-received one: nothing more is expected from it. */
pub fn cancel_purchase_order(conn: &Connection, number: i64) -> Result<()> {
    let id = open_order(conn, number)?;
    conn.execute(
        "UPDATE purchase_orders SET status = 'cancelled' WHERE id = ?",
        [id],
    )?;
    Ok(())
}

const SELECT: &str = "
  SELECT o.id, o.number, o.date, o.supplier_id, s.name, o.warehouse_id, o.reference, o.notes,
         o.currency, o.rate, o.status, u.name
    FROM purchase_orders o
    JOIN suppliers s ON s.id = o.supplier_id
    JOIN users u ON u.id = o.user_id";

fn order_row(r: &Row) -> rusqlite::Result<PurchaseOrder> {
    Ok(PurchaseOrder {
        id: r.get(0)?,
        number: r.get(1)?,
        date: r.get(2)?,
        supplier_id: r.get(3)?,
        supplier_name: r.get(4)?,
        warehouse_id: r.get(5)?,
        reference: r.get(6)?,
        notes: r.get(7)?,
        currency: r.get(8)?,
        rate: r.get(9)?,
        status: r.get(10)?,
        prepared_by: r.get(11)?,
        net: 0,
        vat: 0,
        total: 0,
        lines: vec![],
    })
}

fn with_lines(conn: &Connection, mut o: PurchaseOrder) -> Result<PurchaseOrder> {
    o.lines = conn
        .prepare_cached(&format!(
            "SELECT l.id, l.item_id, i.name_ar, i.name_en, l.unit, u.name, l.quantity, l.unit_price, l.net, l.vat_rate, l.vat, {RECEIVED}
               FROM purchase_order_lines l
               JOIN items i ON i.id = l.item_id
               JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
              WHERE l.order_id = ? ORDER BY l.id"
        ))?
        .query_map([o.id], |r| {
            Ok(PurchaseOrderLine {
                line_id: r.get(0)?,
                item_id: r.get(1)?,
                name_ar: r.get(2)?,
                name_en: r.get(3)?,
                unit: r.get(4)?,
                unit_name: r.get(5)?,
                quantity: r.get(6)?,
                unit_price: r.get(7)?,
                net: r.get(8)?,
                vat_rate: r.get(9)?,
                vat: r.get(10)?,
                received: r.get(11)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let any = o.lines.iter().any(|l| l.received > 0);
    let all = o.lines.iter().all(|l| l.received >= l.quantity);
    o.status = match (o.status.as_str(), any, all) {
        ("cancelled", true, _) => "closed",
        ("cancelled", false, _) => "cancelled",
        (_, true, true) => "received",
        (_, true, false) => "partly_received",
        _ => "open",
    }
    .into();
    o.net = o.lines.iter().map(|l| l.net).sum();
    o.vat = o.lines.iter().map(|l| l.vat).sum();
    o.total = o.net + o.vat;
    Ok(o)
}

/** Every purchase order, newest first, cancelled ones too. */
pub fn list_purchase_orders(conn: &Connection) -> Result<Vec<PurchaseOrder>> {
    let rows = conn
        .prepare(&format!("{SELECT} ORDER BY o.number DESC"))?
        .query_map([], order_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|o| with_lines(conn, o)).collect()
}

pub fn find_purchase_order(conn: &Connection, number: i64) -> Result<PurchaseOrder> {
    let row = conn
        .query_row(&format!("{SELECT} WHERE o.number = ?"), [number], order_row)
        .optional()?;
    match row {
        Some(o) => with_lines(conn, o),
        None => refuse(
            "order_not_found",
            format!("No purchase order number {number}"),
        ),
    }
}

/** What open purchase orders still expect of an item, in base units, by the warehouse each names. */
pub fn incoming_stock(conn: &Connection, item_id: i64) -> Result<StockOnHand> {
    let by_warehouse: Vec<WarehouseQuantity> = conn
        .prepare_cached(
            &format!("SELECT o.warehouse_id, SUM(l.base_quantity - {RECEIVED_BASE})
               FROM purchase_order_lines l JOIN purchase_orders o ON o.id = l.order_id
              WHERE l.item_id = ? AND o.status = 'open'
              GROUP BY o.warehouse_id HAVING SUM(l.base_quantity - {RECEIVED_BASE}) > 0 ORDER BY o.warehouse_id"),
        )?
        .query_map([item_id], |r| {
            Ok(WarehouseQuantity {
                warehouse_id: r.get(0)?,
                quantity: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(StockOnHand {
        total: by_warehouse.iter().map(|w| w.quantity).sum(),
        by_warehouse,
    })
}
