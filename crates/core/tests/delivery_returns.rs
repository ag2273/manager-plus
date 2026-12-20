//! Return before invoicing, and voiding a delivery note (#124): goods come back at the delivery's
//! cost and go back on the order as undelivered.
mod common;

use common::*;
use manager_core::customers::CustomerInput;
use manager_core::deliveries::{
    DeliveryInput, DeliveryInvoiceInput, DeliveryLineInput, DeliveryReturnInput,
};
use manager_core::invoices::InvoiceLineInput;
use manager_core::sales_orders::SalesOrderInput;
use manager_core::serials::SerialSettings;
use manager_core::Business;

struct Shop {
    business: Business,
    main: i64,
    branch: i64,
    router: i64,
    cable: i64,
    amal: i64,
}

/** 10 routers at 600 and 100 cables at 5 in the main warehouse, 5 routers at 600 in the branch. */
fn shop() -> Shop {
    let business = new_shop();
    let main = main_warehouse(&business);
    let branch = business.add_warehouse("الفرع").unwrap();
    let router = business
        .add_item(&piece(&business, "راوتر", 114_000))
        .unwrap();
    let cable = business.add_item(&piece(&business, "كابل", 1_140)).unwrap();
    let supplier = supplier(&business);
    buy(
        &business,
        supplier,
        main,
        "2026-01-01",
        &[(router, 10_000, 60_000), (cable, 100_000, 500)],
    );
    buy(
        &business,
        supplier,
        branch,
        "2026-01-01",
        &[(router, 5_000, 60_000)],
    );
    let amal = business
        .add_customer(&CustomerInput {
            name: "شركة الأمل".into(),
            ..Default::default()
        })
        .unwrap();
    Shop {
        business,
        main,
        branch,
        router,
        cable,
        amal,
    }
}

/** Order 1: 6 routers at 1,000 and 50 cables at 10; its line ids. */
fn ordered(s: &Shop, lines: Vec<InvoiceLineInput>) -> Vec<i64> {
    s.business
        .save_sales_order(&SalesOrderInput {
            date: "2026-02-01".into(),
            customer_id: s.amal,
            warehouse_id: s.main,
            reference: "طلب 44".into(),
            notes: String::new(),
            quotation_number: None,
            credit_approval: None,
            lines,
        })
        .unwrap();
    s.business
        .find_sales_order(1)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

fn standard(s: &Shop) -> Vec<i64> {
    ordered(
        s,
        vec![
            InvoiceLineInput::base(s.router, 6_000, 100_000),
            InvoiceLineInput::base(s.cable, 50_000, 1_000),
        ],
    )
}

fn give(line_id: i64, quantity: f64) -> DeliveryLineInput {
    DeliveryLineInput {
        line_id,
        quantity,
        serials: None,
    }
}

fn deliver_from(s: &Shop, warehouse_id: Option<i64>, lines: Vec<DeliveryLineInput>) -> i64 {
    s.business
        .save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number: 1,
            warehouse_id,
            notes: String::new(),
            lines,
        })
        .unwrap()
        .number
}

fn deliver(s: &Shop, lines: Vec<DeliveryLineInput>) -> i64 {
    deliver_from(s, None, lines)
}

