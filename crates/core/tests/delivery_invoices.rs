//! Sales invoice from delivery notes (#123): the goods have already left, so the invoice
//! posts revenue, output VAT and the receivable only, at the order's prices.
mod common;

use common::*;
use manager_core::customers::CustomerInput;
use manager_core::deliveries::{DeliveryInput, DeliveryInvoiceInput, DeliveryLineInput};
use manager_core::invoices::{CreditLineInput, CreditNoteInput, InvoiceLineInput};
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
    nour: i64,
}

/** 10 routers at 600 and 100 cables at 5 in the main warehouse, 5 routers in the branch. */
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
    let customer = |name: &str| {
        business
            .add_customer(&CustomerInput {
                name: name.into(),
                ..Default::default()
            })
            .unwrap()
    };
    let amal = customer("شركة الأمل");
    let nour = customer("شركة النور");
    Shop {
        business,
        main,
        branch,
        router,
        cable,
        amal,
        nour,
    }
}

/** An order for a customer; its line ids. */
fn order(s: &Shop, customer_id: i64, reference: &str, lines: Vec<InvoiceLineInput>) -> Vec<i64> {
    let saved = s
        .business
        .save_sales_order(&SalesOrderInput {
            date: "2026-02-01".into(),
            customer_id,
            warehouse_id: s.main,
            reference: reference.into(),
            notes: String::new(),
            quotation_number: None,
            credit_approval: None,
            lines,
        })
        .unwrap();
    s.business
        .find_sales_order(saved.number)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

/** Order 1 for Amal: 6 routers at 1,000 and 50 cables at 10 less 20 discount. */
fn ordered(s: &Shop) -> Vec<i64> {
    order(
        s,
        s.amal,
        "طلب 44",
        vec![
            InvoiceLineInput::base(s.router, 6_000, 100_000),
            InvoiceLineInput::base(s.cable, 50_000, 1_000).with_discount(2_000),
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

fn deliver_from(
    s: &Shop,
    order_number: i64,
    warehouse_id: Option<i64>,
    lines: Vec<DeliveryLineInput>,
) -> i64 {
    s.business
        .save_delivery(&DeliveryInput {
            date: "2026-02-05".into(),
            order_number,
            warehouse_id,
            notes: String::new(),
            lines,
        })
        .unwrap()
        .number
}

fn deliver(s: &Shop, lines: Vec<DeliveryLineInput>) -> i64 {
    deliver_from(s, 1, None, lines)
}

fn invoice_input(numbers: &[i64]) -> DeliveryInvoiceInput {
    DeliveryInvoiceInput {
        date: "2026-02-10".into(),
        delivery_numbers: numbers.to_vec(),
        reference: None,
        notes: String::new(),
    }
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
fn deliveries_are_invoiced_at_the_orders_prices_with_revenue_vat_and_receivable_only() {
    let s = shop();
    let lines = ordered(&s);
    let first = deliver(&s, vec![give(lines[0], 4_000.0)]);
    let second = deliver(&s, vec![give(lines[0], 2_000.0), give(lines[1], 50_000.0)]);
    let stock_before = balance_of(&s.business, "stock");
    let cost_before = balance_of(&s.business, "cost_of_goods_sold");

    let posted = s
        .business
        .invoice_deliveries(&invoice_input(&[first, second]))
        .unwrap();

    // Routers 6 × 1,000 = 6,000; cables 50 × 10 − 20 = 480; net 6,480; VAT 14% = 907.20.
    assert_eq!(posted.total, 648_000 + 90_720);
    assert!(posted.below_zero.is_empty());
    assert_eq!(balance_of(&s.business, "sales"), -648_000);
    assert_eq!(balance_of(&s.business, "output_vat"), -90_720);
    assert_eq!(balance_of(&s.business, "receivables"), 738_720);
    // No stock or cost lines: they were posted by the deliveries.
    assert_eq!(balance_of(&s.business, "stock"), stock_before);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), cost_before);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 9_000);
    books_agree(&s);

    let invoice = s.business.find_sales_invoice(posted.number).unwrap();
    assert_eq!(invoice.customer_id, s.amal);
    assert_eq!(invoice.reference, "طلب 44");
    assert_eq!(invoice.deliveries, vec![first, second]);
    let rows: Vec<(i64, i64, i64, i64, i64)> = invoice
        .lines
        .iter()
        .map(|l| (l.item_id, l.quantity, l.unit_price, l.discount, l.net))
        .collect();
    assert_eq!(
        rows,
        vec![
            (s.router, 4_000, 100_000, 0, 400_000),
            (s.router, 2_000, 100_000, 0, 200_000),
            (s.cable, 50_000, 1_000, 2_000, 48_000),
        ]
    );
    assert_eq!(s.business.customer_balance(s.amal).unwrap(), 738_720);
}

#[test]
fn a_delivery_is_invoiced_once_and_leaves_the_delivered_not_invoiced_list() {
    let s = shop();
    let lines = ordered(&s);
    let first = deliver(&s, vec![give(lines[0], 4_000.0)]);
    let second = deliver(&s, vec![give(lines[0], 1_000.0)]);

    let posted = s
        .business
        .invoice_deliveries(&invoice_input(&[first]))
        .unwrap();

    let pending = s.business.delivered_not_invoiced().unwrap();
    assert_eq!(
        pending
            .rows
            .iter()
            .map(|r| r.delivery_number)
            .collect::<Vec<_>>(),
        vec![second]
    );
    assert_eq!(pending.total, 100_000);
    assert_eq!(
        s.business.find_delivery(first).unwrap().invoice_number,
        Some(posted.number)
    );
    assert_eq!(
        s.business.find_delivery(second).unwrap().invoice_number,
        None
    );

    assert_eq!(
        code(s.business.invoice_deliveries(&invoice_input(&[first]))),
        "delivery_invoiced"
    );
    assert_eq!(
        code(
            s.business
                .invoice_deliveries(&invoice_input(&[second, second]))
        ),
        "delivery_invoiced"
    );
    assert_eq!(s.business.sales_invoices().unwrap().len(), 1);
}

#[test]
fn deliveries_of_several_orders_of_one_customer_go_on_one_invoice_others_are_refused() {
    let s = shop();
    let lines = ordered(&s);
    let other = order(
        &s,
        s.amal,
        "طلب 45",
        vec![InvoiceLineInput::base(s.router, 1_000, 90_000)],
    );
    let nour = order(
        &s,
        s.nour,
        "",
        vec![InvoiceLineInput::base(s.cable, 1_000, 1_000)],
    );
    let a = deliver(&s, vec![give(lines[0], 1_000.0)]);
    let b = deliver_from(&s, 2, None, vec![give(other[0], 1_000.0)]);
    let c = deliver_from(&s, 3, None, vec![give(nour[0], 1_000.0)]);

    assert_eq!(
        code(s.business.invoice_deliveries(&invoice_input(&[a, c]))),
        "deliveries_customer_differs"
    );
    let posted = s
        .business
        .invoice_deliveries(&invoice_input(&[a, b]))
        .unwrap();
    assert_eq!(posted.total, 190_000 + 26_600);
    let invoice = s.business.find_sales_invoice(posted.number).unwrap();
    assert_eq!(invoice.reference, "طلب 44، طلب 45");
}

#[test]
fn a_part_delivery_bills_its_share_of_the_line_discount_and_the_parts_add_up() {
    let s = shop();
    // 3 cables at 10 less 1.00: 29.00 in all, delivered one at a time.
    let line = order(
        &s,
        s.amal,
        "",
        vec![InvoiceLineInput::base(s.cable, 3_000, 1_000).with_discount(100)],
    )[0];
    let numbers: Vec<i64> = (0..3)
        .map(|_| deliver(&s, vec![give(line, 1_000.0)]))
        .collect();
    let nets: Vec<i64> = numbers
        .iter()
        .map(|&n| s.business.find_delivery(n).unwrap().net)
        .collect();
    assert_eq!(nets.iter().sum::<i64>(), 2_900);

    let mut billed = 0;
    for &n in &numbers {
        let posted = s.business.invoice_deliveries(&invoice_input(&[n])).unwrap();
        let invoice = s.business.find_sales_invoice(posted.number).unwrap();
        assert_eq!(invoice.net, s.business.find_delivery(n).unwrap().net);
        billed += invoice.net;
    }
    assert_eq!(billed, 2_900);
}

#[test]
fn a_credit_note_on_it_brings_goods_back_to_the_warehouse_they_left_at_the_delivery_cost() {
    let s = shop();
    let lines = ordered(&s);
    let from_branch = deliver_from(&s, 1, Some(s.branch), vec![give(lines[0], 2_000.0)]);
    let posted = s
        .business
        .invoice_deliveries(&invoice_input(&[from_branch]))
        .unwrap();
    let invoice = s.business.find_sales_invoice(posted.number).unwrap();
    let held = |w: i64| {
        s.business
            .stock_on_hand(s.router)
            .unwrap()
            .by_warehouse
            .iter()
            .find(|x| x.warehouse_id == w)
            .map_or(0, |x| x.quantity)
    };
    assert_eq!(held(s.branch), 3_000);

    s.business
        .post_credit_note(&CreditNoteInput {
            date: "2026-02-12".into(),
            invoice_id: invoice.id,
            reason: "تالف".into(),
            lines: vec![CreditLineInput::new(invoice.lines[0].line_id, 1_000)],
        })
        .unwrap();

    assert_eq!(held(s.branch), 4_000);
    assert_eq!(held(s.main), 10_000);
    // One router back at the 600 it cost on delivery.
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 60_000);
    assert_eq!(balance_of(&s.business, "sales"), -100_000);
    books_agree(&s);
}

#[test]
fn serials_and_warranty_come_from_the_delivery_and_can_be_credited() {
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
    let line = order(
        &s,
        s.amal,
        "",
        vec![InvoiceLineInput::base(phone, 2_000, 450_000)],
    )[0];
    let number = deliver(
        &s,
        vec![DeliveryLineInput {
            serials: Some(vec!["IM-1".into(), "IM-2".into()]),
            ..give(line, 2_000.0)
        }],
    );
    let posted = s
        .business
        .invoice_deliveries(&invoice_input(&[number]))
        .unwrap();
    let invoice = s.business.find_sales_invoice(posted.number).unwrap();
    assert_eq!(
        invoice.lines[0].serials,
        vec!["IM-1".to_string(), "IM-2".to_string()]
    );
    assert_eq!(
        invoice.lines[0].warranty_ends.as_deref(),
        Some("2027-02-05")
    );

    s.business
        .post_credit_note(&CreditNoteInput {
            date: "2026-02-12".into(),
            invoice_id: invoice.id,
            reason: "مرتجع".into(),
            lines: vec![
                CreditLineInput::new(invoice.lines[0].line_id, 1_000).with_serials(&["IM-2"])
            ],
        })
        .unwrap();
    let history = s.business.find_serial("IM-2", "2026-03-01").unwrap();
    assert!(history[0].in_stock);
    assert_eq!(history[0].warehouse_id, Some(s.main));
}

#[test]
fn direct_invoices_keep_taking_stock_out() {
    let s = shop();
    s.business
        .post_sales_invoice(&manager_core::invoices::SalesInvoiceInput {
            date: "2026-02-10".into(),
            customer_id: s.amal,
            warehouse_id: s.main,
            lines: vec![InvoiceLineInput::base(s.router, 1_000, 100_000)],
            ..Default::default()
        })
        .unwrap();
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 14_000);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 60_000);
    assert!(s.business.sales_invoices().unwrap()[0]
        .deliveries
        .is_empty());
}

