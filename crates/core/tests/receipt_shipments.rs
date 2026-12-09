//! Foreign-currency goods receipts at their own rate, and import shipments on receipts (#118).
mod common;

use common::*;
use manager_core::goods_receipts::{
    GoodsReceiptInput, GoodsReceiptLineInput, GoodsReceiptReturnInput, ReceiptInvoiceInput,
    ReturnLineInput,
};
use manager_core::purchase_orders::PurchaseOrderInput;
use manager_core::purchases::{PurchaseInvoiceInput, PurchaseLineInput, SupplierInput};
use manager_core::shipments::{ImportShipmentInput, ShipmentCostInput};
use manager_core::Business;

struct Shop {
    business: Business,
    main: i64,
    router: i64,
    sw: i64,
    shenzhen: i64,
    customs: i64,
    lines: Vec<i64>,
}

fn line(item_id: i64, quantity: f64, unit_price: f64) -> PurchaseLineInput {
    PurchaseLineInput {
        item_id,
        unit: "base".into(),
        quantity,
        unit_price,
        serials: None,
    }
}

/** Order 1 to a dollar supplier at 48.50: 20 routers at USD 100 and 20 switches at USD 25. */
fn shop() -> Shop {
    let business = new_shop();
    let main = main_warehouse(&business);
    let router = business
        .add_item(&piece(&business, "راوتر", 900_000))
        .unwrap();
    let sw = business
        .add_item(&piece(&business, "سويتش", 200_000))
        .unwrap();
    let supplier = |name: &str, currency: Option<&str>| {
        business
            .add_supplier(&SupplierInput {
                name: name.into(),
                currency: currency.map(String::from),
                ..Default::default()
            })
            .unwrap()
    };
    let shenzhen = supplier("Shenzhen Networks", Some("USD"));
    let customs = supplier("مصلحة الجمارك", None);
    business
        .save_purchase_order(&PurchaseOrderInput {
            date: "2026-03-01".into(),
            supplier_id: shenzhen,
            warehouse_id: main,
            reference: String::new(),
            notes: String::new(),
            rate: Some(48_500_000.0),
            lines: vec![
                line(router, 20_000.0, 10_000.0),
                line(sw, 20_000.0, 2_500.0),
            ],
        })
        .unwrap();
    let lines = business
        .find_purchase_order(1)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect();
    Shop {
        business,
        main,
        router,
        sw,
        shenzhen,
        customs,
        lines,
    }
}

fn take(line_id: i64, quantity: f64) -> GoodsReceiptLineInput {
    GoodsReceiptLineInput {
        line_id,
        quantity,
        serials: None,
    }
}

fn receive(
    s: &Shop,
    rate: Option<f64>,
    lines: Vec<GoodsReceiptLineInput>,
) -> manager_core::Result<i64> {
    s.business.save_goods_receipt(&GoodsReceiptInput {
        date: "2026-03-05".into(),
        order_number: 1,
        warehouse_id: None,
        reference: String::new(),
        notes: String::new(),
        rate,
        lines,
    })
}

fn shipment(receipts: Vec<i64>, invoices: Vec<i64>, s: &Shop, amount: i64) -> ImportShipmentInput {
    ImportShipmentInput {
        date: "2026-03-10".into(),
        reference: "BL-9".into(),
        purchase_invoice_ids: invoices,
        goods_receipt_numbers: receipts,
        spread_by: "value".into(),
        costs: vec![ShipmentCostInput {
            kind: "customs_duty".into(),
            payee_id: s.customs,
            amount: amount as f64,
            vat: 0.0,
        }],
    }
}

fn books_agree(s: &Shop) {
    let value: i64 = [s.router, s.sw]
        .iter()
        .map(|&i| s.business.stock_value(i).unwrap())
        .sum();
    assert_eq!(balance_of(&s.business, "stock"), value);
    let tb = s.business.trial_balance("2026-12-31").unwrap();
    assert_eq!(tb.total_debit, tb.total_credit);
}