/** The delivery note's line ids. */
fn note_lines(s: &Shop, number: i64) -> Vec<i64> {
    s.business
        .find_delivery(number)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

fn return_input(number: i64, lines: Vec<DeliveryLineInput>) -> DeliveryReturnInput {
    DeliveryReturnInput {
        date: "2026-02-07".into(),
        delivery_number: number,
        reason: "رفض العميل".into(),
        lines,
    }
}

fn held(s: &Shop, item: i64, warehouse: i64) -> i64 {
    s.business
        .stock_on_hand(item)
        .unwrap()
        .by_warehouse
        .iter()
        .find(|x| x.warehouse_id == warehouse)
        .map_or(0, |x| x.quantity)
}

fn books_agree(s: &Shop) {
    let value: i64 = [s.router, s.cable]
        .iter()
        .map(|&i| s.business.stock_value(i).unwrap())
        .sum();
    assert_eq!(balance_of(&s.business, "stock"), value);
    let tb = s.business.trial_balance("2026-12-31").unwrap();
    assert_eq!(tb.total_debit, tb.total_credit);
}

#[test]
fn a_return_brings_goods_back_at_the_delivery_cost_and_puts_them_back_on_the_order() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 4_000.0), give(lines[1], 50_000.0)]);
    let ids = note_lines(&s, note);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 265_000);

    let number = s
        .business
        .return_delivery(&return_input(
            note,
            vec![give(ids[0], 1_000.0), give(ids[1], 50_000.0)],
        ))
        .unwrap();

    assert_eq!(number, 1);
    // One router at 600 and fifty cables at 5 come back: COGS down by 850.
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 180_000);
    assert_eq!(held(&s, s.router, s.main), 7_000);
    assert_eq!(held(&s, s.cable, s.main), 100_000);
    books_agree(&s);

    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.lines[0].delivered, 3_000);
    assert_eq!(order.lines[1].delivered, 0);
    assert_eq!(order.status, "partly_delivered");
    // The order reserves what it promises again.
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 3_000);
    assert_eq!(s.business.reserved_stock(s.cable).unwrap().total, 50_000);

    let delivery = s.business.find_delivery(note).unwrap();
    assert_eq!(delivery.lines[0].returned, 1_000);
    assert_eq!(delivery.lines[1].returned, 50_000);
    // What it still holds: 3 routers at 1,000.
    assert_eq!(delivery.net, 300_000);
    assert_eq!(delivery.cost, 180_000);

    let notes = s.business.delivery_returns().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].number, 1);
    assert_eq!(notes[0].delivery_number, note);
    assert_eq!(notes[0].order_number, 1);
    assert_eq!(notes[0].customer_name, "شركة الأمل");
    assert_eq!(notes[0].reason, "رفض العميل");
    assert_eq!(notes[0].cost, 85_000);
    assert_eq!(notes[0].lines[0].quantity, 1_000);
}

#[test]
fn goods_go_back_to_the_warehouse_they_left_and_the_last_of_a_line_takes_what_is_left() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver_from(&s, Some(s.branch), vec![give(lines[0], 3_000.0)]);
    let id = note_lines(&s, note)[0];
    for _ in 0..3 {
        s.business
            .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
            .unwrap();
    }
    assert_eq!(held(&s, s.router, s.branch), 5_000);
    assert_eq!(held(&s, s.router, s.main), 10_000);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 0);
    assert_eq!(
        s.business
            .delivery_returns()
            .unwrap()
            .iter()
            .map(|n| n.number)
            .collect::<Vec<_>>(),
        vec![3, 2, 1]
    );
    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        ),
        "return_exceeds_delivery"
    );
    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.status, "open");
    books_agree(&s);
}

#[test]
fn on_a_closed_order_the_returned_quantity_stays_cancelled() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 2_000.0)]);
    s.business.cancel_sales_order(1).unwrap();
    assert_eq!(s.business.find_sales_order(1).unwrap().status, "closed");

    let id = note_lines(&s, note)[0];
    s.business
        .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        .unwrap();
    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.status, "closed");
    assert_eq!(order.lines[0].delivered, 1_000);
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 0);

    s.business
        .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        .unwrap();
    assert_eq!(s.business.find_sales_order(1).unwrap().status, "cancelled");
}

#[test]
fn an_invoice_bills_only_what_the_delivery_still_holds_and_an_invoiced_delivery_takes_no_return() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 4_000.0)]);
    let id = note_lines(&s, note)[0];
    s.business
        .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        .unwrap();
    assert_eq!(s.business.delivered_not_invoiced().unwrap().total, 300_000);

    let posted = s
        .business
        .invoice_deliveries(&DeliveryInvoiceInput {
            date: "2026-02-10".into(),
            delivery_numbers: vec![note],
            reference: None,
            notes: String::new(),
        })
        .unwrap();
    let invoice = s.business.find_sales_invoice(posted.number).unwrap();
    assert_eq!(invoice.lines[0].quantity, 3_000);
    assert_eq!(invoice.net, 300_000);

    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        ),
        "delivery_invoiced"
    );
    assert_eq!(
        code(s.business.void_delivery(note, "2026-02-11")),
        "delivery_invoiced"
    );
}

