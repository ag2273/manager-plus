//! Goods receipts (#116): what arrives against a purchase order. Stock enters at the order's
//! price (times its rate), posting Dr Stock, Cr Goods received not invoiced; the supplier is owed
//! nothing until their invoice comes.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::currency::{assert_rate, to_egp, Rate};
use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, Result};
use crate::items::{Quantity, ONE_BASE_UNIT};
use crate::ledger::{post_journal_entry, JournalEntryInput, JournalLine, Piastres};
use crate::money::reverse_entry;
use crate::num::{mul_div_round, safe_int};
use crate::purchase_orders::open_order;
use crate::purchases::{
    assert_postable, document_rate, find_supplier, price_purchase, PurchaseLineInput, PurchaseMoney,
};
use crate::serials::{issue_serials, receive_serials, serials_for, serials_on_line, Move};
use crate::shares::next_number;
use crate::stock::{
    account_by_role, active_warehouse, assert_quantity, held_in, insert_movement, to_base_quantity,
    NewMovement, UnitLine,
};

/** The stock movement and serial source of a receipt. */
pub const SOURCE: &str = "goods_receipt";
/** The stock movement, serial and journal source of a return note to the supplier. */
pub const RETURN_SOURCE: &str = "goods_receipt_return";
/** The stock movement and serial source of a voided receipt. */
pub const VOID_SOURCE: &str = "goods_receipt_void";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptLineInput {
    /** The purchase order line it takes from. */
    pub line_id: i64,
    /** In thousandths of the order line's unit. */
    pub quantity: f64,
    /** One per unit, for a serialised item. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serials: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptInput {
    pub date: IsoDate,
    pub order_number: i64,
    /** The warehouse the goods go into; the order's when left out. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warehouse_id: Option<i64>,
    /** The supplier's delivery note number. */
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub notes: String,
    /** EGP per unit of a foreign order's currency, in millionths; the order's when left out. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    pub lines: Vec<GoodsReceiptLineInput>,
}

/** A price on the supplier's invoice that differs from the order's, for one receipt line. */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptPriceInput {
    /** The goods receipt line. */
    pub line_id: i64,
    /** In the supplier's currency, VAT-exclusive, per unit of the line. */
    pub unit_price: f64,
}

/** A supplier's invoice for goods already received (#117). */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptInvoiceInput {
    pub date: IsoDate,
    /** Uninvoiced receipts of one supplier. */
    pub receipt_numbers: Vec<i64>,
    /** The supplier's own invoice number. */
    #[serde(default)]
    pub reference: String,
    /** EGP per unit of the supplier's currency, in millionths; required when they bill in another currency. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<f64>,
    /** Prices that differ from the order's; every other line is billed at the order price. */
    #[serde(default)]
    pub prices: Vec<ReceiptPriceInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptLine {
    pub line_id: i64,
    pub order_line_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    pub unit: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub quantity: Quantity,
    /** The order's price per unit of the line, in the supplier's currency. */
    pub unit_price: Piastres,
    /** In EGP, at the order's price and rate. */
    pub value: Piastres,
    /** Sent back to the supplier on return notes, in thousandths of the line's unit. */
    pub returned: Quantity,
    /** What those returns took out of stock, in EGP. */
    pub returned_value: Piastres,
    pub serials: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceipt {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub order_number: i64,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    pub reference: String,
    pub notes: String,
    pub currency: String,
    pub rate: Rate,
    pub received_by: String,
    /** In EGP, after returns. */
    pub value: Piastres,
    /** The purchase invoice that billed it, once the supplier's invoice is in. */
    pub invoice_id: Option<i64>,
    /** Set once the receipt is undone by a reversal. */
    pub voided_on: Option<IsoDate>,
    pub lines: Vec<GoodsReceiptLine>,
}

/** A line of a return note, against one goods receipt line. */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReturnLineInput {
    /** The goods receipt line. */
    pub line_id: i64,
    /** In thousandths of the line's unit. */
    pub quantity: f64,
    /** One per unit, for a serialised item; each received on that receipt. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serials: Option<Vec<String>>,
}

/** Goods sent back to the supplier from a receipt that is not invoiced yet (#119). */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptReturnInput {
    pub date: IsoDate,
    pub receipt_number: i64,
    #[serde(default)]
    pub reason: String,
    pub lines: Vec<ReturnLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptReturnLine {
    /** The goods receipt line it takes from. */
    pub receipt_line_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    pub unit: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub quantity: Quantity,
    /** In EGP, at the receipt's cost. */
    pub value: Piastres,
    pub serials: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GoodsReceiptReturn {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub receipt_number: i64,
    pub order_number: i64,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    pub reason: String,
    pub returned_by: String,
    /** In EGP. */
    pub value: Piastres,
    pub lines: Vec<GoodsReceiptReturnLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedNotInvoicedRow {
    pub receipt_number: i64,
    pub date: IsoDate,
    pub order_number: i64,
    pub supplier_id: i64,
    pub supplier_name: String,
    pub value: Piastres,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivedNotInvoiced {
    pub rows: Vec<ReceivedNotInvoicedRow>,
    /** Equals the credit balance of Goods received not invoiced. */
    pub total: Piastres,
}

struct OrderLine {
    item_id: i64,
    unit: String,
    quantity: Quantity,
    unit_price: Piastres,
    received: Quantity,
}

fn order_line(conn: &Connection, order_id: i64, line_id: i64) -> Result<OrderLine> {
    let line = conn
        .query_row(
            "SELECT l.item_id, l.unit, l.quantity, l.unit_price,
                    (SELECT COALESCE(SUM(k.quantity), 0) FROM goods_receipt_kept k WHERE k.order_line_id = l.id)
               FROM purchase_order_lines l WHERE l.id = ? AND l.order_id = ?",
            params![line_id, order_id],
            |r| {
                Ok(OrderLine {
                    item_id: r.get(0)?,
                    unit: r.get(1)?,
                    quantity: r.get(2)?,
                    unit_price: r.get(3)?,
                    received: r.get(4)?,
                })
            },
        )
        .optional()?;
    match line {
        Some(l) => Ok(l),
        None => refuse(
            "order_line_not_found",
            format!("Line {line_id} is not on this purchase order"),
        ),
    }
}

/** Takes goods in against an open purchase order; the receipt's number. */
pub fn save_goods_receipt(
    conn: &Connection,
    input: &GoodsReceiptInput,
    user_id: i64,
) -> Result<i64> {
    assert_iso_date(&input.date)?;
    let order_id = open_order(conn, input.order_number)?;
    let (default_warehouse, order_rate, currency, supplier_name): (i64, Rate, String, String) = conn.query_row(
        "SELECT o.warehouse_id, o.rate, o.currency, s.name FROM purchase_orders o JOIN suppliers s ON s.id = o.supplier_id WHERE o.id = ?",
        [order_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let rate = match input.rate {
        Some(r) => assert_rate(&currency, r)?,
        None => order_rate,
    };
    let warehouse_id = input.warehouse_id.unwrap_or(default_warehouse);
    active_warehouse(conn, warehouse_id)?;
    if input.lines.is_empty() {
        return refuse("receipt_needs_lines", "A receipt needs at least one line");
    }

    let number = next_number(conn, "goods_receipts")?;
    conn.execute(
        "INSERT INTO goods_receipts (number, date, order_id, warehouse_id, reference, notes, rate, user_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            number,
            input.date,
            order_id,
            warehouse_id,
            input.reference.trim(),
            input.notes.trim(),
            rate,
            user_id
        ],
    )?;
    let id = conn.last_insert_rowid();
    let mut total: Piastres = 0;
    for given in &input.lines {
        let quantity = assert_quantity(given.quantity)?;
        let line = order_line(conn, order_id, given.line_id)?;
        if line.received + quantity > line.quantity {
            return refuse(
                "receipt_exceeds_order",
                format!(
                    "Line {} has {} left to receive",
                    given.line_id,
                    line.quantity - line.received
                ),
            );
        }
        let base_quantity = to_base_quantity(
            conn,
            &UnitLine {
                item_id: line.item_id,
                unit: line.unit.clone(),
                quantity: given.quantity,
                serials: None,
            },
        )?;
        let value = to_egp(
            mul_div_round(quantity, line.unit_price, ONE_BASE_UNIT),
            rate,
        );
        conn.execute(
            "INSERT INTO goods_receipt_lines (receipt_id, order_line_id, quantity, base_quantity, value)
             VALUES (?, ?, ?, ?, ?)",
            params![id, given.line_id, quantity, base_quantity, value],
        )?;
        let line_id = conn.last_insert_rowid();
        let serials = serials_for(conn, line.item_id, base_quantity, given.serials.as_deref())?;
        receive_serials(
            conn,
            line.item_id,
            &serials,
            &Move {
                date: &input.date,
                warehouse_id,
                source: SOURCE,
                source_id: id,
                line_id: Some(line_id),
            },
        )?;
        insert_movement(
            conn,
            NewMovement {
                date: &input.date,
                item_id: line.item_id,
                warehouse_id,
                quantity: base_quantity,
                value,
                source: SOURCE,
                source_id: id,
            },
        )?;
        total += value;
    }

    if total > 0 {
        let entry_id = post_journal_entry(
            conn,
            &JournalEntryInput {
                date: input.date.clone(),
                memo: format!(
                    "إذن استلام {number} من {supplier_name} (أمر شراء {})",
                    input.order_number
                ),
                lines: vec![
                    JournalLine::debit(account_by_role(conn, "stock")?, total),
                    JournalLine::credit(account_by_role(conn, "goods_received")?, total),
                ],
            },
            SOURCE,
        )?;
        conn.execute(
            "UPDATE goods_receipts SET entry_id = ? WHERE id = ?",
            params![entry_id, id],
        )?;
    }
    Ok(number)
}

const SELECT: &str = "
  SELECT r.id, r.number, r.date, o.number, o.supplier_id, s.name, r.warehouse_id, w.name,
         r.reference, r.notes, o.currency, r.rate, u.name,
         (SELECT x.purchase_invoice_id FROM goods_receipt_invoices x WHERE x.receipt_id = r.id), r.voided_on
    FROM goods_receipts r
    JOIN purchase_orders o ON o.id = r.order_id
    JOIN suppliers s ON s.id = o.supplier_id
    JOIN warehouses w ON w.id = r.warehouse_id
    JOIN users u ON u.id = r.user_id";

fn receipt_row(r: &Row) -> rusqlite::Result<GoodsReceipt> {
    Ok(GoodsReceipt {
        id: r.get(0)?,
        number: r.get(1)?,
        date: r.get(2)?,
        order_number: r.get(3)?,
        supplier_id: r.get(4)?,
        supplier_name: r.get(5)?,
        warehouse_id: r.get(6)?,
        warehouse_name: r.get(7)?,
        reference: r.get(8)?,
        notes: r.get(9)?,
        currency: r.get(10)?,
        rate: r.get(11)?,
        received_by: r.get(12)?,
        invoice_id: r.get(13)?,
        voided_on: r.get(14)?,
        value: 0,
        lines: vec![],
    })
}

fn with_lines(conn: &Connection, mut g: GoodsReceipt) -> Result<GoodsReceipt> {
    let lines: Vec<GoodsReceiptLine> = conn
        .prepare_cached(
            "SELECT g.id, g.order_line_id, l.item_id, i.name_ar, i.name_en, l.unit, u.name, g.quantity, l.unit_price, g.value,
                    (SELECT COALESCE(SUM(x.quantity), 0) FROM goods_receipt_return_lines x WHERE x.receipt_line_id = g.id),
                    (SELECT COALESCE(SUM(x.value), 0) FROM goods_receipt_return_lines x WHERE x.receipt_line_id = g.id)
               FROM goods_receipt_lines g
               JOIN purchase_order_lines l ON l.id = g.order_line_id
               JOIN items i ON i.id = l.item_id
               JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
              WHERE g.receipt_id = ? ORDER BY g.id",
        )?
        .query_map([g.id], |r| {
            Ok(GoodsReceiptLine {
                line_id: r.get(0)?,
                order_line_id: r.get(1)?,
                item_id: r.get(2)?,
                name_ar: r.get(3)?,
                name_en: r.get(4)?,
                unit: r.get(5)?,
                unit_name: r.get(6)?,
                quantity: r.get(7)?,
                unit_price: r.get(8)?,
                value: r.get(9)?,
                returned: r.get(10)?,
                returned_value: r.get(11)?,
                serials: vec![],
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    g.lines = lines
        .into_iter()
        .map(|mut l| {
            l.serials = serials_on_line(conn, SOURCE, g.id, l.line_id)?;
            Ok(l)
        })
        .collect::<Result<_>>()?;
    g.value = g.lines.iter().map(|l| l.value - l.returned_value).sum();
    Ok(g)
}

/** Every goods receipt, newest first. */
pub fn list_goods_receipts(conn: &Connection) -> Result<Vec<GoodsReceipt>> {
    let rows = conn
        .prepare(&format!("{SELECT} ORDER BY r.number DESC"))?
        .query_map([], receipt_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|g| with_lines(conn, g)).collect()
}

pub fn find_goods_receipt(conn: &Connection, number: i64) -> Result<GoodsReceipt> {
    let row = conn
        .query_row(
            &format!("{SELECT} WHERE r.number = ?"),
            [number],
            receipt_row,
        )
        .optional()?;
    match row {
        Some(g) => with_lines(conn, g),
        None => refuse(
            "goods_receipt_not_found",
            format!("No goods receipt number {number}"),
        ),
    }
}

/** Receipts whose goods are in stock but not yet on a supplier's invoice, oldest first. */
pub fn received_not_invoiced(conn: &Connection) -> Result<ReceivedNotInvoiced> {
    let rows: Vec<ReceivedNotInvoicedRow> = conn
        .prepare(
            "SELECT r.number, r.date, o.number, o.supplier_id, s.name, SUM(g.value)
               FROM goods_receipts r
               JOIN goods_receipt_kept g ON g.receipt_id = r.id
               JOIN purchase_orders o ON o.id = r.order_id
               JOIN suppliers s ON s.id = o.supplier_id
              WHERE r.id NOT IN (SELECT receipt_id FROM goods_receipt_invoices)
              GROUP BY r.id HAVING SUM(g.value) > 0 ORDER BY r.number",
        )?
        .query_map([], |r| {
            Ok(ReceivedNotInvoicedRow {
                receipt_number: r.get(0)?,
                date: r.get(1)?,
                order_number: r.get(2)?,
                supplier_id: r.get(3)?,
                supplier_name: r.get(4)?,
                value: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ReceivedNotInvoiced {
        total: rows.iter().map(|r| r.value).sum(),
        rows,
    })
}

/** A receipt's id, supplier, warehouse, invoice and void date. */
type ReceiptToBill = (i64, i64, i64, Option<i64>, Option<String>);

/** A receipt line as the supplier's invoice bills it. */
struct Billed {
    receipt_line_id: i64,
    item_id: i64,
    unit: String,
    quantity: Quantity,
    base_quantity: Quantity,
    unit_price: Piastres,
    value: Piastres,
    warehouse_id: i64,
}

/**
 * Posts a supplier's invoice for goods already received: Dr Goods received not invoiced (what the
 * receipts put in stock), Dr Input VAT, Cr Payables. A price or rate that differs from the order's
 * adjusts stock cost; the share of units already gone goes to cost of sales, as landed cost does.
 */
pub fn invoice_goods_receipts(
    conn: &Connection,
    input: &ReceiptInvoiceInput,
    user_id: i64,
) -> Result<i64> {
    assert_iso_date(&input.date)?;
    if input.receipt_numbers.is_empty() {
        return refuse(
            "invoice_needs_receipts",
            "An invoice from receipts needs at least one receipt",
        );
    }
    let mut supplier_id = None;
    let mut receipts: Vec<(i64, i64)> = Vec::new();
    for &number in &input.receipt_numbers {
        let row: Option<ReceiptToBill> = conn
            .query_row(
                "SELECT r.id, o.supplier_id, r.warehouse_id,
                        (SELECT x.purchase_invoice_id FROM goods_receipt_invoices x WHERE x.receipt_id = r.id), r.voided_on
                   FROM goods_receipts r JOIN purchase_orders o ON o.id = r.order_id WHERE r.number = ?",
                [number],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?;
        let Some((id, supplier, warehouse_id, invoiced, voided_on)) = row else {
            return refuse(
                "goods_receipt_not_found",
                format!("No goods receipt number {number}"),
            );
        };
        if voided_on.is_some() {
            return refuse(
                "goods_receipt_voided",
                format!("Goods receipt {number} is void"),
            );
        }
        if invoiced.is_some() || receipts.iter().any(|r| r.0 == id) {
            return refuse(
                "goods_receipt_invoiced",
                format!("Goods receipt {number} is already invoiced"),
            );
        }
        if supplier_id.is_some_and(|s| s != supplier) {
            return refuse(
                "receipt_supplier_differs",
                "The receipts are from different suppliers",
            );
        }
        supplier_id = Some(supplier);
        receipts.push((id, warehouse_id));
    }
    let supplier = find_supplier(conn, supplier_id.expect("at least one receipt"))?;
    assert_postable(&supplier)?;
    let rate = document_rate(&supplier, input.rate)?;

    let mut billed: Vec<Billed> = Vec::new();
    for &(receipt_id, warehouse_id) in &receipts {
        let rows: Vec<Billed> = conn
            .prepare_cached(
                "SELECT g.line_id, l.item_id, l.unit, g.quantity, g.base_quantity, l.unit_price, g.value
                   FROM goods_receipt_kept g JOIN purchase_order_lines l ON l.id = g.order_line_id
                  WHERE g.receipt_id = ? AND g.quantity > 0 ORDER BY g.line_id",
            )?
            .query_map([receipt_id], |r| {
                Ok(Billed {
                    receipt_line_id: r.get(0)?,
                    item_id: r.get(1)?,
                    unit: r.get(2)?,
                    quantity: r.get(3)?,
                    base_quantity: r.get(4)?,
                    unit_price: r.get(5)?,
                    value: r.get(6)?,
                    warehouse_id,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        billed.extend(rows);
    }
    for p in &input.prices {
        let Some(line) = billed.iter_mut().find(|b| b.receipt_line_id == p.line_id) else {
            return refuse(
                "line_not_found",
                format!("Line {} is not on these receipts", p.line_id),
            );
        };
        line.unit_price = match safe_int(p.unit_price).filter(|v| *v >= 0) {
            Some(v) => v,
            None => {
                return refuse(
                    "price_invalid",
                    format!("Unit price {} is not whole piastres", p.unit_price),
                )
            }
        };
    }

    if billed.is_empty() {
        return refuse(
            "invoice_total_zero",
            "Everything on these receipts went back",
        );
    }
    let lines: Vec<PurchaseLineInput> = billed
        .iter()
        .map(|b| PurchaseLineInput {
            item_id: b.item_id,
            unit: b.unit.clone(),
            quantity: b.quantity as f64,
            unit_price: b.unit_price as f64,
            serials: None,
        })
        .collect();
    let money = PurchaseMoney {
        currency: supplier.currency.clone(),
        rate: rate as f64,
    };
    let priced = price_purchase(conn, &input.date, &lines, Some(&money))?;
    let total_egp = priced.net_egp + priced.vat_egp;
    if total_egp == 0 {
        return refuse("invoice_total_zero", "The invoice total is zero");
    }

    // The difference from what the receipts put in stock: units still held carry it, units gone
    // since take their share to cost of sales.
    let mut held: HashMap<i64, Quantity> = HashMap::new();
    let mut split: Vec<(Piastres, Piastres)> = Vec::with_capacity(billed.len());
    for (b, p) in billed.iter().zip(&priced.lines) {
        let difference = p.net_egp - b.value;
        let left = match held.get(&b.item_id) {
            Some(&q) => q,
            None => conn
                .query_row(
                    "SELECT COALESCE(SUM(quantity), 0) FROM stock_movements WHERE item_id = ?",
                    [b.item_id],
                    |r| r.get::<_, i64>(0),
                )?
                .max(0),
        };
        let in_stock = left.min(b.base_quantity);
        held.insert(b.item_id, left - in_stock);
        let to_stock = if in_stock == b.base_quantity {
            difference
        } else {
            mul_div_round(difference, in_stock, b.base_quantity)
        };
        split.push((to_stock, difference - to_stock));
    }
    let to_stock: Piastres = split.iter().map(|s| s.0).sum();
    let to_cost_of_sales: Piastres = split.iter().map(|s| s.1).sum();
    let cleared: Piastres = billed.iter().map(|b| b.value).sum();

    let mut journal = Vec::new();
    if cleared > 0 {
        journal.push(JournalLine::debit(
            account_by_role(conn, "goods_received")?,
            cleared,
        ));
    }
    for (role, amount) in [
        ("stock", to_stock),
        ("cost_of_goods_sold", to_cost_of_sales),
    ] {
        match amount.signum() {
            1 => journal.push(JournalLine::debit(account_by_role(conn, role)?, amount)),
            -1 => journal.push(JournalLine::credit(account_by_role(conn, role)?, -amount)),
            _ => {}
        }
    }
    if priced.vat_egp > 0 {
        journal.push(JournalLine::debit(
            account_by_role(conn, "input_vat")?,
            priced.vat_egp,
        ));
    }
    journal.push(JournalLine {
        supplier_id: Some(supplier.id),
        foreign: (supplier.currency != "EGP").then_some((priced.net + priced.vat) as f64),
        ..JournalLine::credit(account_by_role(conn, "payables")?, total_egp)
    });
    let reference = input.reference.trim();
    let numbers = input
        .receipt_numbers
        .iter()
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join("، ");
    let suffix = if reference.is_empty() {
        String::new()
    } else {
        format!(" رقم {reference}")
    };
    let entry_id = post_journal_entry(
        conn,
        &JournalEntryInput {
            date: input.date.clone(),
            memo: format!(
                "فاتورة مشتريات {}{suffix} عن أذون الاستلام {numbers}",
                supplier.name
            ),
            lines: journal,
        },
        "purchase_invoice",
    )?;
    conn.execute(
        "INSERT INTO purchase_invoices (date, supplier_id, warehouse_id, reference, currency, rate, entry_id, user_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![input.date, supplier.id, receipts[0].1, reference, supplier.currency, rate, entry_id, user_id],
    )?;
    let id = conn.last_insert_rowid();
    for &(receipt_id, _) in &receipts {
        conn.execute(
            "INSERT INTO goods_receipt_invoices (receipt_id, purchase_invoice_id) VALUES (?, ?)",
            params![receipt_id, id],
        )?;
    }
    for ((b, p), &(to_stock, to_cost_of_sales)) in billed.iter().zip(&priced.lines).zip(&split) {
        conn.execute(
            "INSERT INTO purchase_invoice_lines (invoice_id, item_id, unit, quantity, unit_price, net, vat_rate, vat)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, p.line.item_id, p.line.unit, p.line.quantity, p.line.unit_price, p.line.net, p.line.vat_rate, p.line.vat],
        )?;
        conn.execute(
            "INSERT INTO purchase_invoice_receipt_lines (purchase_line_id, receipt_line_id, to_stock, to_cost_of_sales)
             VALUES (?, ?, ?, ?)",
            params![conn.last_insert_rowid(), b.receipt_line_id, to_stock, to_cost_of_sales],
        )?;
        // A value-only movement: no units move, the units held carry the difference.
        if to_stock != 0 {
            insert_movement(
                conn,
                NewMovement {
                    date: &input.date,
                    item_id: b.item_id,
                    warehouse_id: b.warehouse_id,
                    quantity: 0,
                    value: to_stock,
                    source: "purchase",
                    source_id: id,
                },
            )?;
        }
    }
    Ok(id)
}

/** A receipt as a return note or a void finds it. */
struct Standing {
    id: i64,
    date: IsoDate,
    warehouse_id: i64,
    order_number: i64,
    supplier_name: String,
    entry_id: Option<i64>,
}

/** A receipt that is neither void nor invoiced, refusing any other. */
fn standing_receipt(conn: &Connection, number: i64) -> Result<Standing> {
    let row: Option<(Standing, Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT r.id, r.date, r.warehouse_id, o.number, s.name, r.entry_id, r.voided_on,
                    (SELECT x.purchase_invoice_id FROM goods_receipt_invoices x WHERE x.receipt_id = r.id)
               FROM goods_receipts r JOIN purchase_orders o ON o.id = r.order_id
               JOIN suppliers s ON s.id = o.supplier_id WHERE r.number = ?",
            [number],
            |r| {
                Ok((
                    Standing {
                        id: r.get(0)?,
                        date: r.get(1)?,
                        warehouse_id: r.get(2)?,
                        order_number: r.get(3)?,
                        supplier_name: r.get(4)?,
                        entry_id: r.get(5)?,
                    },
                    r.get(6)?,
                    r.get(7)?,
                ))
            },
        )
        .optional()?;
    match row {
        None => refuse(
            "goods_receipt_not_found",
            format!("No goods receipt number {number}"),
        ),
        Some((_, Some(_), _)) => refuse(
            "goods_receipt_voided",
            format!("Goods receipt {number} is void"),
        ),
        Some((_, _, Some(_))) => refuse(
            "goods_receipt_invoiced",
            format!("Goods receipt {number} is already invoiced; use a debit note"),
        ),
        Some((receipt, None, None)) => Ok(receipt),
    }
}

fn not_before(date: &str, receipt: &Standing) -> Result<()> {
    if date < receipt.date.as_str() {
        return refuse(
            "date_range_invalid",
            format!("The date {date} is before the receipt's {}", receipt.date),
        );
    }
    Ok(())
}

/** What a receipt line still holds. */
struct Kept {
    item_id: i64,
    unit: String,
    quantity: Quantity,
    base_quantity: Quantity,
    value: Piastres,
}

/**
 * Sends goods from a receipt the supplier has not invoiced back to them, at the receipt's cost:
 * Dr Goods received not invoiced, Cr Stock. The quantity goes back on the order as not received
 * (it stays cancelled on a closed order). The return note's number.
 */
pub fn return_goods_receipt(
    conn: &Connection,
    input: &GoodsReceiptReturnInput,
    user_id: i64,
) -> Result<i64> {
    assert_iso_date(&input.date)?;
    let receipt = standing_receipt(conn, input.receipt_number)?;
    not_before(&input.date, &receipt)?;
    if input.lines.is_empty() {
        return refuse("return_needs_lines", "A return needs at least one line");
    }
    let number = next_number(conn, "goods_receipt_returns")?;
    conn.execute(
        "INSERT INTO goods_receipt_returns (number, date, receipt_id, reason, user_id) VALUES (?, ?, ?, ?, ?)",
        params![number, input.date, receipt.id, input.reason.trim(), user_id],
    )?;
    let id = conn.last_insert_rowid();
    let mut total: Piastres = 0;
    for given in &input.lines {
        let quantity = assert_quantity(given.quantity)?;
        let kept = conn
            .query_row(
                "SELECT l.item_id, l.unit, k.quantity, k.base_quantity, k.value
                   FROM goods_receipt_kept k JOIN purchase_order_lines l ON l.id = k.order_line_id
                  WHERE k.line_id = ? AND k.receipt_id = ?",
                params![given.line_id, receipt.id],
                |r| {
                    Ok(Kept {
                        item_id: r.get(0)?,
                        unit: r.get(1)?,
                        quantity: r.get(2)?,
                        base_quantity: r.get(3)?,
                        value: r.get(4)?,
                    })
                },
            )
            .optional()?;
        let Some(kept) = kept else {
            return refuse(
                "line_not_found",
                format!("Line {} is not on this receipt", given.line_id),
            );
        };
        if quantity > kept.quantity {
            return refuse(
                "return_exceeds_receipt",
                format!(
                    "Line {} has {} left to return",
                    given.line_id, kept.quantity
                ),
            );
        }
        // The last of a line takes what is left, so the receipt's cost comes out exactly.
        let (base_quantity, value) = if quantity == kept.quantity {
            (kept.base_quantity, kept.value)
        } else {
            (
                to_base_quantity(
                    conn,
                    &UnitLine {
                        item_id: kept.item_id,
                        unit: kept.unit.clone(),
                        quantity: given.quantity,
                        serials: None,
                    },
                )?,
                mul_div_round(kept.value, quantity, kept.quantity),
            )
        };
        if held_in(conn, kept.item_id, receipt.warehouse_id)? < base_quantity {
            return refuse(
                "stock_insufficient",
                format!("Not enough of item {} in the warehouse", kept.item_id),
            );
        }
        let serials = serials_for(conn, kept.item_id, base_quantity, given.serials.as_deref())?;
        let on_receipt = serials_on_line(conn, SOURCE, receipt.id, given.line_id)?;
        if let Some(stranger) = serials.iter().find(|s| !on_receipt.contains(s)) {
            return refuse(
                "serial_not_on_receipt",
                format!("Serial {stranger} did not come in on this receipt"),
            );
        }
        conn.execute(
            "INSERT INTO goods_receipt_return_lines (return_id, receipt_line_id, quantity, base_quantity, value)
             VALUES (?, ?, ?, ?, ?)",
            params![id, given.line_id, quantity, base_quantity, value],
        )?;
        let line_id = conn.last_insert_rowid();
        issue_serials(
            conn,
            kept.item_id,
            &serials,
            &Move {
                date: &input.date,
                warehouse_id: receipt.warehouse_id,
                source: RETURN_SOURCE,
                source_id: id,
                line_id: Some(line_id),
            },
        )?;
        insert_movement(
            conn,
            NewMovement {
                date: &input.date,
                item_id: kept.item_id,
                warehouse_id: receipt.warehouse_id,
                quantity: -base_quantity,
                value: -value,
                source: RETURN_SOURCE,
                source_id: id,
            },
        )?;
        total += value;
    }
    if total > 0 {
        let entry_id = post_journal_entry(
            conn,
            &JournalEntryInput {
                date: input.date.clone(),
                memo: format!(
                    "مرتجع {number} إلى {} من إذن استلام {} (أمر شراء {})",
                    receipt.supplier_name, input.receipt_number, receipt.order_number
                ),
                lines: vec![
                    JournalLine::debit(account_by_role(conn, "goods_received")?, total),
                    JournalLine::credit(account_by_role(conn, "stock")?, total),
                ],
            },
            RETURN_SOURCE,
        )?;
        conn.execute(
            "UPDATE goods_receipt_returns SET entry_id = ? WHERE id = ?",
            params![entry_id, id],
        )?;
    }
    Ok(number)
}

/** Every return note to a supplier, newest first. */
pub fn list_goods_receipt_returns(conn: &Connection) -> Result<Vec<GoodsReceiptReturn>> {
    let notes: Vec<GoodsReceiptReturn> = conn
        .prepare(
            "SELECT n.id, n.number, n.date, r.number, o.number, o.supplier_id, s.name, r.warehouse_id, w.name, n.reason, u.name
               FROM goods_receipt_returns n
               JOIN goods_receipts r ON r.id = n.receipt_id
               JOIN purchase_orders o ON o.id = r.order_id
               JOIN suppliers s ON s.id = o.supplier_id
               JOIN warehouses w ON w.id = r.warehouse_id
               JOIN users u ON u.id = n.user_id
              ORDER BY n.number DESC",
        )?
        .query_map([], |r| {
            Ok(GoodsReceiptReturn {
                id: r.get(0)?,
                number: r.get(1)?,
                date: r.get(2)?,
                receipt_number: r.get(3)?,
                order_number: r.get(4)?,
                supplier_id: r.get(5)?,
                supplier_name: r.get(6)?,
                warehouse_id: r.get(7)?,
                warehouse_name: r.get(8)?,
                reason: r.get(9)?,
                returned_by: r.get(10)?,
                value: 0,
                lines: vec![],
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    notes
        .into_iter()
        .map(|mut n| {
            let lines: Vec<(i64, GoodsReceiptReturnLine)> = conn
                .prepare_cached(
                    "SELECT x.id, x.receipt_line_id, l.item_id, i.name_ar, i.name_en, l.unit, u.name, x.quantity, x.value
                       FROM goods_receipt_return_lines x
                       JOIN goods_receipt_lines g ON g.id = x.receipt_line_id
                       JOIN purchase_order_lines l ON l.id = g.order_line_id
                       JOIN items i ON i.id = l.item_id
                       JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
                      WHERE x.return_id = ? ORDER BY x.id",
                )?
                .query_map([n.id], |r| {
                    Ok((
                        r.get(0)?,
                        GoodsReceiptReturnLine {
                            receipt_line_id: r.get(1)?,
                            item_id: r.get(2)?,
                            name_ar: r.get(3)?,
                            name_en: r.get(4)?,
                            unit: r.get(5)?,
                            unit_name: r.get(6)?,
                            quantity: r.get(7)?,
                            value: r.get(8)?,
                            serials: vec![],
                        },
                    ))
                })?
                .collect::<rusqlite::Result<_>>()?;
            n.lines = lines
                .into_iter()
                .map(|(line_id, mut l)| {
                    l.serials = serials_on_line(conn, RETURN_SOURCE, n.id, line_id)?;
                    Ok(l)
                })
                .collect::<Result<_>>()?;
            n.value = n.lines.iter().map(|l| l.value).sum();
            Ok(n)
        })
        .collect()
}

/**
 * Undoes a receipt with nothing invoiced or returned: its goods leave stock and its entry is
 * reversed on `date`. The receipt keeps its number, marked void, and the order expects the goods
 * again.
 */
pub fn void_goods_receipt(conn: &Connection, number: i64, date: &str) -> Result<()> {
    assert_iso_date(date)?;
    let receipt = standing_receipt(conn, number)?;
    not_before(date, &receipt)?;
    let returns: i64 = conn.query_row(
        "SELECT COUNT(*) FROM goods_receipt_returns WHERE receipt_id = ?",
        [receipt.id],
        |r| r.get(0),
    )?;
    if returns > 0 {
        return refuse(
            "goods_receipt_has_returns",
            format!("Goods receipt {number} has return notes"),
        );
    }
    let shipped: i64 = conn.query_row(
        "SELECT COUNT(*) FROM import_shipment_receipts WHERE receipt_id = ?",
        [receipt.id],
        |r| r.get(0),
    )?;
    if shipped > 0 {
        return refuse(
            "goods_receipt_in_shipment",
            format!("Goods receipt {number} is in an import shipment"),
        );
    }
    let lines: Vec<(i64, i64, Quantity, Piastres)> = conn
        .prepare(
            "SELECT g.id, l.item_id, g.base_quantity, g.value
               FROM goods_receipt_lines g JOIN purchase_order_lines l ON l.id = g.order_line_id
              WHERE g.receipt_id = ? ORDER BY g.id",
        )?
        .query_map([receipt.id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (line_id, item_id, base_quantity, value) in lines {
        if held_in(conn, item_id, receipt.warehouse_id)? < base_quantity {
            return refuse(
                "stock_insufficient",
                format!("Not enough of item {item_id} in the warehouse"),
            );
        }
        let serials = serials_on_line(conn, SOURCE, receipt.id, line_id)?;
        issue_serials(
            conn,
            item_id,
            &serials,
            &Move {
                date,
                warehouse_id: receipt.warehouse_id,
                source: VOID_SOURCE,
                source_id: receipt.id,
                line_id: Some(line_id),
            },
        )?;
        insert_movement(
            conn,
            NewMovement {
                date,
                item_id,
                warehouse_id: receipt.warehouse_id,
                quantity: -base_quantity,
                value: -value,
                source: VOID_SOURCE,
                source_id: receipt.id,
            },
        )?;
    }
    let reversal = match receipt.entry_id {
        Some(entry_id) => {
            let memo: String = conn.query_row(
                "SELECT memo FROM journal_entries WHERE id = ?",
                [entry_id],
                |r| r.get(0),
            )?;
            Some(reverse_entry(conn, entry_id, &memo, date)?)
        }
        None => None,
    };
    conn.execute(
        "UPDATE goods_receipts SET voided_on = ?, void_entry_id = ? WHERE id = ?",
        params![date, reversal, receipt.id],
    )?;
    Ok(())
}