#[test]
fn a_foreign_receipt_is_valued_at_the_order_price_times_its_own_rate() {
    let s = shop();

    receive(&s, Some(50_000_000.0), vec![take(s.lines[0], 10_000.0)]).unwrap();
    receive(&s, None, vec![take(s.lines[0], 10_000.0)]).unwrap();

    // Ten routers at USD 100: at 50.00 on the first receipt, at the order's 48.50 on the second.
    let first = s.business.find_goods_receipt(1).unwrap();
    assert_eq!(first.rate, 50_000_000);
    assert_eq!(first.value, 5_000_000);
    let second = s.business.find_goods_receipt(2).unwrap();
    assert_eq!(second.rate, 48_500_000);
    assert_eq!(second.value, 4_850_000);
    assert_eq!(balance_of(&s.business, "goods_received"), -9_850_000);
    assert_eq!(s.business.supplier_balance(s.shenzhen).unwrap(), 0);
    books_agree(&s);
}

#[test]
fn the_supplier_invoice_clears_receipts_at_different_rates_and_the_difference_goes_to_stock() {
    let s = shop();
    receive(&s, Some(50_000_000.0), vec![take(s.lines[0], 10_000.0)]).unwrap();
    receive(&s, Some(48_000_000.0), vec![take(s.lines[0], 10_000.0)]).unwrap();

    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            date: "2026-03-12".into(),
            receipt_numbers: vec![1, 2],
            reference: String::new(),
            rate: Some(49_000_000.0),
            prices: vec![],
        })
        .unwrap();

    // USD 2,000 at 49.00 is EGP 98,000, as the receipts had it (50,000 + 48,000): no difference.
    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    assert_eq!(balance_of(&s.business, "stock"), 9_800_000);
    books_agree(&s);
}

#[test]
fn a_receipt_rate_is_only_for_a_foreign_order() {
    let s = shop();
    assert_eq!(
        code(receive(&s, Some(0.0), vec![take(s.lines[0], 1_000.0)])),
        "rate_invalid"
    );
    let local = s
        .business
        .add_supplier(&SupplierInput {
            name: "المورد المحلي".into(),
            ..Default::default()
        })
        .unwrap();
    s.business
        .save_purchase_order(&PurchaseOrderInput {
            date: "2026-03-01".into(),
            supplier_id: local,
            warehouse_id: s.main,
            reference: String::new(),
            notes: String::new(),
            rate: None,
            lines: vec![line(s.router, 1_000.0, 500_000.0)],
        })
        .unwrap();
    let local_line = s.business.find_purchase_order(2).unwrap().lines[0].line_id;
    assert_eq!(
        code(s.business.save_goods_receipt(&GoodsReceiptInput {
            date: "2026-03-05".into(),
            order_number: 2,
            warehouse_id: None,
            reference: String::new(),
            notes: String::new(),
            rate: Some(2_000_000.0),
            lines: vec![take(local_line, 1_000.0)],
        })),
        "rate_invalid"
    );
}

#[test]
fn a_shipment_spreads_its_costs_over_goods_receipts_into_stock() {
    let s = shop();
    receive(
        &s,
        Some(50_000_000.0),
        vec![take(s.lines[0], 10_000.0), take(s.lines[1], 20_000.0)],
    )
    .unwrap();

    let id = s
        .business
        .post_import_shipment(&shipment(vec![1], vec![], &s, 300_000))
        .unwrap();

    // Routers EGP 50,000 and switches EGP 25,000: customs of 3,000 split 2,000 / 1,000.
    assert_eq!(s.business.stock_value(s.router).unwrap(), 5_200_000);
    assert_eq!(s.business.stock_value(s.sw).unwrap(), 2_600_000);
    assert_eq!(s.business.average_cost(s.router).unwrap(), 520_000);
    books_agree(&s);
    let listed = s.business.import_shipments().unwrap();
    let found = listed.iter().find(|x| x.id == id).unwrap();
    assert_eq!(found.goods_receipt_numbers, vec![1]);
    assert!(found.purchase_invoice_ids.is_empty());
    assert_eq!(found.goods, 7_500_000);
    let allocated: Vec<(i64, i64)> = found
        .lines
        .iter()
        .map(|l| (l.item_id, l.allocated))
        .collect();
    assert_eq!(allocated, vec![(s.router, 200_000), (s.sw, 100_000)]);
    assert_eq!(found.lines[0].landed_unit_cost, 520_000);
}