#[test]
fn a_fully_returned_delivery_leaves_nothing_to_invoice() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 2_000.0)]);
    let id = note_lines(&s, note)[0];
    s.business
        .return_delivery(&return_input(note, vec![give(id, 2_000.0)]))
        .unwrap();
    assert!(s.business.delivered_not_invoiced().unwrap().rows.is_empty());
    assert_eq!(
        code(s.business.invoice_deliveries(&DeliveryInvoiceInput {
            date: "2026-02-10".into(),
            delivery_numbers: vec![note],
            reference: None,
            notes: String::new(),
        })),
        "invoice_total_zero"
    );
}

#[test]
fn a_delivery_with_nothing_invoiced_or_returned_is_voided_by_reversal() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 6_000.0), give(lines[1], 10_000.0)]);

    s.business.void_delivery(note, "2026-02-06").unwrap();

    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 0);
    assert_eq!(held(&s, s.router, s.main), 10_000);
    assert_eq!(held(&s, s.cable, s.main), 100_000);
    books_agree(&s);
    let delivery = s.business.find_delivery(note).unwrap();
    assert_eq!(delivery.voided_on.as_deref(), Some("2026-02-06"));
    assert_eq!(delivery.net, 0);
    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.status, "open");
    assert_eq!(order.lines[0].delivered, 0);
    assert!(s.business.delivered_not_invoiced().unwrap().rows.is_empty());
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 6_000);

    assert_eq!(
        code(s.business.void_delivery(note, "2026-02-06")),
        "delivery_voided"
    );
    assert_eq!(
        code(s.business.return_delivery(&return_input(
            note,
            vec![give(note_lines(&s, note)[0], 1_000.0)]
        ))),
        "delivery_voided"
    );
    assert_eq!(
        code(s.business.invoice_deliveries(&DeliveryInvoiceInput {
            date: "2026-02-10".into(),
            delivery_numbers: vec![note],
            reference: None,
            notes: String::new(),
        })),
        "delivery_voided"
    );
    // The order's prices can change again, and it can be delivered again.
    s.business
        .update_sales_order(
            1,
            &SalesOrderInput {
                date: "2026-02-01".into(),
                customer_id: s.amal,
                warehouse_id: s.main,
                reference: "طلب 44".into(),
                notes: String::new(),
                quotation_number: None,
                credit_approval: None,
                lines: vec![
                    InvoiceLineInput::base(s.router, 6_000, 95_000),
                    InvoiceLineInput::base(s.cable, 50_000, 1_000),
                ],
            },
        )
        .unwrap();
    assert_eq!(
        s.business.find_sales_order(1).unwrap().lines[0]
            .line
            .unit_price,
        95_000
    );
    deliver(&s, vec![give(lines[0], 1_000.0)]);
}

#[test]
fn a_delivery_with_returns_cannot_be_voided_and_dates_cannot_go_back() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 2_000.0)]);
    let id = note_lines(&s, note)[0];
    assert_eq!(
        code(s.business.return_delivery(&DeliveryReturnInput {
            date: "2026-02-04".into(),
            ..return_input(note, vec![give(id, 1_000.0)])
        })),
        "date_range_invalid"
    );
    assert_eq!(
        code(s.business.void_delivery(note, "2026-02-04")),
        "date_range_invalid"
    );
    s.business
        .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        .unwrap();
    assert_eq!(
        code(s.business.void_delivery(note, "2026-02-08")),
        "delivery_has_returns"
    );
}

