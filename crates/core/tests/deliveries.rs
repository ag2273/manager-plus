//! Delivery notes (#122): goods leave against a sales order at average cost.
mod common;

use common::*;
use manager_core::customers::CustomerInput;
use manager_core::deliveries::{DeliveryInput, DeliveryLineInput};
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

/** 10 routers at 600 and 100 cables at 5 in the main warehouse. */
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

fn order_input(s: &Shop, lines: Vec<InvoiceLineInput>) -> SalesOrderInput {
    SalesOrderInput {
        date: "2026-02-01".into(),
        customer_id: s.amal,
        warehouse_id: s.main,
        reference: "طلب 44".into(),
        notes: String::new(),
        quotation_number: None,
        credit_approval: None,
        lines,
    }
}

/** Order 1: 6 routers at 1,000 and 50 cables at 10; its line ids. */
fn ordered(s: &Shop) -> Vec<i64> {
    s.business
        .save_sales_order(&order_input(
            s,
            vec![
                InvoiceLineInput::base(s.router, 6_000, 100_000),
                InvoiceLineInput::base(s.cable, 50_000, 1_000),
            ],
        ))
        .unwrap();
    s.business
        .find_sales_order(1)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

fn give(line_id: i64, quantity: f64) -> DeliveryLineInput {
    DeliveryLineInput {
        line_id,
        quantity,
        serials: None,
    }
}

fn deliver(
    s: &Shop,
    lines: Vec<DeliveryLineInput>,
) -> manager_core::Result<manager_core::deliveries::SavedDelivery> {
    s.business.save_delivery(&DeliveryInput {
        date: "2026-02-05".into(),
        order_number: 1,
        warehouse_id: None,
        notes: String::new(),
        lines,
    })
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
fn a_delivery_takes_stock_out_at_average_cost_and_releases_the_reservation() {
    let s = shop();
    let lines = ordered(&s);

    let saved = deliver(&s, vec![give(lines[0], 4_000.0), give(lines[1], 20_000.0)]).unwrap();

    assert_eq!(saved.number, 1);
    // 4 routers at 600 and 20 cables at 5: Dr Cost of goods sold, Cr Stock; no revenue yet.
    assert_eq!(saved.cost, 250_000);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 250_000);
    assert_eq!(balance_of(&s.business, "sales"), 0);
    assert_eq!(s.business.customer_balance(s.amal).unwrap(), 0);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 6_000);
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 2_000);
    assert_eq!(s.business.available_stock(s.router).unwrap().total, 4_000);
    books_agree(&s);

    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.status, "partly_delivered");
    assert_eq!(order.lines[0].delivered, 4_000);
    let note = s.business.find_delivery(1).unwrap();
    assert_eq!(note.order_number, 1);
    assert_eq!(note.customer_name, "شركة الأمل");
    assert_eq!(note.lines[0].quantity, 4_000);
    assert_eq!(note.lines[0].unit_price, 100_000);
    assert_eq!(note.cost, 250_000);
}

#[test]
fn several_deliveries_complete_an_order_and_more_than_ordered_is_refused() {
    let s = shop();
    let lines = ordered(&s);
    deliver(&s, vec![give(lines[0], 4_000.0)]).unwrap();

    assert_eq!(
        code(deliver(&s, vec![give(lines[0], 3_000.0)])),
        "delivery_exceeds_order"
    );
    deliver(&s, vec![give(lines[0], 2_000.0), give(lines[1], 50_000.0)]).unwrap();

    assert_eq!(s.business.find_sales_order(1).unwrap().status, "delivered");
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 0);
    assert_eq!(
        code(deliver(&s, vec![give(lines[1], 1.0)])),
        "order_not_open"
    );
    assert_eq!(s.business.deliveries().unwrap().len(), 2);
    assert_eq!(s.business.deliveries().unwrap()[0].number, 2);
}

