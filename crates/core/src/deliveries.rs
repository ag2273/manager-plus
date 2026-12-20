//! Delivery notes (#122): goods leaving against a sales order. Stock leaves at average cost on
//! the delivery date (Dr Cost of goods sold, Cr Stock); the customer owes nothing until invoiced.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::dates::{assert_iso_date, IsoDate};
use crate::error::{refuse, BusinessError, Result};
use crate::invoices::{
    as_invoice_line, price_invoice, InvoiceLineInput, PricedInvoice, SalesInvoiceResult,
};
use crate::items::Quantity;
use crate::ledger::{post_journal_entry, JournalEntryInput, JournalLine, Piastres};
use crate::money::reverse_entry;
use crate::num::mul_div_round;
use crate::sales_orders::{find_sales_order, open_order};
use crate::serials::{
    issue_serials, return_serials, serials_for, serials_on_line, warranty_end, Move,
};
use crate::shares::next_number;
use crate::stock::{
    account_by_role, active_warehouse, assert_quantity, cost_of_issue, held_in, insert_movement,
    to_base_quantity, NewMovement, UnitLine,
};

/** The stock movement, serial and journal source of a delivery note. */
pub const SOURCE: &str = "delivery";
/** The source of a return note against a delivery (#124). */
pub const RETURN_SOURCE: &str = "delivery_return";
/** The source of the movements that undo a voided delivery (#124). */
pub const VOID_SOURCE: &str = "delivery_void";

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
    /** Delivered, in thousandths of the line's unit. */
    pub quantity: Quantity,
    /** Brought back since by return notes (#124), in the same unit. */
    pub returned: Quantity,
    /** The order's VAT-exclusive price per unit of the line. */
    pub unit_price: Piastres,
    /** The order line's net (after discount) for what the line still holds; as billed once invoiced. */
    pub net: Piastres,
    /** What the goods still out cost, now in cost of goods sold. */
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
    /** The sales invoice that billed it (#123), once invoiced. */
    pub invoice_number: Option<i64>,
    /** The date it was undone on (#124), for a voided delivery. */
    pub voided_on: Option<IsoDate>,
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
         o.reference, d.notes, u.name,
         (SELECT s.number FROM sales_delivery_invoices x JOIN sales_invoices s ON s.id = x.invoice_id WHERE x.delivery_id = d.id),
         d.voided_on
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
        invoice_number: r.get(11)?,
        voided_on: r.get(12)?,
        net: 0,
        cost: 0,
        lines: vec![],
    })
}