#[test]
fn returned_serials_must_be_ones_this_note_delivered() {
    let s = shop();
    let phone = s
        .business
        .add_item(&piece(&s.business, "موبايل", 500_000))
        .unwrap();
    s.business
        .set_item_serials(
            phone,
            &SerialSettings {
                serialised: true,
                warranty_months: 12.0,
            },
        )
        .unwrap();
    s.business
        .post_purchase_invoice(&manager_core::purchases::PurchaseInvoiceInput {
            date: "2026-01-02".into(),
            supplier_id: s.business.suppliers().unwrap()[0].id,
            warehouse_id: s.main,
            reference: String::new(),
            rate: None,
            lines: vec![manager_core::purchases::PurchaseLineInput {
                item_id: phone,
                unit: "base".into(),
                quantity: 3_000.0,
                unit_price: 300_000.0,
                serials: Some(vec!["IM-1".into(), "IM-2".into(), "IM-3".into()]),
            }],
        })
        .unwrap();
    let line = ordered(&s, vec![InvoiceLineInput::base(phone, 3_000, 450_000)])[0];
    let note = deliver(
        &s,
        vec![DeliveryLineInput {
            serials: Some(vec!["IM-1".into(), "IM-2".into()]),
            ..give(line, 2_000.0)
        }],
    );
    let id = note_lines(&s, note)[0];
    let with = |serial: &str| DeliveryLineInput {
        serials: Some(vec![serial.into()]),
        ..give(id, 1_000.0)
    };

    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        ),
        "serials_required"
    );
    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![with("IM-3")]))
        ),
        "serial_not_on_document"
    );
    s.business
        .return_delivery(&return_input(note, vec![with("IM-2")]))
        .unwrap();
    let history = s.business.find_serial("IM-2", "2026-03-01").unwrap();
    assert!(history[0].in_stock);
    assert_eq!(
        s.business.delivery_returns().unwrap()[0].lines[0].serials,
        vec!["IM-2".to_string()]
    );

    // Voiding a later note brings its serials back too.
    let again = deliver(
        &s,
        vec![DeliveryLineInput {
            serials: Some(vec!["IM-3".into()]),
            ..give(line, 1_000.0)
        }],
    );
    s.business.void_delivery(again, "2026-02-08").unwrap();
    assert!(s.business.find_serial("IM-3", "2026-03-01").unwrap()[0].in_stock);
}

#[test]
fn the_storekeeper_returns_and_voids_a_cashier_may_not() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 2_000.0)]);
    let id = note_lines(&s, note)[0];
    let cashier = signed_in(&s.business, "كاشير", "cashier");
    assert_eq!(
        code(cashier.return_delivery(&return_input(note, vec![give(id, 1_000.0)]))),
        "not_allowed"
    );
    assert_eq!(code(cashier.delivery_returns()), "not_allowed");
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    assert_eq!(
        code(accountant.void_delivery(note, "2026-02-06")),
        "not_allowed"
    );
    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    storekeeper
        .return_delivery(&return_input(note, vec![give(id, 1_000.0)]))
        .unwrap();
    assert_eq!(
        accountant.delivery_returns().unwrap()[0].returned_by,
        "مخزن"
    );
}

#[test]
fn a_bad_return_is_refused_and_nothing_is_written() {
    let s = shop();
    let lines = standard(&s);
    let note = deliver(&s, vec![give(lines[0], 2_000.0)]);
    let id = note_lines(&s, note)[0];
    assert_eq!(
        code(s.business.return_delivery(&return_input(note, vec![]))),
        "return_needs_lines"
    );
    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![give(999, 1_000.0)]))
        ),
        "line_not_found"
    );
    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(note, vec![give(id, 3_000.0)]))
        ),
        "return_exceeds_delivery"
    );
    assert_eq!(
        code(
            s.business
                .return_delivery(&return_input(9, vec![give(id, 1_000.0)]))
        ),
        "delivery_not_found"
    );
    assert!(s.business.delivery_returns().unwrap().is_empty());
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 120_000);
}
