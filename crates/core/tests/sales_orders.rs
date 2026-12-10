//! Sales orders (#121): priced and fixed, posting nothing; an open order reserves its quantity.
mod common;

use common::*;
use manager_core::customers::CustomerInput;
use manager_core::invoices::InvoiceLineInput;
use manager_core::quotations::QuotationInput;
use manager_core::sales_orders::SalesOrderInput;
use manager_core::Business;

struct Shop {
    business: Business,
    main: i64,
    branch: i64,
    router: i64,
    cable: i64,
    amal: i64,
}

/** 10 routers and 100 cables in the main warehouse; a customer with a 30,000.00 credit limit. */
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
            credit_limit: Some(3_000_000.0),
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

fn order(s: &Shop, lines: Vec<InvoiceLineInput>) -> SalesOrderInput {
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

#[test]
fn an_order_fixes_its_prices_posts_nothing_and_reserves_its_quantity() {
    let s = shop();
    let before = s.business.trial_balance("2026-12-31").unwrap();

    let saved = s
        .business
        .save_sales_order(&order(
            &s,
            vec![
                InvoiceLineInput::base(s.router, 4_000, 100_000),
                InvoiceLineInput::base(s.cable, 20_000, 1_000),
            ],
        ))
        .unwrap();

    assert_eq!(saved.number, 1);
    assert!(saved.short.is_empty());
    // 4 x 1,000 + 20 x 10, plus 14% VAT.
    assert_eq!(saved.total, 478_800);
    let after = s.business.trial_balance("2026-12-31").unwrap();
    assert_eq!(after.total_debit, before.total_debit);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 10_000);

    let found = s.business.find_sales_order(1).unwrap();
    assert_eq!(found.status, "open");
    assert_eq!(found.customer_name, "شركة الأمل");
    assert_eq!(found.total, 478_800);
    assert_eq!(found.lines[0].line.unit_price, 100_000);
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 4_000);
    let available = s.business.available_stock(s.router).unwrap();
    assert_eq!(available.total, 6_000);
    assert_eq!(available.by_warehouse[0].warehouse_id, s.main);
    assert_eq!(available.by_warehouse[0].quantity, 6_000);
}

#[test]
fn ordering_more_than_is_available_warns_and_never_blocks() {
    let s = shop();
    s.business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 8_000, 100_000)],
        ))
        .unwrap();

    let second = s
        .business
        .save_sales_order(&order(
            &s,
            vec![
                InvoiceLineInput::base(s.router, 3_000, 100_000),
                InvoiceLineInput::base(s.cable, 1_000, 1_000),
            ],
        ))
        .unwrap();

    assert_eq!(second.short, vec![s.router]);
    assert_eq!(s.business.available_stock(s.router).unwrap().total, -1_000);
    // An order on a warehouse holding nothing is short too.
    let branch = s
        .business
        .save_sales_order(&SalesOrderInput {
            warehouse_id: s.branch,
            ..order(&s, vec![InvoiceLineInput::base(s.cable, 1_000, 1_000)])
        })
        .unwrap();
    assert_eq!(branch.short, vec![s.cable]);
    let reserved = s.business.reserved_stock(s.cable).unwrap();
    assert_eq!(reserved.by_warehouse.len(), 2);
}

#[test]
fn an_order_past_the_credit_limit_needs_a_managers_approval() {
    let s = shop();
    s.business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 2_000, 1_000_000)],
        ))
        .unwrap();

    // 22,800 is already on order: another 11,400 takes the customer 4,200 past 30,000.
    let refused = s
        .business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 1_000, 1_000_000)],
        ))
        .unwrap_err();
    assert_eq!(
        (refused.code, refused.amount),
        ("credit_limit_exceeded", Some(420_000))
    );

    let accountant = signed_in(&s.business, "محاسب", "accountant");
    s.business
        .add_user(&manager_core::users::NewUser {
            name: "المدير".into(),
            role: "manager".into(),
            password: "654321".into(),
        })
        .unwrap();
    accountant
        .save_sales_order(&SalesOrderInput {
            credit_approval: Some(manager_core::users::Credentials {
                name: "المدير".into(),
                password: "654321".into(),
            }),
            ..order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1_000_000)])
        })
        .unwrap();
    // A cancelled order no longer counts against the limit.
    s.business.cancel_sales_order(2).unwrap();
    s.business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 1_000, 500_000)],
        ))
        .unwrap();
}

