//! Goods receipts (#116): what arrives against a purchase order, into stock at the order's price.
mod common;

use common::*;
use manager_core::goods_receipts::{GoodsReceiptInput, GoodsReceiptLineInput};
use manager_core::items::{ItemInput, PackUnitInput};
use manager_core::purchase_orders::PurchaseOrderInput;
use manager_core::purchases::{PurchaseLineInput, SupplierInput};
use manager_core::serials::SerialSettings;
use manager_core::Business;

struct Shop {
    business: Business,
    main: i64,
    supplier: i64,
    router: i64,
    cable: i64,
}

fn shop() -> Shop {
    let business = new_shop();
    let main = main_warehouse(&business);
    let supplier = supplier(&business);
    let router = business
        .add_item(&ItemInput {
            pack: Some(PackUnitInput {
                name: "كرتونة".into(),
                size: 10_000.0,
                sale_price: 1_140_000.0,
                ..Default::default()
            }),
            ..piece(&business, "راوتر", 114_000)
        })
        .unwrap();
    let cable = business.add_item(&piece(&business, "كابل", 1_140)).unwrap();
    Shop {
        business,
        main,
        supplier,
        router,
        cable,
    }
}

fn line(item_id: i64, unit: &str, quantity: f64, unit_price: f64) -> PurchaseLineInput {
    PurchaseLineInput {
        item_id,
        unit: unit.into(),
        quantity,
        unit_price,
        serials: None,
    }
}

/** Order 1: two cartons of routers at 80,000 a carton, and 100 cables at 5. */
fn ordered(s: &Shop) -> Vec<i64> {
    s.business
        .save_purchase_order(&PurchaseOrderInput {
            date: "2026-03-01".into(),
            supplier_id: s.supplier,
            warehouse_id: s.main,
            reference: "طلب 7".into(),
            notes: String::new(),
            rate: None,
            lines: vec![
                line(s.router, "pack", 2_000.0, 8_000_000.0),
                line(s.cable, "base", 100_000.0, 500.0),
            ],
        })
        .unwrap();
    s.business
        .find_purchase_order(1)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

fn take(line_id: i64, quantity: f64) -> GoodsReceiptLineInput {
    GoodsReceiptLineInput {
        line_id,
        quantity,
        serials: None,
    }
}

fn receipt(order_number: i64, lines: Vec<GoodsReceiptLineInput>) -> GoodsReceiptInput {
    GoodsReceiptInput {
        date: "2026-03-05".into(),
        order_number,
        warehouse_id: None,
        rate: None,
        reference: "إذن المورد 31".into(),
        notes: String::new(),
        lines,
    }
}

/** The stock account agrees with the stock each item holds, and the books balance. */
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
fn a_receipt_takes_part_of_an_order_into_stock_at_the_order_price_owing_nothing_yet() {
    let s = shop();
    let lines = ordered(&s);

    let number = s
        .business
        .save_goods_receipt(&receipt(
            1,
            vec![take(lines[0], 1_000.0), take(lines[1], 40_000.0)],
        ))
        .unwrap();

    assert_eq!(number, 1);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 10_000);
    assert_eq!(s.business.average_cost(s.router).unwrap(), 800_000);
    // One carton at 80,000 and 40 cables at 5: Dr Stock, Cr Goods received not invoiced.
    assert_eq!(balance_of(&s.business, "stock"), 8_020_000);
    assert_eq!(balance_of(&s.business, "goods_received"), -8_020_000);
    assert_eq!(balance_of(&s.business, "input_vat"), 0);
    assert_eq!(s.business.supplier_balance(s.supplier).unwrap(), 0);
    books_agree(&s);

    let order = s.business.find_purchase_order(1).unwrap();
    assert_eq!(order.status, "partly_received");
    assert_eq!(order.lines[0].received, 1_000);
    assert_eq!(order.lines[1].received, 40_000);
    assert_eq!(s.business.incoming_stock(s.router).unwrap().total, 10_000);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 60_000);

    let found = s.business.find_goods_receipt(1).unwrap();
    assert_eq!(found.order_number, 1);
    assert_eq!(found.supplier_name, "المورد");
    assert_eq!(found.warehouse_id, s.main);
    assert_eq!(found.reference, "إذن المورد 31");
    assert_eq!(found.value, 8_020_000);
    assert_eq!(found.lines[0].unit_name, "كرتونة");
    assert_eq!(found.lines[0].quantity, 1_000);
    assert_eq!(found.lines[0].value, 8_000_000);
}