#[test]
fn delivering_beyond_what_is_held_warns_as_an_invoice_does() {
    let s = shop();
    s.business
        .save_sales_order(&order_input(
            &s,
            vec![InvoiceLineInput::base(s.router, 12_000, 100_000)],
        ))
        .unwrap();
    let line = s.business.find_sales_order(1).unwrap().lines[0].line_id;

    let saved = deliver(&s, vec![give(line, 12_000.0)]).unwrap();

    assert_eq!(saved.below_zero, vec![s.router]);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, -2_000);
    books_agree(&s);
}

#[test]
fn goods_can_leave_from_another_warehouse_than_the_order_names() {
    let s = shop();
    let lines = ordered(&s);
    s.business
        .transfer_stock(&manager_core::stock::TransferInput {
            date: "2026-01-10".into(),
            from: s.main,
            to: s.branch,
            memo: String::new(),
            lines: vec![manager_core::stock::UnitLine {
                item_id: s.router,
                unit: "base".into(),
                quantity: 5_000.0,
                serials: None,
            }],
        })
        .unwrap();

    s.business
        .save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number: 1,
            warehouse_id: Some(s.branch),
            notes: String::new(),
            lines: vec![give(lines[0], 2_000.0)],
        })
        .unwrap();

    let held = s.business.stock_on_hand(s.router).unwrap();
    assert_eq!(
        held.by_warehouse
            .iter()
            .find(|w| w.warehouse_id == s.branch)
            .unwrap()
            .quantity,
        3_000
    );
    assert_eq!(s.business.find_delivery(1).unwrap().warehouse_id, s.branch);
    // The reservation stays on the order's warehouse, for what is still to deliver.
    assert_eq!(
        s.business.reserved_stock(s.router).unwrap().by_warehouse[0].warehouse_id,
        s.main
    );
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 4_000);
}

#[test]
fn a_serialised_item_needs_its_serials_and_its_warranty_starts_on_delivery() {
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
                quantity: 2_000.0,
                unit_price: 300_000.0,
                serials: Some(vec!["IM-1".into(), "IM-2".into()]),
            }],
        })
        .unwrap();
    s.business
        .save_sales_order(&order_input(
            &s,
            vec![InvoiceLineInput::base(phone, 2_000, 450_000)],
        ))
        .unwrap();
    let line = s.business.find_sales_order(1).unwrap().lines[0].line_id;

    assert_eq!(
        code(deliver(&s, vec![give(line, 1_000.0)])),
        "serials_required"
    );
    deliver(
        &s,
        vec![DeliveryLineInput {
            serials: Some(vec!["IM-2".into()]),
            ..give(line, 1_000.0)
        }],
    )
    .unwrap();

    let note = s.business.find_delivery(1).unwrap();
    assert_eq!(note.lines[0].serials, vec!["IM-2".to_string()]);
    assert_eq!(note.lines[0].warranty_ends.as_deref(), Some("2027-02-05"));
    let history = s.business.find_serial("IM-2", "2026-03-01").unwrap();
    let sale = history[0].sale.as_ref().unwrap();
    assert_eq!(sale.date, "2026-02-05");
    assert_eq!(sale.customer_name.as_deref(), Some("شركة الأمل"));
    assert_eq!(history[0].warranty_ends.as_deref(), Some("2027-02-05"));
    assert!(history[0].under_warranty);
}

#[test]
fn a_part_delivered_order_is_closed_and_the_rest_is_cancelled() {
    let s = shop();
    let lines = ordered(&s);
    deliver(&s, vec![give(lines[0], 4_000.0)]).unwrap();

    s.business.cancel_sales_order(1).unwrap();

    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.status, "closed");
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 0);
    assert_eq!(
        code(deliver(&s, vec![give(lines[0], 1_000.0)])),
        "order_not_open"
    );
}