#[test]
fn an_open_order_is_edited_or_cancelled_and_its_reservation_follows() {
    let s = shop();
    s.business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 4_000, 100_000)],
        ))
        .unwrap();

    let edited = s
        .business
        .update_sales_order(
            1,
            &order(&s, vec![InvoiceLineInput::base(s.router, 7_000, 90_000)]),
        )
        .unwrap();
    assert_eq!(edited.number, 1);
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 7_000);
    assert_eq!(
        s.business.find_sales_order(1).unwrap().lines[0]
            .line
            .unit_price,
        90_000
    );

    s.business.cancel_sales_order(1).unwrap();
    assert_eq!(s.business.find_sales_order(1).unwrap().status, "cancelled");
    assert_eq!(s.business.reserved_stock(s.router).unwrap().total, 0);
    assert_eq!(code(s.business.cancel_sales_order(1)), "order_not_open");
    assert_eq!(
        code(s.business.update_sales_order(
            1,
            &order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1)])
        )),
        "order_not_open"
    );
    // Numbers stay gap-free.
    let next = s
        .business
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 1_000, 100_000)],
        ))
        .unwrap();
    assert_eq!(next.number, 2);
    let open: Vec<i64> = s
        .business
        .open_sales_orders()
        .unwrap()
        .iter()
        .map(|o| o.number)
        .collect();
    assert_eq!(open, vec![2]);
}

#[test]
fn an_order_from_a_quotation_marks_it_converted() {
    let s = shop();
    s.business
        .save_quotation(&QuotationInput {
            date: "2026-01-25".into(),
            valid_until: "2026-02-25".into(),
            customer_id: s.amal,
            lines: vec![InvoiceLineInput::base(s.router, 2_000, 95_000)],
            ..Default::default()
        })
        .unwrap();

    s.business
        .save_sales_order(&SalesOrderInput {
            quotation_number: Some(1),
            ..order(&s, vec![InvoiceLineInput::base(s.router, 2_000, 95_000)])
        })
        .unwrap();

    let quotation = s.business.find_quotation(1, "2026-02-01").unwrap();
    assert_eq!(quotation.status, "converted");
    assert_eq!(quotation.order_number, Some(1));
    assert_eq!(
        s.business.find_sales_order(1).unwrap().quotation_number,
        Some(1)
    );
    assert_eq!(
        code(s.business.save_sales_order(&SalesOrderInput {
            quotation_number: Some(1),
            ..order(&s, vec![InvoiceLineInput::base(s.router, 2_000, 95_000)])
        })),
        "quotation_converted"
    );
}

#[test]
fn a_bad_order_is_refused_and_nothing_is_written() {
    let s = shop();
    let refused = |input: SalesOrderInput| code(s.business.save_sales_order(&input));
    assert_eq!(refused(order(&s, vec![])), "invoice_needs_lines");
    assert_eq!(
        refused(SalesOrderInput {
            customer_id: 999,
            ..order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1)])
        }),
        "customer_not_found"
    );
    assert_eq!(
        refused(SalesOrderInput {
            warehouse_id: 999,
            ..order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1)])
        }),
        "warehouse_not_found"
    );
    assert_eq!(
        refused(SalesOrderInput {
            quotation_number: Some(7),
            ..order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1)])
        }),
        "quotation_not_found"
    );
    assert_eq!(
        refused(order(&s, vec![InvoiceLineInput::base(s.router, 0, 1)])),
        "quantity_invalid"
    );
    assert_eq!(code(s.business.find_sales_order(1)), "order_not_found");
    assert!(s.business.sales_orders().unwrap().is_empty());
}

#[test]
fn the_manager_and_accountant_order_the_storekeeper_sees_the_cashier_does_not() {
    let s = shop();
    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    assert_eq!(
        code(
            storekeeper
                .save_sales_order(&order(&s, vec![InvoiceLineInput::base(s.router, 1_000, 1)]))
        ),
        "not_allowed"
    );
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    accountant
        .save_sales_order(&order(
            &s,
            vec![InvoiceLineInput::base(s.router, 1_000, 100_000)],
        ))
        .unwrap();
    assert_eq!(storekeeper.sales_orders().unwrap()[0].prepared_by, "محاسب");
    let cashier = signed_in(&s.business, "كاشير", "cashier");
    assert_eq!(code(cashier.sales_orders()), "not_allowed");
    assert_eq!(cashier.available_stock(s.router).unwrap().total, 9_000);
}