#[test]
fn the_accountant_invoices_a_storekeeper_or_cashier_may_not() {
    let s = shop();
    let lines = ordered(&s);
    let number = deliver(&s, vec![give(lines[0], 1_000.0)]);
    for role in ["storekeeper", "cashier"] {
        let user = signed_in(&s.business, role, role);
        assert_eq!(
            code(user.invoice_deliveries(&invoice_input(&[number]))),
            "not_allowed"
        );
    }
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    let priced = accountant
        .price_delivery_invoice("2026-02-10", &[number])
        .unwrap();
    assert_eq!(priced.total, 114_000);
    let posted = accountant
        .invoice_deliveries(&invoice_input(&[number]))
        .unwrap();
    assert_eq!(posted.total, 114_000);
    assert_eq!(
        s.business
            .find_sales_invoice(posted.number)
            .unwrap()
            .posted_by,
        "محاسب"
    );
}

#[test]
fn a_bad_invoice_from_deliveries_is_refused_and_nothing_is_written() {
    let s = shop();
    let lines = ordered(&s);
    let number = deliver(&s, vec![give(lines[0], 1_000.0)]);
    assert_eq!(
        code(s.business.invoice_deliveries(&invoice_input(&[]))),
        "invoice_needs_deliveries"
    );
    assert_eq!(
        code(s.business.invoice_deliveries(&invoice_input(&[number, 99]))),
        "delivery_not_found"
    );
    assert_eq!(
        code(s.business.invoice_deliveries(&DeliveryInvoiceInput {
            date: "10/02/2026".into(),
            ..invoice_input(&[number])
        })),
        "date_invalid"
    );
    assert!(s.business.sales_invoices().unwrap().is_empty());
    assert_eq!(balance_of(&s.business, "receivables"), 0);
    assert_eq!(s.business.delivered_not_invoiced().unwrap().rows.len(), 1);
}
