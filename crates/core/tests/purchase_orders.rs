//! Purchase orders (#115): what was ordered from a supplier, posting nothing until goods arrive.
mod common;

use common::*;
use manager_core::items::{ItemInput, PackUnitInput};
use manager_core::purchase_orders::PurchaseOrderInput;
use manager_core::purchases::{PurchaseLineInput, SupplierInput};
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

fn order(s: &Shop, lines: Vec<PurchaseLineInput>) -> PurchaseOrderInput {
    PurchaseOrderInput {
        date: "2026-03-01".into(),
        supplier_id: s.supplier,
        warehouse_id: s.main,
        reference: "طلب 7".into(),
        notes: "التسليم في المخزن".into(),
        rate: None,
        lines,
    }
}

#[test]
fn an_order_is_numbered_priced_like_an_invoice_and_posts_nothing() {
    let s = shop();
    let before = s.business.trial_balance("2026-12-31").unwrap();

    let first = s
        .business
        .save_purchase_order(&order(
            &s,
            vec![
                line(s.router, "pack", 2_000.0, 8_000_000.0),
                line(s.cable, "base", 100_000.0, 500.0),
            ],
        ))
        .unwrap();
    let second = s
        .business
        .save_purchase_order(&order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)]))
        .unwrap();

    assert_eq!((first, second), (1, 2));
    let found = s.business.find_purchase_order(1).unwrap();
    assert_eq!(found.status, "open");
    assert_eq!(found.supplier_name, "المورد");
    assert_eq!(found.reference, "طلب 7");
    assert_eq!(found.notes, "التسليم في المخزن");
    assert_eq!(found.lines.len(), 2);
    assert_eq!(found.lines[0].name_ar, "راوتر");
    assert_eq!(found.lines[0].unit_name, "كرتونة");
    assert_eq!(found.lines[0].net, 16_000_000);
    assert_eq!(found.lines[0].vat, 2_240_000);
    assert_eq!(found.lines[1].net, 50_000);
    assert_eq!(found.net, 16_050_000);
    assert_eq!(found.vat, 2_247_000);
    assert_eq!(found.total, 18_297_000);
    // Nothing reaches the books or the shelf.
    assert_eq!(s.business.trial_balance("2026-12-31").unwrap(), before);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 0);
}

#[test]
fn what_is_ordered_and_not_received_shows_as_incoming_per_warehouse() {
    let s = shop();
    let branch = s.business.add_warehouse("مخزن الفرع").unwrap();
    s.business
        .save_purchase_order(&order(
            &s,
            vec![line(s.router, "pack", 2_000.0, 8_000_000.0)],
        ))
        .unwrap();
    s.business
        .save_purchase_order(&PurchaseOrderInput {
            warehouse_id: branch,
            ..order(&s, vec![line(s.router, "base", 5_000.0, 800_000.0)])
        })
        .unwrap();

    let incoming = s.business.incoming_stock(s.router).unwrap();

    // Two cartons of ten, and five pieces, in base units.
    assert_eq!(incoming.total, 25_000);
    let by: Vec<(i64, i64)> = incoming
        .by_warehouse
        .iter()
        .map(|w| (w.warehouse_id, w.quantity))
        .collect();
    assert_eq!(by, vec![(s.main, 20_000), (branch, 5_000)]);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 0);
}

#[test]
fn an_open_order_can_be_changed_and_keeps_its_number() {
    let s = shop();
    s.business
        .save_purchase_order(&order(&s, vec![line(s.router, "base", 1_000.0, 800_000.0)]))
        .unwrap();

    s.business
        .update_purchase_order(
            1,
            &PurchaseOrderInput {
                reference: "طلب 8".into(),
                ..order(&s, vec![line(s.cable, "base", 3_000.0, 500.0)])
            },
        )
        .unwrap();

    let found = s.business.find_purchase_order(1).unwrap();
    assert_eq!(found.number, 1);
    assert_eq!(found.reference, "طلب 8");
    assert_eq!(found.lines.len(), 1);
    assert_eq!(found.lines[0].item_id, s.cable);
    assert_eq!(s.business.incoming_stock(s.router).unwrap().total, 0);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 3_000);
}

#[test]
fn a_cancelled_order_is_no_longer_incoming_and_cannot_be_changed() {
    let s = shop();
    s.business
        .save_purchase_order(&order(&s, vec![line(s.router, "base", 1_000.0, 800_000.0)]))
        .unwrap();

    s.business.cancel_purchase_order(1).unwrap();

    assert_eq!(
        s.business.find_purchase_order(1).unwrap().status,
        "cancelled"
    );
    assert_eq!(s.business.incoming_stock(s.router).unwrap().total, 0);
    assert_eq!(
        code(
            s.business
                .update_purchase_order(1, &order(&s, vec![line(s.cable, "base", 1_000.0, 1.0)]))
        ),
        "order_not_open"
    );
    assert_eq!(code(s.business.cancel_purchase_order(1)), "order_not_open");
    // Still listed, newest first, cancelled ones too.
    let numbers: Vec<i64> = s
        .business
        .purchase_orders()
        .unwrap()
        .iter()
        .map(|o| o.number)
        .collect();
    assert_eq!(numbers, vec![1]);
}