#[test]
fn a_shipment_can_bring_receipts_and_direct_invoices_together() {
    let s = shop();
    receive(&s, Some(50_000_000.0), vec![take(s.lines[0], 10_000.0)]).unwrap();
    let direct = s
        .business
        .post_purchase_invoice(&PurchaseInvoiceInput {
            date: "2026-03-02".into(),
            supplier_id: s.shenzhen,
            warehouse_id: s.main,
            reference: "SZ-8".into(),
            rate: Some(50_000_000.0),
            lines: vec![line(s.sw, 20_000.0, 2_500.0)],
        })
        .unwrap();

    s.business
        .post_import_shipment(&shipment(vec![1], vec![direct], &s, 300_000))
        .unwrap();

    assert_eq!(s.business.stock_value(s.router).unwrap(), 5_200_000);
    assert_eq!(s.business.stock_value(s.sw).unwrap(), 2_600_000);
    books_agree(&s);
}

#[test]
fn a_shipment_takes_what_a_receipt_kept_after_returns() {
    let s = shop();
    receive(
        &s,
        Some(50_000_000.0),
        vec![take(s.lines[0], 10_000.0), take(s.lines[1], 20_000.0)],
    )
    .unwrap();
    let receipt = s.business.find_goods_receipt(1).unwrap();
    s.business
        .return_goods_receipt(&GoodsReceiptReturnInput {
            date: "2026-03-06".into(),
            receipt_number: 1,
            reason: String::new(),
            lines: vec![ReturnLineInput {
                line_id: receipt.lines[1].line_id,
                quantity: 20_000.0,
                serials: None,
            }],
        })
        .unwrap();

    s.business
        .post_import_shipment(&shipment(vec![1], vec![], &s, 300_000))
        .unwrap();

    assert_eq!(s.business.stock_value(s.router).unwrap(), 5_300_000);
    assert_eq!(s.business.stock_value(s.sw).unwrap(), 0);
    books_agree(&s);
}

#[test]
fn goods_are_costed_by_one_shipment_only() {
    let s = shop();
    receive(&s, None, vec![take(s.lines[0], 10_000.0)]).unwrap();
    receive(&s, None, vec![take(s.lines[1], 10_000.0)]).unwrap();
    receive(&s, None, vec![take(s.lines[1], 1_000.0)]).unwrap();
    s.business
        .post_import_shipment(&shipment(vec![1], vec![], &s, 300_000))
        .unwrap();
    let post = |input: ImportShipmentInput| code(s.business.post_import_shipment(&input));

    assert_eq!(
        post(shipment(vec![1], vec![], &s, 100)),
        "receipt_in_shipment"
    );
    assert_eq!(
        post(shipment(vec![9], vec![], &s, 100)),
        "goods_receipt_not_found"
    );
    assert_eq!(
        post(shipment(vec![], vec![], &s, 100)),
        "shipment_needs_invoices"
    );

    // The invoice for a receipt in a shipment is not costed again, nor the receipt once invoiced.
    let bill = |n: i64| {
        s.business
            .invoice_goods_receipts(&ReceiptInvoiceInput {
                date: "2026-03-12".into(),
                receipt_numbers: vec![n],
                reference: String::new(),
                rate: Some(48_500_000.0),
                prices: vec![],
            })
            .unwrap()
    };
    let invoice = bill(1);
    assert_eq!(
        post(shipment(vec![], vec![invoice], &s, 100)),
        "invoice_in_shipment"
    );
    let other = bill(2);
    s.business
        .post_import_shipment(&shipment(vec![], vec![other], &s, 100))
        .unwrap();
    assert_eq!(
        post(shipment(vec![2], vec![], &s, 100)),
        "receipt_in_shipment"
    );

    // A receipt in a shipment can't be voided; a voided one can't be shipped.
    s.business
        .post_import_shipment(&shipment(vec![3], vec![], &s, 100))
        .unwrap();
    assert_eq!(
        code(s.business.void_goods_receipt(3, "2026-03-20")),
        "goods_receipt_in_shipment"
    );
    receive(&s, None, vec![take(s.lines[1], 1_000.0)]).unwrap();
    s.business.void_goods_receipt(4, "2026-03-20").unwrap();
    assert_eq!(
        post(shipment(vec![4], vec![], &s, 100)),
        "goods_receipt_voided"
    );
    books_agree(&s);
}