#[test]
fn after_a_delivery_only_what_is_undelivered_changes_or_lines_are_added() {
    let s = shop();
    let lines = ordered(&s);
    deliver(&s, vec![give(lines[0], 4_000.0)]).unwrap();
    let update =
        |lines: Vec<InvoiceLineInput>| s.business.update_sales_order(1, &order_input(&s, lines));

    // Routers down to the 4 delivered, cables dropped, switches added.
    let sw = s
        .business
        .add_item(&piece(&s.business, "سويتش", 22_800))
        .unwrap();
    update(vec![
        InvoiceLineInput::base(s.router, 4_000, 100_000),
        InvoiceLineInput::base(sw, 2_000, 20_000),
    ])
    .unwrap();
    let order = s.business.find_sales_order(1).unwrap();
    assert_eq!(order.lines.len(), 2);
    assert_eq!(order.lines[0].line_id, lines[0]);
    assert_eq!(order.lines[0].delivered, 4_000);
    assert_eq!(order.lines[1].line.item_id, sw);
    assert_eq!(order.status, "partly_delivered");

    assert_eq!(
        code(update(vec![InvoiceLineInput::base(
            s.router, 3_000, 100_000
        )])),
        "order_line_delivered"
    );
    assert_eq!(
        code(update(vec![InvoiceLineInput::base(
            s.router, 4_000, 90_000
        )])),
        "order_line_delivered"
    );
    assert_eq!(
        code(update(vec![InvoiceLineInput::base(sw, 1_000, 20_000)])),
        "order_line_delivered"
    );
}

#[test]
fn backorders_and_delivered_not_invoiced_reports() {
    let s = shop();
    let lines = ordered(&s);
    deliver(&s, vec![give(lines[0], 4_000.0)]).unwrap();

    let back = s.business.backorders().unwrap();
    let rows: Vec<(i64, i64, i64, i64)> = back
        .iter()
        .map(|r| (r.order_number, r.item_id, r.ordered, r.remaining))
        .collect();
    assert_eq!(
        rows,
        vec![(1, s.router, 6_000, 2_000), (1, s.cable, 50_000, 50_000)]
    );
    assert_eq!(back[0].customer_name, "شركة الأمل");

    let pending = s.business.delivered_not_invoiced().unwrap();
    assert_eq!(pending.rows.len(), 1);
    assert_eq!(pending.rows[0].delivery_number, 1);
    // Four routers at 1,000 before VAT.
    assert_eq!(pending.rows[0].net, 400_000);
    assert_eq!(pending.total, 400_000);
}

#[test]
fn a_storekeeper_delivers_an_accountant_sees_a_cashier_does_not() {
    let s = shop();
    let lines = ordered(&s);
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    assert_eq!(
        code(accountant.save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number: 1,
            warehouse_id: None,
            notes: String::new(),
            lines: vec![give(lines[0], 1_000.0)],
        })),
        "not_allowed"
    );
    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    storekeeper
        .save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number: 1,
            warehouse_id: None,
            notes: String::new(),
            lines: vec![give(lines[0], 1_000.0)],
        })
        .unwrap();
    assert_eq!(accountant.deliveries().unwrap()[0].delivered_by, "مخزن");
    assert_eq!(storekeeper.backorders().unwrap().len(), 2);
    assert_eq!(accountant.delivered_not_invoiced().unwrap().rows.len(), 1);
    let cashier = signed_in(&s.business, "كاشير", "cashier");
    assert_eq!(code(cashier.deliveries()), "not_allowed");
}

#[test]
fn a_bad_delivery_is_refused_and_nothing_is_written() {
    let s = shop();
    let lines = ordered(&s);
    assert_eq!(code(deliver(&s, vec![])), "delivery_needs_lines");
    assert_eq!(
        code(deliver(&s, vec![give(999, 1_000.0)])),
        "order_line_not_found"
    );
    assert_eq!(
        code(deliver(&s, vec![give(lines[0], 0.0)])),
        "quantity_invalid"
    );
    assert_eq!(
        code(s.business.save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number: 9,
            warehouse_id: None,
            notes: String::new(),
            lines: vec![give(lines[0], 1_000.0)],
        })),
        "order_not_found"
    );
    assert!(s.business.deliveries().unwrap().is_empty());
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 0);
}