fn with_lines(conn: &Connection, mut d: Delivery) -> Result<Delivery> {
    let order = find_sales_order(conn, d.order_number)?;
    struct Row {
        line_id: i64,
        order_line_id: i64,
        quantity: Quantity,
        returned: Quantity,
        kept: Quantity,
        kept_cost: Piastres,
        before: Quantity,
        billed: Option<Piastres>,
    }
    let rows: Vec<Row> = conn
        .prepare_cached(
            "SELECT l.id, l.order_line_id, l.quantity,
                    (SELECT COALESCE(SUM(x.quantity), 0) FROM sales_delivery_return_lines x WHERE x.delivery_line_id = l.id),
                    COALESCE(k.quantity, 0), COALESCE(k.cost, 0),
                    (SELECT COALESCE(SUM(e.quantity), 0) FROM sales_delivery_kept e WHERE e.order_line_id = l.order_line_id AND e.line_id < l.id),
                    (SELECT s.net FROM sales_invoice_delivery_lines b JOIN sales_invoice_lines s ON s.id = b.invoice_line_id WHERE b.delivery_line_id = l.id)
               FROM sales_delivery_lines l LEFT JOIN sales_delivery_kept k ON k.line_id = l.id
              WHERE l.delivery_id = ? ORDER BY l.id",
        )?
        .query_map([d.id], |r| {
            Ok(Row {
                line_id: r.get(0)?,
                order_line_id: r.get(1)?,
                quantity: r.get(2)?,
                returned: r.get(3)?,
                kept: r.get(4)?,
                kept_cost: r.get(5)?,
                before: r.get(6)?,
                billed: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut lines = Vec::with_capacity(rows.len());
    for row in rows {
        let Row {
            line_id,
            order_line_id,
            quantity,
            returned,
            kept,
            kept_cost,
            before,
            billed,
        } = row;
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
            returned,
            unit_price: o.line.unit_price,
            net: billed.unwrap_or_else(|| share_of_net(o.line.net, o.line.quantity, before, kept)),
            cost: kept_cost,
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
        .filter(|d| d.net > 0 && d.invoice_number.is_none())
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

/**
 * A delivery line's share of its order line's net: the net up to and including it less the net
 * before it, so the parts of a line delivered piecemeal add up to the order line exactly.
 */
fn share_of_net(
    net: Piastres,
    ordered: Quantity,
    before: Quantity,
    quantity: Quantity,
) -> Piastres {
    if ordered <= 0 {
        return 0;
    }
    let upto = |q: Quantity| mul_div_round(net, q.min(ordered), ordered);
    upto(before + quantity) - upto(before)
}

/** An invoice for delivery notes (#123): uninvoiced deliveries of one customer. */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryInvoiceInput {
    pub date: IsoDate,
    pub delivery_numbers: Vec<i64>,
    /** The customer's reference; the orders' references when left out. */
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default)]
    pub notes: String,
}

/** The deliveries to bill, after checking each is there, uninvoiced, and for one customer. */
fn to_bill(conn: &Connection, date: &str, numbers: &[i64]) -> Result<Vec<Delivery>> {
    assert_iso_date(date)?;
    if numbers.is_empty() {
        return refuse(
            "invoice_needs_deliveries",
            "An invoice from delivery notes needs at least one delivery",
        );
    }
    let mut deliveries: Vec<Delivery> = Vec::with_capacity(numbers.len());
    for &number in numbers {
        let d = find_delivery(conn, number)?;
        if d.voided_on.is_some() {
            return refuse("delivery_voided", format!("Delivery note {number} is void"));
        }
        if let Some(invoice) = d.invoice_number {
            return Err(BusinessError::new(
                "delivery_invoiced",
                format!("Delivery note {number} is already on invoice {invoice}"),
            )
            .with_detail(invoice.to_string()));
        }
        if deliveries.iter().any(|x| x.number == number) {
            return refuse(
                "delivery_invoiced",
                format!("Delivery note {number} is picked twice"),
            );
        }
        if deliveries
            .first()
            .is_some_and(|x| x.customer_id != d.customer_id)
        {
            return refuse(
                "deliveries_customer_differs",
                "The delivery notes are for different customers",
            );
        }
        deliveries.push(d);
    }
    Ok(deliveries)
}

/** Each delivery line as an invoice line: the order's price, with its share of the line discount. */
fn billed_lines(deliveries: &[Delivery]) -> Vec<(&DeliveryLine, InvoiceLineInput)> {
    deliveries
        .iter()
        .flat_map(|d| d.lines.iter())
        .filter(|l| l.quantity > l.returned)
        .map(|l| {
            // What the line still holds once its returns came back (#124).
            let quantity = l.quantity - l.returned;
            let gross = mul_div_round(quantity, l.unit_price, 1000);
            let input = if gross >= l.net {
                InvoiceLineInput {
                    item_id: l.item_id,
                    unit: l.unit.clone(),
                    quantity: quantity as f64,
                    unit_price: l.unit_price as f64,
                    discount: (gross > l.net).then_some((gross - l.net) as f64),
                    serials: None,
                }
            } else {
                as_invoice_line(l.item_id, l.unit.clone(), quantity, l.net)
            };
            (l, input)
        })
        .collect()
}

/** What an invoice for these deliveries comes to on a date, without posting anything. */
pub fn price_delivery_invoice(
    conn: &Connection,
    date: &str,
    numbers: &[i64],
) -> Result<PricedInvoice> {
    let deliveries = to_bill(conn, date, numbers)?;
    let lines: Vec<InvoiceLineInput> = billed_lines(&deliveries).into_iter().map(|x| x.1).collect();
    price_invoice(conn, date, &lines)
}

/**
 * A tax invoice for goods already delivered: Dr Receivables (tagged with the customer), Cr Sales
 * and Output VAT. The deliveries posted the stock and cost, so the invoice moves neither; each
 * line keeps its delivery's cost for a later credit note.
 */
pub fn invoice_deliveries(
    conn: &Connection,
    input: &DeliveryInvoiceInput,
    user_id: i64,
) -> Result<SalesInvoiceResult> {
    let deliveries = to_bill(conn, &input.date, &input.delivery_numbers)?;
    let billed = billed_lines(&deliveries);
    let lines: Vec<InvoiceLineInput> = billed.iter().map(|x| x.1.clone()).collect();
    let priced = price_invoice(conn, &input.date, &lines)?;
    if priced.total == 0 {
        return refuse("invoice_total_zero", "The invoice total is zero");
    }
    let first = &deliveries[0];
    let numbers = deliveries
        .iter()
        .map(|d| d.number.to_string())
        .collect::<Vec<_>>()
        .join("، ");
    let reference = match &input.reference {
        Some(r) => r.trim().to_string(),
        None => {
            let mut refs: Vec<&str> = Vec::new();
            for d in &deliveries {
                let r = d.reference.trim();
                if !r.is_empty() && !refs.contains(&r) {
                    refs.push(r);
                }
            }
            refs.join("، ")
        }
    };
    let notes = match input.notes.trim() {
        "" => format!("عن أذون التسليم {numbers}"),
        n => n.to_string(),
    };

    let number = next_number(conn, "sales_invoices")?;
    let mut journal = vec![JournalLine {
        customer_id: Some(first.customer_id),
        ..JournalLine::debit(account_by_role(conn, "receivables")?, priced.total)
    }];
    if priced.net > 0 {
        journal.push(JournalLine::credit(
            account_by_role(conn, "sales")?,
            priced.net,
        ));
    }
    if priced.vat > 0 {
        journal.push(JournalLine::credit(
            account_by_role(conn, "output_vat")?,
            priced.vat,
        ));
    }
    let entry_id = post_journal_entry(
        conn,
        &JournalEntryInput {
            date: input.date.clone(),
            memo: format!(
                "فاتورة مبيعات رقم {number} - {} (أذون تسليم {numbers})",
                first.customer_name
            ),
            lines: journal,
        },
        "sales_invoice",
    )?;
    conn.execute(
        "INSERT INTO sales_invoices (number, date, customer_id, warehouse_id, reference, notes, entry_id, user_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            number,
            input.date,
            first.customer_id,
            first.warehouse_id,
            reference,
            notes,
            entry_id,
            user_id
        ],
    )?;
    let id = conn.last_insert_rowid();
    for d in &deliveries {
        conn.execute(
            "INSERT INTO sales_delivery_invoices (delivery_id, invoice_id) VALUES (?, ?)",
            params![d.id, id],
        )?;
    }
    for (l, (delivered, _)) in priced.lines.iter().zip(&billed) {
        conn.execute(
            "INSERT INTO sales_invoice_lines (invoice_id, item_id, unit, quantity, unit_price, discount, net, vat_rate, vat, cost)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![id, l.item_id, l.unit, l.quantity, l.unit_price, l.discount, l.net, l.vat_rate, l.vat, delivered.cost],
        )?;
        conn.execute(
            "INSERT INTO sales_invoice_delivery_lines (invoice_line_id, delivery_line_id) VALUES (?, ?)",
            params![conn.last_insert_rowid(), delivered.line_id],
        )?;
    }
    Ok(SalesInvoiceResult {
        id,
        number,
        total: priced.total,
        below_zero: Vec::new(),
    })
}

/** Goods coming back from the customer against an uninvoiced delivery note (#124). */
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryReturnInput {
    pub date: IsoDate,
    pub delivery_number: i64,
    #[serde(default)]
    pub reason: String,
    /** Each names a line of the delivery note (its `lineId`) and how much comes back. */
    pub lines: Vec<DeliveryLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryReturnLine {
    /** The delivery note line it takes back. */
    pub delivery_line_id: i64,
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    pub unit: String,
    pub unit_name: String,
    /** In thousandths of the line's unit. */
    pub quantity: Quantity,
    /** At the delivery's cost. */
    pub cost: Piastres,
    pub serials: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeliveryReturn {
    pub id: i64,
    pub number: i64,
    pub date: IsoDate,
    pub delivery_number: i64,
    pub order_number: i64,
    pub customer_id: i64,
    pub customer_name: String,
    pub warehouse_id: i64,
    pub warehouse_name: String,
    pub reason: String,
    pub returned_by: String,
    pub cost: Piastres,
    pub lines: Vec<DeliveryReturnLine>,
}

/** A delivery that can still be returned or voided: there, not void, not invoiced, not later than `date`. */
fn standing_delivery(conn: &Connection, number: i64, date: &str) -> Result<Delivery> {
    assert_iso_date(date)?;
    let d = find_delivery(conn, number)?;
    if d.voided_on.is_some() {
        return refuse("delivery_voided", format!("Delivery note {number} is void"));
    }
    if let Some(invoice) = d.invoice_number {
        return Err(BusinessError::new(
            "delivery_invoiced",
            format!("Delivery note {number} is on invoice {invoice}; use a credit note"),
        )
        .with_detail(invoice.to_string()));
    }
    if date < d.date.as_str() {
        return refuse(
            "date_range_invalid",
            format!("The date {date} is before the delivery's {}", d.date),
        );
    }
    Ok(d)
}

/**
 * Takes goods back from an uninvoiced delivery at the delivery's cost: Dr Stock, Cr Cost of goods
 * sold, into the warehouse they left from. The quantity goes back on the order as undelivered (it
 * stays cancelled on a closed order). The return note's number.
 */
pub fn return_delivery(
    conn: &Connection,
    input: &DeliveryReturnInput,
    user_id: i64,
) -> Result<i64> {
    let d = standing_delivery(conn, input.delivery_number, &input.date)?;
    if input.lines.is_empty() {
        return refuse("return_needs_lines", "A return needs at least one line");
    }
    let number = next_number(conn, "sales_delivery_returns")?;
    conn.execute(
        "INSERT INTO sales_delivery_returns (number, date, delivery_id, reason, user_id) VALUES (?, ?, ?, ?, ?)",
        params![number, input.date, d.id, input.reason.trim(), user_id],
    )?;
    let id = conn.last_insert_rowid();
    let mut total: Piastres = 0;
    for given in &input.lines {
        let quantity = assert_quantity(given.quantity)?;
        let kept: Option<(Quantity, Quantity, Piastres)> = conn
            .query_row(
                "SELECT quantity, base_quantity, cost FROM sales_delivery_kept WHERE line_id = ? AND delivery_id = ?",
                params![given.line_id, d.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (Some((kept_quantity, kept_base, kept_cost)), Some(line)) =
            (kept, d.lines.iter().find(|l| l.line_id == given.line_id))
        else {
            return refuse(
                "line_not_found",
                format!("Line {} is not on this delivery note", given.line_id),
            );
        };
        if quantity > kept_quantity {
            return refuse(
                "return_exceeds_delivery",
                format!("Line {} has {kept_quantity} left to return", given.line_id),
            );
        }
        // The last of a line takes what is left, so the delivery's cost comes back exactly.
        let (base_quantity, cost) = if quantity == kept_quantity {
            (kept_base, kept_cost)
        } else {
            (
                to_base_quantity(
                    conn,
                    &UnitLine {
                        item_id: line.item_id,
                        unit: line.unit.clone(),
                        quantity: given.quantity,
                        serials: None,
                    },
                )?,
                mul_div_round(kept_cost, quantity, kept_quantity),
            )
        };
        let serials = serials_for(conn, line.item_id, base_quantity, given.serials.as_deref())?;
        conn.execute(
            "INSERT INTO sales_delivery_return_lines (return_id, delivery_line_id, quantity, base_quantity, cost)
             VALUES (?, ?, ?, ?, ?)",
            params![id, given.line_id, quantity, base_quantity, cost],
        )?;
        let return_line = conn.last_insert_rowid();
        return_serials(
            conn,
            line.item_id,
            &serials,
            (SOURCE, d.id),
            &Move {
                date: &input.date,
                warehouse_id: d.warehouse_id,
                source: RETURN_SOURCE,
                source_id: id,
                line_id: Some(return_line),
            },
        )?;
        insert_movement(
            conn,
            NewMovement {
                date: &input.date,
                item_id: line.item_id,
                warehouse_id: d.warehouse_id,
                quantity: base_quantity,
                value: cost,
                source: RETURN_SOURCE,
                source_id: id,
            },
        )?;
        total += cost;
    }
    if total > 0 {
        let entry_id = post_journal_entry(
            conn,
            &JournalEntryInput {
                date: input.date.clone(),
                memo: format!(
                    "مرتجع {number} من {} على إذن تسليم {} (أمر بيع {})",
                    d.customer_name, d.number, d.order_number
                ),
                lines: vec![
                    JournalLine::debit(account_by_role(conn, "stock")?, total),
                    JournalLine::credit(account_by_role(conn, "cost_of_goods_sold")?, total),
                ],
            },
            RETURN_SOURCE,
        )?;
        conn.execute(
            "UPDATE sales_delivery_returns SET entry_id = ? WHERE id = ?",
            params![entry_id, id],
        )?;
    }
    Ok(number)
}

/** Every return note against a delivery, newest first. */
pub fn list_delivery_returns(conn: &Connection) -> Result<Vec<DeliveryReturn>> {
    let notes: Vec<DeliveryReturn> = conn
        .prepare(
            "SELECT n.id, n.number, n.date, d.number, o.number, o.customer_id, c.name, d.warehouse_id, w.name, n.reason, u.name
               FROM sales_delivery_returns n
               JOIN sales_deliveries d ON d.id = n.delivery_id
               JOIN sales_orders o ON o.id = d.order_id
               JOIN customers c ON c.id = o.customer_id
               JOIN warehouses w ON w.id = d.warehouse_id
               JOIN users u ON u.id = n.user_id
              ORDER BY n.number DESC",
        )?
        .query_map([], |r| {
            Ok(DeliveryReturn {
                id: r.get(0)?,
                number: r.get(1)?,
                date: r.get(2)?,
                delivery_number: r.get(3)?,
                order_number: r.get(4)?,
                customer_id: r.get(5)?,
                customer_name: r.get(6)?,
                warehouse_id: r.get(7)?,
                warehouse_name: r.get(8)?,
                reason: r.get(9)?,
                returned_by: r.get(10)?,
                cost: 0,
                lines: vec![],
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    notes
        .into_iter()
        .map(|mut n| {
            let lines: Vec<(i64, DeliveryReturnLine)> = conn
                .prepare_cached(
                    "SELECT x.id, x.delivery_line_id, l.item_id, i.name_ar, i.name_en, l.unit, u.name, x.quantity, x.cost
                       FROM sales_delivery_return_lines x
                       JOIN sales_delivery_lines g ON g.id = x.delivery_line_id
                       JOIN sales_order_lines l ON l.id = g.order_line_id
                       JOIN items i ON i.id = l.item_id
                       JOIN item_units u ON u.item_id = l.item_id AND u.kind = l.unit
                      WHERE x.return_id = ? ORDER BY x.id",
                )?
                .query_map([n.id], |r| {
                    Ok((
                        r.get(0)?,
                        DeliveryReturnLine {
                            delivery_line_id: r.get(1)?,
                            item_id: r.get(2)?,
                            name_ar: r.get(3)?,
                            name_en: r.get(4)?,
                            unit: r.get(5)?,
                            unit_name: r.get(6)?,
                            quantity: r.get(7)?,
                            cost: r.get(8)?,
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
            n.cost = n.lines.iter().map(|l| l.cost).sum();
            Ok(n)
        })
        .collect()
}

/**
 * Undoes a delivery with nothing invoiced or returned: its goods come back into stock and its
 * entry is reversed on `date`. The note keeps its number, marked void, and the order expects to
 * deliver the goods again.
 */
pub fn void_delivery(conn: &Connection, number: i64, date: &str) -> Result<()> {
    let d = standing_delivery(conn, number, date)?;
    let returns: i64 = conn.query_row(
        "SELECT COUNT(*) FROM sales_delivery_returns WHERE delivery_id = ?",
        [d.id],
        |r| r.get(0),
    )?;
    if returns > 0 {
        return refuse(
            "delivery_has_returns",
            format!("Delivery note {number} has return notes"),
        );
    }
    let lines: Vec<(i64, Quantity, Piastres)> = conn
        .prepare("SELECT id, base_quantity, cost FROM sales_delivery_lines WHERE delivery_id = ? ORDER BY id")?
        .query_map([d.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (line_id, base_quantity, cost) in lines {
        let Some(line) = d.lines.iter().find(|l| l.line_id == line_id) else {
            continue;
        };
        return_serials(
            conn,
            line.item_id,
            &line.serials,
            (SOURCE, d.id),
            &Move {
                date,
                warehouse_id: d.warehouse_id,
                source: VOID_SOURCE,
                source_id: d.id,
                line_id: Some(line_id),
            },
        )?;
        insert_movement(
            conn,
            NewMovement {
                date,
                item_id: line.item_id,
                warehouse_id: d.warehouse_id,
                quantity: base_quantity,
                value: cost,
                source: VOID_SOURCE,
                source_id: d.id,
            },
        )?;
    }
    let entry_id: Option<i64> = conn.query_row(
        "SELECT entry_id FROM sales_deliveries WHERE id = ?",
        [d.id],
        |r| r.get(0),
    )?;
    let reversal = match entry_id {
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
        "UPDATE sales_deliveries SET voided_on = ?, void_entry_id = ? WHERE id = ?",
        params![date, reversal, d.id],
    )?;
    Ok(())
}
