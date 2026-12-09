//! Goods receipts (#116): what arrives against a purchase order. Stock enters at the order's
//! price (times its rate), posting Dr Stock, Cr Goods received not invoiced; the supplier is owed
//! nothing until their invoice comes.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::currency::{to_egp, Rate};
use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, Result};
use crate::items::{Quantity, ONE_BASE_UNIT};
use crate::ledger::{post_journal_entry, JournalEntryInput, JournalLine, Piastres};
use crate::num::mul_div_round;
use crate::purchase_orders::open_order;
use crate::serials::{receive_serials, serials_for, serials_on_line, Move};
use crate::shares::next_number;
use crate::stock::{
    account_by_role, active_warehouse, assert_quantity, insert_movement, to_base_quantity,
    NewMovement, UnitLine,
};

/** The stock movement and serial source of a receipt. */
pub const SOURCE: &str = "goods_receipt";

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
    pub lines: Vec<GoodsReceiptLineInput>,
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
    /** In EGP, at the order's price and rate. */
    pub value: Piastres,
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
    /** In EGP. */
    pub value: Piastres,
    pub lines: Vec<GoodsReceiptLine>,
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
                    (SELECT COALESCE(SUM(g.quantity), 0) FROM goods_receipt_lines g WHERE g.order_line_id = l.id)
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
    let (default_warehouse, rate, supplier_name): (i64, Rate, String) = conn.query_row(
        "SELECT o.warehouse_id, o.rate, s.name FROM purchase_orders o JOIN suppliers s ON s.id = o.supplier_id WHERE o.id = ?",
        [order_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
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
         r.reference, r.notes, o.currency, r.rate, u.name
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
        value: 0,
        lines: vec![],
    })
}

fn with_lines(conn: &Connection, mut g: GoodsReceipt) -> Result<GoodsReceipt> {
    let lines: Vec<GoodsReceiptLine> = conn
        .prepare_cached(
            "SELECT g.id, g.order_line_id, l.item_id, i.name_ar, i.name_en, l.unit, u.name, g.quantity, g.value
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
                value: r.get(8)?,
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
    g.value = g.lines.iter().map(|l| l.value).sum();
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
               JOIN goods_receipt_lines g ON g.receipt_id = r.id
               JOIN purchase_orders o ON o.id = r.order_id
               JOIN suppliers s ON s.id = o.supplier_id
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