#[test]
fn orders_are_listed_newest_first() {
    let s = shop();
    for _ in 0..3 {
        s.business
            .save_purchase_order(&order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)]))
            .unwrap();
    }
    let numbers: Vec<i64> = s
        .business
        .purchase_orders()
        .unwrap()
        .iter()
        .map(|o| o.number)
        .collect();
    assert_eq!(numbers, vec![3, 2, 1]);
}

#[test]
fn a_bad_order_is_refused() {
    let s = shop();
    assert_eq!(
        code(s.business.save_purchase_order(&order(&s, vec![]))),
        "invoice_needs_lines"
    );
    assert_eq!(
        code(
            s.business
                .save_purchase_order(&order(&s, vec![line(s.cable, "base", 0.0, 500.0)]))
        ),
        "quantity_invalid"
    );
    assert_eq!(
        code(s.business.save_purchase_order(&PurchaseOrderInput {
            supplier_id: 999,
            ..order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)])
        })),
        "supplier_not_found"
    );
    assert_eq!(code(s.business.find_purchase_order(42)), "order_not_found");
    assert_eq!(
        code(s.business.cancel_purchase_order(42)),
        "order_not_found"
    );
    s.business.deactivate_supplier(s.supplier).unwrap();
    assert_eq!(
        code(
            s.business
                .save_purchase_order(&order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)]))
        ),
        "supplier_inactive"
    );
}

#[test]
fn an_order_to_a_foreign_supplier_is_in_their_currency_and_needs_a_rate() {
    let s = shop();
    let shenzhen = s
        .business
        .add_supplier(&SupplierInput {
            name: "Shenzhen Net".into(),
            currency: Some("USD".into()),
            ..Default::default()
        })
        .unwrap();
    let usd = PurchaseOrderInput {
        supplier_id: shenzhen,
        ..order(&s, vec![line(s.router, "base", 10_000.0, 2_000.0)])
    };
    assert_eq!(code(s.business.save_purchase_order(&usd)), "rate_invalid");

    s.business
        .save_purchase_order(&PurchaseOrderInput {
            rate: Some(48_500_000.0),
            ..usd
        })
        .unwrap();

    let found = s.business.find_purchase_order(1).unwrap();
    assert_eq!(found.currency, "USD");
    assert_eq!(found.rate, 48_500_000);
    // No Egyptian VAT from a foreign supplier: it is paid at customs.
    assert_eq!((found.net, found.vat, found.total), (20_000, 0, 20_000));
}

#[test]
fn managers_and_accountants_order_a_storekeeper_sees_orders_a_cashier_does_not() {
    let s = shop();
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    accountant
        .save_purchase_order(&order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)]))
        .unwrap();

    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    assert_eq!(
        code(
            storekeeper
                .save_purchase_order(&order(&s, vec![line(s.cable, "base", 1_000.0, 500.0)]))
        ),
        "not_allowed"
    );
    assert_eq!(code(storekeeper.cancel_purchase_order(1)), "not_allowed");
    assert_eq!(storekeeper.purchase_orders().unwrap().len(), 1);
    assert_eq!(
        storekeeper.find_purchase_order(1).unwrap().prepared_by,
        "محاسب"
    );

    let cashier = signed_in(&s.business, "كاشير", "cashier");
    assert_eq!(code(cashier.purchase_orders()), "not_allowed");
}

#[test]
fn a_low_stock_item_shows_what_is_already_on_order() {
    let s = shop();
    let branch = s.business.add_warehouse("مخزن الفرع").unwrap();
    s.business
        .set_item_minimum(s.router, Some(5_000.0))
        .unwrap();
    s.business
        .save_purchase_order(&order(&s, vec![line(s.router, "base", 2_000.0, 800_000.0)]))
        .unwrap();
    s.business
        .save_purchase_order(&PurchaseOrderInput {
            warehouse_id: branch,
            ..order(&s, vec![line(s.router, "base", 1_000.0, 800_000.0)])
        })
        .unwrap();

    assert_eq!(s.business.low_stock(None).unwrap()[0].incoming, 3_000);
    assert_eq!(
        s.business.low_stock(Some(s.main)).unwrap()[0].incoming,
        2_000
    );
}