#[test]
fn several_receipts_complete_an_order_and_more_than_ordered_is_refused() {
    let s = shop();
    let lines = ordered(&s);
    s.business
        .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        .unwrap();

    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_500.0)]))
        ),
        "receipt_exceeds_order"
    );
    let second = s
        .business
        .save_goods_receipt(&receipt(
            1,
            vec![take(lines[0], 1_000.0), take(lines[1], 100_000.0)],
        ))
        .unwrap();

    assert_eq!(second, 2);
    assert_eq!(
        s.business.find_purchase_order(1).unwrap().status,
        "received"
    );
    assert_eq!(s.business.incoming_stock(s.router).unwrap().total, 0);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 20_000);
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[1], 1_000.0)]))
        ),
        "order_not_open"
    );
    // A fully received order is no longer open to receive into or cancel.
    assert_eq!(code(s.business.cancel_purchase_order(1)), "order_not_open");
    let numbers: Vec<i64> = s
        .business
        .goods_receipts()
        .unwrap()
        .iter()
        .map(|r| r.number)
        .collect();
    assert_eq!(numbers, vec![2, 1]);
    books_agree(&s);
}

#[test]
fn goods_can_be_received_into_another_warehouse_than_the_order_names() {
    let s = shop();
    let lines = ordered(&s);
    let branch = s.business.add_warehouse("مخزن الفرع").unwrap();

    s.business
        .save_goods_receipt(&GoodsReceiptInput {
            warehouse_id: Some(branch),
            ..receipt(1, vec![take(lines[0], 1_000.0)])
        })
        .unwrap();

    let held = s.business.stock_on_hand(s.router).unwrap();
    assert_eq!(held.by_warehouse[0].warehouse_id, branch);
    assert_eq!(held.by_warehouse[0].quantity, 10_000);
    assert_eq!(
        s.business.find_goods_receipt(1).unwrap().warehouse_id,
        branch
    );
}

#[test]
fn closing_a_part_received_order_cancels_the_rest() {
    let s = shop();
    let lines = ordered(&s);
    s.business
        .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        .unwrap();
    // Once goods have come in, the order's lines stay as they were.
    let changed = PurchaseOrderInput {
        date: "2026-03-01".into(),
        supplier_id: s.supplier,
        warehouse_id: s.main,
        reference: String::new(),
        notes: String::new(),
        rate: None,
        lines: vec![line(s.cable, "base", 1_000.0, 500.0)],
    };
    assert_eq!(
        code(s.business.update_purchase_order(1, &changed)),
        "order_has_receipts"
    );

    s.business.cancel_purchase_order(1).unwrap();

    assert_eq!(s.business.find_purchase_order(1).unwrap().status, "closed");
    assert_eq!(s.business.incoming_stock(s.router).unwrap().total, 0);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 0);
    // What came in stays in stock.
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 10_000);
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[1], 1_000.0)]))
        ),
        "order_not_open"
    );
}

#[test]
fn a_serialised_item_needs_its_serials_on_the_receipt() {
    let s = shop();
    s.business
        .set_item_serials(
            s.router,
            &SerialSettings {
                serialised: true,
                warranty_months: 12.0,
            },
        )
        .unwrap();
    let lines = ordered(&s);

    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        ),
        "serials_required"
    );
    let serials: Vec<String> = (1..=10).map(|n| format!("RT-{n:03}")).collect();
    s.business
        .save_goods_receipt(&receipt(
            1,
            vec![GoodsReceiptLineInput {
                serials: Some(serials.clone()),
                ..take(lines[0], 1_000.0)
            }],
        ))
        .unwrap();

    let held: Vec<String> = s
        .business
        .item_serials(s.router)
        .unwrap()
        .into_iter()
        .map(|u| u.serial)
        .collect();
    assert_eq!(held, serials);
    assert_eq!(
        s.business.find_goods_receipt(1).unwrap().lines[0].serials,
        serials
    );
    let history = s.business.find_serial("RT-004", "2026-03-10").unwrap();
    let bought = history[0].purchase.as_ref().unwrap();
    assert_eq!(bought.supplier_name, "المورد");
    assert_eq!(bought.date, "2026-03-05");
}

