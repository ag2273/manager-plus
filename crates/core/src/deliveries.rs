//! Delivery notes (#122): goods leaving against a sales order. Stock leaves at average cost on
//! the delivery date (Dr Cost of goods sold, Cr Stock); the customer owes nothing until invoiced.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, Result};
use crate::items::Quantity;
use crate::ledger::{post_journal_entry, JournalEntryInput, JournalLine, Piastres};
use crate::num::mul_div_round;
use crate::sales_orders::{find_sales_order, open_order};
use crate::serials::{issue_serials, serials_for, serials_on_line, warranty_end, Move};
use crate::shares::next_number;
use crate::stock::{
    account_by_role, active_warehouse, assert_quantity, cost_of_issue, held_in, insert_movement,
    to_base_quantity, NewMovement, UnitLine,
};

/** The stock movement, serial and journal source of a delivery note. */
pub const SOURCE: &str = "delivery";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryLineInput {
    /** The sales order line it takes from. */
    pub line_id: i64,
    /** In thousandths of the order line's unit. */
    pub quantity: f64,
    /** One per unit, for a serialised item. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serials: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryInput {
    pub date: IsoDate,
    pub order_number: i64,
    /** The warehouse the goods leave from; the order's when left out. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warehouse_id: Option<i64>,
    #[serde(default)]
    pub notes: String,
    pub lines: Vec<DeliveryLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedDelivery {
    pub number: i64,
    /** What the goods cost, now in cost of goods sold. */
    pub cost: Piastres,
    /** Items now below zero in the warehouse: a warning, as on invoices. */
    pub below_zero: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryLine {
    pub line_id: i64,
    pub order_line_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    pub unit: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub quantity: Quantity,
    /** The order's VAT-exclusive price per unit of the line. */
    pub unit_price: Piastres,
    /** The order line's net (after discount) for the quantity delivered. */
    pub net: Piastres,
    pub cost: Piastres,
    pub serials: Vec<String>,
    /** The delivery date plus the item's warranty, for a serialised item with one. */
    pub warranty_ends: Option<IsoDate>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub order_number: i64,
    pub customer_id: i64,
    pub customer_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    /** The customer's reference on the order. */
    pub reference: String,
    pub notes: String,
    pub delivered_by: String,
    pub net: Piastres,
    pub cost: Piastres,
    pub lines: Vec<DeliveryLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackorderRow {
    pub order_number: i64,
    pub date: IsoDate,
    pub customer_id: i64,
    pub customer_name: String,
    pub warehouse_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub ordered: Quantity,
    pub delivered: Quantity,
    pub remaining: Quantity,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredNotInvoicedRow {
    pub delivery_number: i64,
    pub date: IsoDate,
    pub order_number: i64,
    pub customer_id: i64,
    pub customer_name: String,
    /** At the order's prices, before VAT. */
    pub net: Piastres,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveredNotInvoiced {
    pub rows: Vec<DeliveredNotInvoicedRow>,
    pub total: Piastres,
}

struct OrderLine {
    item_id: i64,
    unit: String,
    quantity: Quantity,
    delivered: Quantity,
}

/** Takes goods out against an open sales order; the delivery's number, cost and warnings. */
pub fn save_delivery(
    conn: &Connection,
    input: &DeliveryInput,
    user_id: i64,
) -> Result<SavedDelivery> {
    assert_iso_date(&input.date)?;
    let order_id = open_order(conn, input.order_number)?;
    let (default_warehouse, customer_name): (i64, String) = conn.query_row(
        "SELECT o.warehouse_id, c.name FROM sales_orders o JOIN customers c ON c.id = o.customer_id WHERE o.id = ?",
        [order_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let warehouse_id = input.warehouse_id.unwrap_or(default_warehouse);
    active_warehouse(conn, warehouse_id)?;
    if input.lines.is_empty() {
        return refuse("delivery_needs_lines", "A delivery needs at least one line");
    }
    let number = next_number(conn, "sales_deliveries")?;
    conn.execute(
        "INSERT INTO sales_deliveries (number, date, order_id, warehouse_id, notes, user_id) VALUES (?, ?, ?, ?, ?, ?)",
        params![number, input.date, order_id, warehouse_id, input.notes.trim(), user_id],
    )?;
    let id = conn.last_insert_rowid();
    let mut total: Piastres = 0;
    let mut items: Vec<i64> = Vec::new();
    for given in &input.lines {
        let quantity = assert_quantity(given.quantity)?;
        let line = conn
            .query_row(
                &format!(
                    "SELECT l.item_id, l.unit, l.quantity, {} FROM sales_order_lines l WHERE l.id = ? AND l.order_id = ?",
                    crate::sales_orders::DELIVERED
                ),
                params![given.line_id, order_id],
                |r| {
                    Ok(OrderLine {
                        item_id: r.get(0)?,
                        unit: r.get(1)?,
                        quantity: r.get(2)?,
                        delivered: r.get(3)?,
                    })
                },
            )
            .optional()?;
        let Some(line) = line else {
            return refuse(
                "order_line_not_found",
                format!("Line {} is not on this sales order", given.line_id),
            );
        };
        if line.delivered + quantity > line.quantity {
            return refuse(
                "delivery_exceeds_order",
                format!(
                    "Line {} has {} left to deliver",
                    given.line_id,
                    line.quantity - line.delivered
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
        let serials = serials_for(conn, line.item_id, base_quantity, given.serials.as_deref())?;
        // Earlier lines of this note are already recorded, so the average is current.
        let cost = cost_of_issue(conn, line.item_id, base_quantity, (0, 0))?;
        conn.execute(
            "INSERT INTO sales_delivery_lines (delivery_id, order_line_id, quantity, base_quantity, cost) VALUES (?, ?, ?, ?, ?)",
            params![id, given.line_id, quantity, base_quantity, cost],
        )?;
        let line_id = conn.last_insert_rowid();
        issue_serials(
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
                quantity: -base_quantity,
                value: -cost,
                source: SOURCE,
                source_id: id,
            },
        )?;
        total += cost;
        if !items.contains(&line.item_id) {
            items.push(line.item_id);
        }
    }
    if total != 0 {
        let entry_id = post_journal_entry(
            conn,
            &JournalEntryInput {
                date: input.date.clone(),
                memo: format!(
                    "إذن تسليم {number} إلى {customer_name} (أمر بيع {})",
                    input.order_number
                ),
                lines: vec![
                    JournalLine::debit(account_by_role(conn, "cost_of_goods_sold")?, total),
                    JournalLine::credit(account_by_role(conn, "stock")?, total),
                ],
            },
            SOURCE,
        )?;
        conn.execute(
            "UPDATE sales_deliveries SET entry_id = ? WHERE id = ?",
            params![entry_id, id],
        )?;
    }
    let mut below_zero = Vec::new();
    for item_id in items {
        if held_in(conn, item_id, warehouse_id)? < 0 {
            below_zero.push(item_id);
        }
    }
    Ok(SavedDelivery {
        number,
        cost: total,
        below_zero,
    })
}

const SELECT: &str = "
  SELECT d.id, d.number, d.date, o.number, o.customer_id, c.name, d.warehouse_id, w.name,
         o.reference, d.notes, u.name
    FROM sales_deliveries d
    JOIN sales_orders o ON o.id = d.order_id
    JOIN customers c ON c.id = o.customer_id
    JOIN warehouses w ON w.id = d.warehouse_id
    JOIN users u ON u.id = d.user_id";

fn delivery_row(r: &Row) -> rusqlite::Result<Delivery> {
    Ok(Delivery {
        id: r.get(0)?,
        number: r.get(1)?,
        date: r.get(2)?,
        order_number: r.get(3)?,
        customer_id: r.get(4)?,
        customer_name: r.get(5)?,
        warehouse_id: r.get(6)?,
        warehouse_name: r.get(7)?,
        reference: r.get(8)?,
        notes: r.get(9)?,
        delivered_by: r.get(10)?,
        net: 0,
        cost: 0,
        lines: vec![],
    })
}

fn with_lines(conn: &Connection, mut d: Delivery) -> Result<Delivery> {
    let order = find_sales_order(conn, d.order_number)?;
    let rows: Vec<(i64, i64, Quantity, Piastres)> = conn
        .prepare_cached(
            "SELECT id, order_line_id, quantity, cost FROM sales_delivery_lines WHERE delivery_id = ? ORDER BY id",
        )?
        .query_map([d.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut lines = Vec::with_capacity(rows.len());
    for (line_id, order_line_id, quantity, cost) in rows {
        let Some(o) = order.lines.iter().find(|l| l.line_id == order_line_id) else {
            continue;
        };
        let serials = serials_on_line(conn, SOURCE, d.id, line_id)?;
        let warranty_ends = if serials.is_empty() {
            None
        } else {
            warranty_end(conn, o.line.item_id, &d.date)?
        };
        lines.push(DeliveryLine {
            line_id,
            order_line_id,
            item_id: o.line.item_id,
            name_ar: o.name_ar.clone(),
            name_en: o.name_en.clone(),
            unit: o.line.unit.clone(),
            unit_name: o.unit_name.clone(),
            quantity,
            unit_price: o.line.unit_price,
            net: if quantity == o.line.quantity {
                o.line.net
            } else {
                mul_div_round(o.line.net, quantity, o.line.quantity)
            },
            cost,
            serials,
            warranty_ends,
        });
    }
    d.net = lines.iter().map(|l| l.net).sum();
    d.cost = lines.iter().map(|l| l.cost).sum();
    d.lines = lines;
    Ok(d)
}

/** Every delivery note, newest first. */
pub fn list_deliveries(conn: &Connection) -> Result<Vec<Delivery>> {
    let rows = conn
        .prepare(&format!("{SELECT} ORDER BY d.number DESC"))?
        .query_map([], delivery_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|d| with_lines(conn, d)).collect()
}

pub fn find_delivery(conn: &Connection, number: i64) -> Result<Delivery> {
    let row = conn
        .query_row(
            &format!("{SELECT} WHERE d.number = ?"),
            [number],
            delivery_row,
        )
        .optional()?;
    match row {
        Some(d) => with_lines(conn, d),
        None => refuse(
            "delivery_not_found",
            format!("No delivery note number {number}"),
        ),
    }
}

/** What open sales orders still promise, line by line, oldest order first. */
pub fn backorders(conn: &Connection) -> Result<Vec<BackorderRow>> {
    let rows = conn
        .prepare(&format!(
            "SELECT o.number, o.date, o.customer_id, c.name, o.warehouse_id, l.item_id, i.name_ar, u.name, l.quantity, {d}
               FROM sales_order_lines l JOIN sales_orders o ON o.id = l.order_id
               JOIN customers c ON c.id = o.customer_id JOIN items i ON i.id = l.item_id
               JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
              WHERE o.status = 'open' AND l.quantity > {d}
              ORDER BY o.number, l.id",
            d = crate::sales_orders::DELIVERED
        ))?
        .query_map([], |r| {
            let ordered: Quantity = r.get(8)?;
            let delivered: Quantity = r.get(9)?;
            Ok(BackorderRow {
                order_number: r.get(0)?,
                date: r.get(1)?,
                customer_id: r.get(2)?,
                customer_name: r.get(3)?,
                warehouse_id: r.get(4)?,
                item_id: r.get(5)?,
                name_ar: r.get(6)?,
                unit_name: r.get(7)?,
                ordered,
                delivered,
                remaining: ordered - delivered,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/** Deliveries no invoice has billed yet, oldest first, at the order's prices before VAT. */
pub fn delivered_not_invoiced(conn: &Connection) -> Result<DeliveredNotInvoiced> {
    let mut deliveries = list_deliveries(conn)?;
    deliveries.reverse();
    let rows: Vec<DeliveredNotInvoicedRow> = deliveries
        .into_iter()
        .filter(|d| d.net > 0)
        .map(|d| DeliveredNotInvoicedRow {
            delivery_number: d.number,
            date: d.date,
            order_number: d.order_number,
            customer_id: d.customer_id,
            customer_name: d.customer_name,
            net: d.net,
        })
        .collect();
    Ok(DeliveredNotInvoiced {
        total: rows.iter().map(|r| r.net).sum(),
        rows,
    })
}
