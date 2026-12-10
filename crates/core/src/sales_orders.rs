//! Sales orders (#121): goods promised to a customer at prices fixed on the order, posting
//! nothing. An open order reserves its quantity in its warehouse; available = on hand - reserved.

use std::collections::BTreeMap;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::customers::{check_credit_limit, find_customer, Customer};
use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, Result};
use crate::invoices::{price_invoice, InvoiceLine, InvoiceLineInput, PricedInvoice};
use crate::ledger::Piastres;
use crate::shares::next_number;
use crate::stock::{
    active_warehouse, by_warehouse, held_in, to_base_quantity, StockOnHand, WarehouseQuantity,
};
use crate::users::{find_user, Credentials};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SalesOrderInput {
    pub date: IsoDate,
    pub customer_id: i64,
    /** Where the goods are reserved; a delivery may take them from another. */
    pub warehouse_id: i64,
    /** The customer's purchase order number or similar. */
    #[serde(default)]
    pub reference: String,
    #[serde(default)]
    pub notes: String,
    /** VAT-exclusive prices, from the quotation or the customer's price level. Serials are ignored. */
    pub lines: Vec<InvoiceLineInput>,
    /** The quotation this order comes from; it is marked converted. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quotation_number: Option<i64>,
    /** A manager's sign-in when the order takes the customer past their credit limit. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credit_approval: Option<Credentials>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSalesOrder {
    pub number: i64,
    pub total: Piastres,
    /** Items ordered beyond what their warehouse has available: a warning, never a refusal. */
    pub short: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SalesOrderLine {
    pub line_id: i64,
    #[serde(flatten)]
    pub line: InvoiceLine,
    pub name_ar: String,
    pub name_en: String,
    pub unit_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SalesOrder {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub customer_id: i64,
    pub customer_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    pub reference: String,
    pub notes: String,
    /** "open" or "cancelled". */
    pub status: String,
    pub prepared_by: String,
    pub quotation_number: Option<i64>,
    pub gross: Piastres,
    pub discount: Piastres,
    pub net: Piastres,
    pub vat: Piastres,
    pub total: Piastres,
    pub lines: Vec<SalesOrderLine>,
}

/** The id of an open order, refusing a missing or cancelled one. */
fn open_order(conn: &Connection, number: i64) -> Result<i64> {
    let row: Option<(i64, String)> = conn
        .query_row(
            "SELECT id, status FROM sales_orders WHERE number = ?",
            [number],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match row {
        None => refuse("order_not_found", format!("No sales order number {number}")),
        Some((_, status)) if status != "open" => refuse(
            "order_not_open",
            format!("Sales order {number} is {status}"),
        ),
        Some((id, _)) => Ok(id),
    }
}

/** What the customer's other open orders come to, VAT included. */
fn other_open_orders(conn: &Connection, customer_id: i64, except: Option<i64>) -> Result<Piastres> {
    let ids: Vec<i64> = conn
        .prepare_cached(
            "SELECT id FROM sales_orders WHERE customer_id = ? AND status = 'open' AND id IS NOT ?",
        )?
        .query_map(params![customer_id, except], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut total = 0;
    for id in ids {
        let (date, lines) = stored_lines(conn, id)?;
        let inputs: Vec<InvoiceLineInput> = lines.into_iter().map(|l| l.input).collect();
        total += price_invoice(conn, &date, &inputs)?.total;
    }
    Ok(total)
}

/** Checks the order and prices it; the customer and the priced lines. */
fn checked(
    conn: &Connection,
    input: &SalesOrderInput,
    except: Option<i64>,
    user_id: i64,
) -> Result<(Customer, Vec<InvoiceLineInput>, PricedInvoice)> {
    assert_iso_date(&input.date)?;
    let customer = find_customer(conn, input.customer_id)?;
    if !customer.active {
        return refuse(
            "customer_inactive",
            format!("Customer {} is stopped", customer.name),
        );
    }
    active_warehouse(conn, input.warehouse_id)?;
    if input.lines.is_empty() {
        return refuse("invoice_needs_lines", "An order needs at least one line");
    }
    let lines: Vec<InvoiceLineInput> = input
        .lines
        .iter()
        .map(|l| InvoiceLineInput {
            serials: None,
            ..l.clone()
        })
        .collect();
    let priced = price_invoice(conn, &input.date, &lines)?;
    let adding = priced.total + other_open_orders(conn, customer.id, except)?;
    check_credit_limit(
        conn,
        &customer,
        adding,
        input.credit_approval.as_ref(),
        "saveSalesOrder",
        &find_user(conn, user_id)?.name,
    )?;
    Ok((customer, lines, priced))
}

/** Writes the order's lines; the items now ordered beyond what the warehouse has available. */
fn write_lines(
    conn: &Connection,
    order_id: i64,
    warehouse_id: i64,
    lines: &[InvoiceLineInput],
    priced: &PricedInvoice,
) -> Result<Vec<i64>> {
    for (given, l) in lines.iter().zip(&priced.lines) {
        let base_quantity = to_base_quantity(conn, &given.unit_line())?;
        conn.execute(
            "INSERT INTO sales_order_lines (order_id, item_id, unit, quantity, base_quantity, unit_price, discount)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![order_id, l.item_id, l.unit, l.quantity, base_quantity, l.unit_price, l.discount],
        )?;
    }
    let mut short = Vec::new();
    for l in &priced.lines {
        if !short.contains(&l.item_id)
            && held_in(conn, l.item_id, warehouse_id)? - reserved_in(conn, l.item_id, warehouse_id)?
                < 0
        {
            short.push(l.item_id);
        }
    }
    Ok(short)
}

fn mark_quotation(conn: &Connection, number: i64, customer_id: i64, order_id: i64) -> Result<()> {
    let row: Option<(i64, i64, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT id, customer_id, invoice_id, sales_order_id FROM quotations WHERE number = ?",
            [number],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, owner, invoice, order)) = row else {
        return refuse(
            "quotation_not_found",
            format!("No quotation number {number}"),
        );
    };
    if invoice.is_some() || order.is_some() {
        return refuse(
            "quotation_converted",
            format!("Quotation {number} is already converted"),
        );
    }
    if owner != customer_id {
        return refuse(
            "quotation_customer_mismatch",
            format!("Quotation {number} is for another customer"),
        );
    }
    conn.execute(
        "UPDATE quotations SET sales_order_id = ? WHERE id = ?",
        params![order_id, id],
    )?;
    Ok(())
}

/** Saves a new order. It posts nothing and reserves its quantities. */
pub fn save_sales_order(
    conn: &Connection,
    input: &SalesOrderInput,
    user_id: i64,
) -> Result<SavedSalesOrder> {
    let (customer, lines, priced) = checked(conn, input, None, user_id)?;
    let number = next_number(conn, "sales_orders")?;
    conn.execute(
        "INSERT INTO sales_orders (number, date, customer_id, warehouse_id, reference, notes, user_id)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![
            number,
            input.date,
            customer.id,
            input.warehouse_id,
            input.reference.trim(),
            input.notes.trim(),
            user_id
        ],
    )?;
    let id = conn.last_insert_rowid();
    if let Some(q) = input.quotation_number {
        mark_quotation(conn, q, customer.id, id)?;
    }
    let short = write_lines(conn, id, input.warehouse_id, &lines, &priced)?;
    Ok(SavedSalesOrder {
        number,
        total: priced.total,
        short,
    })
}

/** Replaces an open order's details and lines, keeping its number and its quotation. */
pub fn update_sales_order(
    conn: &Connection,
    number: i64,
    input: &SalesOrderInput,
    user_id: i64,
) -> Result<SavedSalesOrder> {
    let id = open_order(conn, number)?;
    let (customer, lines, priced) = checked(conn, input, Some(id), user_id)?;
    conn.execute(
        "UPDATE sales_orders SET date = ?, customer_id = ?, warehouse_id = ?, reference = ?, notes = ? WHERE id = ?",
        params![
            input.date,
            customer.id,
            input.warehouse_id,
            input.reference.trim(),
            input.notes.trim(),
            id
        ],
    )?;
    conn.execute("DELETE FROM sales_order_lines WHERE order_id = ?", [id])?;
    let short = write_lines(conn, id, input.warehouse_id, &lines, &priced)?;
    Ok(SavedSalesOrder {
        number,
        total: priced.total,
        short,
    })
}

/** Cancels an open order: its reservation is released. */
pub fn cancel_sales_order(conn: &Connection, number: i64) -> Result<()> {
    let id = open_order(conn, number)?;
    conn.execute(
        "UPDATE sales_orders SET status = 'cancelled' WHERE id = ?",
        [id],
    )?;
    Ok(())
}

const SELECT: &str = "
  SELECT o.id, o.number, o.date, o.customer_id, c.name, o.warehouse_id, w.name, o.reference, o.notes,
         o.status, u.name, (SELECT q.number FROM quotations q WHERE q.sales_order_id = o.id)
    FROM sales_orders o
    JOIN customers c ON c.id = o.customer_id
    JOIN warehouses w ON w.id = o.warehouse_id
    JOIN users u ON u.id = o.user_id";

fn order_row(r: &Row) -> rusqlite::Result<SalesOrder> {
    Ok(SalesOrder {
        id: r.get(0)?,
        number: r.get(1)?,
        date: r.get(2)?,
        customer_id: r.get(3)?,
        customer_name: r.get(4)?,
        warehouse_id: r.get(5)?,
        warehouse_name: r.get(6)?,
        reference: r.get(7)?,
        notes: r.get(8)?,
        status: r.get(9)?,
        prepared_by: r.get(10)?,
        quotation_number: r.get(11)?,
        gross: 0,
        discount: 0,
        net: 0,
        vat: 0,
        total: 0,
        lines: vec![],
    })
}

struct Stored {
    line_id: i64,
    input: InvoiceLineInput,
    name_ar: String,
    name_en: String,
    unit_name: String,
}

fn stored_lines(conn: &Connection, order_id: i64) -> Result<(IsoDate, Vec<Stored>)> {
    let date: IsoDate = conn.query_row(
        "SELECT date FROM sales_orders WHERE id = ?",
        [order_id],
        |r| r.get(0),
    )?;
    let lines = conn
        .prepare_cached(
            "SELECT l.id, l.item_id, l.unit, l.quantity, l.unit_price, l.discount, i.name_ar, i.name_en, u.name
               FROM sales_order_lines l JOIN items i ON i.id = l.item_id
               JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
              WHERE l.order_id = ? ORDER BY l.id",
        )?
        .query_map([order_id], |r| {
            Ok(Stored {
                line_id: r.get(0)?,
                input: InvoiceLineInput {
                    item_id: r.get(1)?,
                    unit: r.get(2)?,
                    quantity: r.get::<_, i64>(3)? as f64,
                    unit_price: r.get::<_, i64>(4)? as f64,
                    discount: Some(r.get::<_, i64>(5)? as f64),
                    serials: None,
                },
                name_ar: r.get(6)?,
                name_en: r.get(7)?,
                unit_name: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok((date, lines))
}

fn with_lines(conn: &Connection, mut o: SalesOrder) -> Result<SalesOrder> {
    let (_, stored) = stored_lines(conn, o.id)?;
    let inputs: Vec<InvoiceLineInput> = stored.iter().map(|s| s.input.clone()).collect();
    let priced = price_invoice(conn, &o.date, &inputs)?;
    o.gross = priced.gross;
    o.discount = priced.discount;
    o.net = priced.net;
    o.vat = priced.vat;
    o.total = priced.total;
    o.lines = priced
        .lines
        .into_iter()
        .zip(stored)
        .map(|(line, s)| SalesOrderLine {
            line_id: s.line_id,
            line,
            name_ar: s.name_ar,
            name_en: s.name_en,
            unit_name: s.unit_name,
        })
        .collect();
    Ok(o)
}

/** Every sales order, newest first, cancelled ones too. */
pub fn list_sales_orders(conn: &Connection) -> Result<Vec<SalesOrder>> {
    let rows = conn
        .prepare(&format!("{SELECT} ORDER BY o.number DESC"))?
        .query_map([], order_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|o| with_lines(conn, o)).collect()
}

/** Open sales orders, oldest first: the open orders report. */
pub fn open_sales_orders(conn: &Connection) -> Result<Vec<SalesOrder>> {
    let rows = conn
        .prepare(&format!(
            "{SELECT} WHERE o.status = 'open' ORDER BY o.number"
        ))?
        .query_map([], order_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter().map(|o| with_lines(conn, o)).collect()
}

pub fn find_sales_order(conn: &Connection, number: i64) -> Result<SalesOrder> {
    let row = conn
        .query_row(&format!("{SELECT} WHERE o.number = ?"), [number], order_row)
        .optional()?;
    match row {
        Some(o) => with_lines(conn, o),
        None => refuse("order_not_found", format!("No sales order number {number}")),
    }
}

fn reserved_in(conn: &Connection, item_id: i64, warehouse_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(l.base_quantity), 0) FROM sales_order_lines l JOIN sales_orders o ON o.id = l.order_id
          WHERE l.item_id = ? AND o.warehouse_id = ? AND o.status = 'open'",
        params![item_id, warehouse_id],
        |r| r.get(0),
    )?)
}

fn reserved_by_warehouse(conn: &Connection, item_id: i64) -> Result<Vec<WarehouseQuantity>> {
    Ok(conn
        .prepare_cached(
            "SELECT o.warehouse_id, SUM(l.base_quantity)
               FROM sales_order_lines l JOIN sales_orders o ON o.id = l.order_id
              WHERE l.item_id = ? AND o.status = 'open'
              GROUP BY o.warehouse_id HAVING SUM(l.base_quantity) > 0 ORDER BY o.warehouse_id",
        )?
        .query_map([item_id], |r| {
            Ok(WarehouseQuantity {
                warehouse_id: r.get(0)?,
                quantity: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/** What open sales orders reserve of an item, in base units, by the warehouse each names. */
pub fn reserved_stock(conn: &Connection, item_id: i64) -> Result<StockOnHand> {
    let by_warehouse = reserved_by_warehouse(conn, item_id)?;
    Ok(StockOnHand {
        total: by_warehouse.iter().map(|w| w.quantity).sum(),
        by_warehouse,
    })
}

/** On hand less reserved, by warehouse; below zero where more is promised than held. */
pub fn available_stock(conn: &Connection, item_id: i64) -> Result<StockOnHand> {
    let mut by: BTreeMap<i64, i64> = BTreeMap::new();
    for w in by_warehouse(conn, item_id)? {
        *by.entry(w.warehouse_id).or_default() += w.quantity;
    }
    for w in reserved_by_warehouse(conn, item_id)? {
        *by.entry(w.warehouse_id).or_default() -= w.quantity;
    }
    let by_warehouse: Vec<WarehouseQuantity> = by
        .into_iter()
        .filter(|(_, q)| *q != 0)
        .map(|(warehouse_id, quantity)| WarehouseQuantity {
            warehouse_id,
            quantity,
        })
        .collect();
    Ok(StockOnHand {
        total: by_warehouse.iter().map(|w| w.quantity).sum(),
        by_warehouse,
    })
}