#[test]
fn what_was_received_and_not_yet_invoiced_matches_the_clearing_account() {
    let s = shop();
    let lines = ordered(&s);
    s.business
        .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        .unwrap();
    s.business
        .save_goods_receipt(&receipt(1, vec![take(lines[1], 10_000.0)]))
        .unwrap();

    let report = s.business.received_not_invoiced().unwrap();

    let rows: Vec<(i64, i64, i64)> = report
        .rows
        .iter()
        .map(|r| (r.receipt_number, r.order_number, r.value))
        .collect();
    assert_eq!(rows, vec![(1, 1, 8_000_000), (2, 1, 5_000)]);
    assert_eq!(report.rows[0].supplier_name, "المورد");
    assert_eq!(report.total, 8_005_000);
    assert_eq!(balance_of(&s.business, "goods_received"), -report.total);
}

#[test]
fn a_foreign_order_is_received_at_its_price_times_the_order_rate() {
    let s = shop();
    let shenzhen = s
        .business
        .add_supplier(&SupplierInput {
            name: "Shenzhen Net".into(),
            currency: Some("USD".into()),
            ..Default::default()
        })
        .unwrap();
    s.business
        .save_purchase_order(&PurchaseOrderInput {
            date: "2026-03-01".into(),
            supplier_id: shenzhen,
            warehouse_id: s.main,
            reference: String::new(),
            notes: String::new(),
            rate: Some(48_500_000.0),
            lines: vec![line(s.router, "base", 10_000.0, 2_000.0)],
        })
        .unwrap();
    let line_id = s.business.find_purchase_order(1).unwrap().lines[0].line_id;

    s.business
        .save_goods_receipt(&receipt(1, vec![take(line_id, 10_000.0)]))
        .unwrap();

    // 10 routers at $20, at 48.5 EGP to the dollar.
    assert_eq!(balance_of(&s.business, "stock"), 970_000);
    assert_eq!(s.business.find_goods_receipt(1).unwrap().value, 970_000);
    books_agree(&s);
}

#[test]
fn a_bad_receipt_is_refused_and_nothing_is_written() {
    let s = shop();
    let lines = ordered(&s);
    assert_eq!(
        code(s.business.save_goods_receipt(&receipt(1, vec![]))),
        "receipt_needs_lines"
    );
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[0], 0.0)]))
        ),
        "quantity_invalid"
    );
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(9_999, 1_000.0)]))
        ),
        "order_line_not_found"
    );
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(42, vec![take(lines[0], 1_000.0)]))
        ),
        "order_not_found"
    );
    assert_eq!(
        code(s.business.find_goods_receipt(1)),
        "goods_receipt_not_found"
    );
    // A good first line and a bad second one: nothing is kept.
    assert_eq!(
        code(s.business.save_goods_receipt(&receipt(
            1,
            vec![take(lines[0], 1_000.0), take(lines[1], 200_000.0)]
        ))),
        "receipt_exceeds_order"
    );
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 0);
    assert!(s.business.goods_receipts().unwrap().is_empty());
    assert_eq!(balance_of(&s.business, "stock"), 0);

    s.business.cancel_purchase_order(1).unwrap();
    assert_eq!(
        s.business.find_purchase_order(1).unwrap().status,
        "cancelled"
    );
    assert_eq!(
        code(
            s.business
                .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        ),
        "order_not_open"
    );
}

#[test]
fn a_storekeeper_receives_an_accountant_sees_receipts_a_cashier_does_not() {
    let s = shop();
    let lines = ordered(&s);

    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    storekeeper
        .save_goods_receipt(&receipt(1, vec![take(lines[0], 1_000.0)]))
        .unwrap();
    assert_eq!(
        storekeeper.find_goods_receipt(1).unwrap().received_by,
        "مخزن"
    );

    let accountant = signed_in(&s.business, "محاسب", "accountant");
    assert_eq!(
        code(accountant.save_goods_receipt(&receipt(1, vec![take(lines[1], 1_000.0)]))),
        "not_allowed"
    );
    assert_eq!(accountant.goods_receipts().unwrap().len(), 1);
    assert_eq!(accountant.received_not_invoiced().unwrap().total, 8_000_000);

    let cashier = signed_in(&s.business, "كاشير", "cashier");
    assert_eq!(code(cashier.goods_receipts()), "not_allowed");
}
