//! Returns to the supplier before invoicing, and voiding a goods receipt (#119).
mod common;

use common::*;
use manager_core::goods_receipts::{
    GoodsReceiptInput, GoodsReceiptLineInput, GoodsReceiptReturnInput, ReceiptInvoiceInput,
    ReturnLineInput,
};
use manager_core::items::{ItemInput, PackUnitInput};
use manager_core::purchase_orders::PurchaseOrderInput;
use manager_core::purchases::PurchaseLineInput;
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
            reference: String::new(),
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

/** Receives the lines on order 1; the receipt's line ids. */
fn received(s: &Shop, lines: Vec<GoodsReceiptLineInput>) -> Vec<i64> {
    let number = s
        .business
        .save_goods_receipt(&GoodsReceiptInput {
            date: "2026-03-05".into(),
            order_number: 1,
            warehouse_id: None,
            rate: None,
            reference: String::new(),
            notes: String::new(),
            lines,
        })
        .unwrap();
    s.business
        .find_goods_receipt(number)
        .unwrap()
        .lines
        .iter()
        .map(|l| l.line_id)
        .collect()
}

fn back(line_id: i64, quantity: f64) -> ReturnLineInput {
    ReturnLineInput {
        line_id,
        quantity,
        serials: None,
    }
}

fn returning(receipt_number: i64, lines: Vec<ReturnLineInput>) -> GoodsReceiptReturnInput {
    GoodsReceiptReturnInput {
        date: "2026-03-07".into(),
        receipt_number,
        reason: "تالف".into(),
        lines,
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
fn a_return_takes_goods_out_at_the_receipt_cost_and_puts_them_back_on_the_order() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[0], 1_000.0), take(lines[1], 40_000.0)]);

    let number = s
        .business
        .return_goods_receipt(&returning(1, vec![back(got[1], 4_000.0)]))
        .unwrap();

    assert_eq!(number, 1);
    assert_eq!(s.business.stock_on_hand(s.cable).unwrap().total, 36_000);
    // Four cables at 5 leave stock and the clearing account: Dr Goods received, Cr Stock.
    assert_eq!(balance_of(&s.business, "stock"), 8_018_000);
    assert_eq!(balance_of(&s.business, "goods_received"), -8_018_000);
    assert_eq!(s.business.received_not_invoiced().unwrap().total, 8_018_000);
    books_agree(&s);

    let order = s.business.find_purchase_order(1).unwrap();
    assert_eq!(order.lines[1].received, 36_000);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 64_000);

    let receipt = s.business.find_goods_receipt(1).unwrap();
    assert_eq!(receipt.lines[1].returned, 4_000);
    assert_eq!(receipt.value, 8_018_000);

    let notes = s.business.goods_receipt_returns().unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].receipt_number, 1);
    assert_eq!(notes[0].supplier_name, "المورد");
    assert_eq!(notes[0].reason, "تالف");
    assert_eq!(notes[0].value, 2_000);
    assert_eq!(notes[0].lines[0].quantity, 4_000);
}

#[test]
fn returning_everything_on_a_fully_received_order_opens_it_again() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[0], 2_000.0), take(lines[1], 100_000.0)]);
    assert_eq!(
        s.business.find_purchase_order(1).unwrap().status,
        "received"
    );

    s.business
        .return_goods_receipt(&returning(1, vec![back(got[0], 1_000.0)]))
        .unwrap();
    s.business
        .return_goods_receipt(&returning(1, vec![back(got[0], 1_000.0)]))
        .unwrap();

    let order = s.business.find_purchase_order(1).unwrap();
    assert_eq!(order.status, "partly_received");
    assert_eq!(order.lines[0].received, 0);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 0);
    assert_eq!(s.business.stock_value(s.router).unwrap(), 0);
    received(&s, vec![take(lines[0], 2_000.0)]);
    assert_eq!(
        s.business.find_purchase_order(1).unwrap().status,
        "received"
    );
    books_agree(&s);
}

#[test]
fn on_a_closed_order_the_returned_quantity_stays_cancelled() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[1], 40_000.0)]);
    s.business.cancel_purchase_order(1).unwrap();

    s.business
        .return_goods_receipt(&returning(1, vec![back(got[0], 10_000.0)]))
        .unwrap();

    let order = s.business.find_purchase_order(1).unwrap();
    assert_eq!(order.status, "closed");
    assert_eq!(order.lines[1].received, 30_000);
    assert_eq!(s.business.incoming_stock(s.cable).unwrap().total, 0);
}

#[test]
fn an_invoice_after_a_return_bills_only_what_was_kept() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[0], 1_000.0), take(lines[1], 40_000.0)]);
    s.business
        .return_goods_receipt(&returning(
            1,
            vec![back(got[0], 1_000.0), back(got[1], 10_000.0)],
        ))
        .unwrap();

    let id = s
        .business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            date: "2026-03-10".into(),
            receipt_numbers: vec![1],
            reference: String::new(),
            rate: None,
            prices: vec![],
        })
        .unwrap();

    // Thirty cables at 5 plus 14% VAT; the returned carton is not billed.
    assert_eq!(s.business.supplier_balance(s.supplier).unwrap(), 17_100);
    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    let invoice = s
        .business
        .purchase_invoices()
        .unwrap()
        .into_iter()
        .find(|i| i.id == id)
        .unwrap();
    assert_eq!(invoice.lines.len(), 1);
    assert_eq!(invoice.lines[0].quantity, 30_000);
    books_agree(&s);
}

#[test]
fn a_bad_return_is_refused_and_nothing_is_written() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[1], 40_000.0)]);
    s.business
        .return_goods_receipt(&returning(1, vec![back(got[0], 30_000.0)]))
        .unwrap();

    let refused = |input: GoodsReceiptReturnInput| code(s.business.return_goods_receipt(&input));
    assert_eq!(
        refused(returning(1, vec![back(got[0], 10_001.0)])),
        "return_exceeds_receipt"
    );
    assert_eq!(
        refused(returning(9, vec![back(got[0], 1.0)])),
        "goods_receipt_not_found"
    );
    assert_eq!(refused(returning(1, vec![])), "return_needs_lines");
    assert_eq!(
        refused(returning(1, vec![back(999, 1.0)])),
        "line_not_found"
    );
    assert_eq!(
        refused(returning(1, vec![back(got[0], 0.0)])),
        "quantity_invalid"
    );

    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            date: "2026-03-10".into(),
            receipt_numbers: vec![1],
            reference: String::new(),
            rate: None,
            prices: vec![],
        })
        .unwrap();
    assert_eq!(
        refused(returning(1, vec![back(got[0], 1_000.0)])),
        "goods_receipt_invoiced"
    );
    assert_eq!(s.business.goods_receipt_returns().unwrap().len(), 1);
    assert_eq!(s.business.stock_on_hand(s.cable).unwrap().total, 10_000);
}

#[test]
fn goods_no_longer_in_the_warehouse_cannot_go_back() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[1], 10_000.0)]);
    s.business
        .transfer_stock(&manager_core::stock::TransferInput {
            date: "2026-03-06".into(),
            from: s.main,
            to: s.business.add_warehouse("مخزن 2").unwrap(),
            memo: String::new(),
            lines: vec![manager_core::stock::UnitLine {
                item_id: s.cable,
                unit: "base".into(),
                quantity: 8_000.0,
                serials: None,
            }],
        })
        .unwrap();

    assert_eq!(
        code(
            s.business
                .return_goods_receipt(&returning(1, vec![back(got[0], 3_000.0)]))
        ),
        "stock_insufficient"
    );
}

#[test]
fn returned_serials_must_be_ones_this_receipt_brought_in() {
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
    let serials: Vec<String> = (1..=10).map(|n| format!("RT-{n:03}")).collect();
    let got = received(
        &s,
        vec![GoodsReceiptLineInput {
            serials: Some(serials),
            ..take(lines[0], 1_000.0)
        }],
    );
    let piece_line = |serials: Vec<&str>| ReturnLineInput {
        line_id: got[0],
        quantity: 100.0,
        serials: Some(serials.into_iter().map(String::from).collect()),
    };

    assert_eq!(
        code(
            s.business
                .return_goods_receipt(&returning(1, vec![back(got[0], 100.0)]))
        ),
        "serials_required"
    );
    assert_eq!(
        code(
            s.business
                .return_goods_receipt(&returning(1, vec![piece_line(vec!["XX-1"])]))
        ),
        "serial_not_on_receipt"
    );
    s.business
        .return_goods_receipt(&returning(1, vec![piece_line(vec!["RT-004"])]))
        .unwrap();

    let held = s.business.item_serials(s.router).unwrap();
    assert_eq!(held.len(), 9);
    assert!(held.iter().all(|u| u.serial != "RT-004"));
    assert_eq!(
        s.business.goods_receipt_returns().unwrap()[0].lines[0].serials,
        vec!["RT-004".to_string()]
    );
    assert_eq!(
        code(
            s.business
                .return_goods_receipt(&returning(1, vec![piece_line(vec!["RT-004"])]))
        ),
        "serial_not_in_stock"
    );
}

#[test]
fn a_receipt_with_nothing_invoiced_is_voided_by_a_reversal() {
    let s = shop();
    let lines = ordered(&s);
    received(&s, vec![take(lines[0], 1_000.0), take(lines[1], 40_000.0)]);

    s.business.void_goods_receipt(1, "2026-03-08").unwrap();

    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 0);
    assert_eq!(s.business.stock_on_hand(s.cable).unwrap().total, 0);
    assert_eq!(balance_of(&s.business, "stock"), 0);
    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    assert_eq!(s.business.received_not_invoiced().unwrap().rows.len(), 0);
    books_agree(&s);

    let order = s.business.find_purchase_order(1).unwrap();
    assert_eq!(order.status, "open");
    assert_eq!(order.lines[0].received, 0);
    assert_eq!(
        s.business
            .find_goods_receipt(1)
            .unwrap()
            .voided_on
            .as_deref(),
        Some("2026-03-08")
    );
    // The order can be edited again, and the next receipt takes the next number.
    received(&s, vec![take(lines[0], 2_000.0)]);
    assert_eq!(s.business.goods_receipts().unwrap()[0].number, 2);

    assert_eq!(
        code(s.business.void_goods_receipt(1, "2026-03-08")),
        "goods_receipt_voided"
    );
    assert_eq!(
        code(
            s.business
                .return_goods_receipt(&returning(1, vec![back(1, 1.0)]))
        ),
        "goods_receipt_voided"
    );
}

#[test]
fn an_invoiced_or_returned_receipt_cannot_be_voided() {
    let s = shop();
    let lines = ordered(&s);
    received(&s, vec![take(lines[0], 1_000.0)]);
    let got = received(&s, vec![take(lines[1], 40_000.0)]);
    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            date: "2026-03-10".into(),
            receipt_numbers: vec![1],
            reference: String::new(),
            rate: None,
            prices: vec![],
        })
        .unwrap();
    s.business
        .return_goods_receipt(&returning(2, vec![back(got[0], 1_000.0)]))
        .unwrap();

    assert_eq!(
        code(s.business.void_goods_receipt(1, "2026-03-11")),
        "goods_receipt_invoiced"
    );
    assert_eq!(
        code(s.business.void_goods_receipt(2, "2026-03-11")),
        "goods_receipt_has_returns"
    );
    assert_eq!(
        code(s.business.void_goods_receipt(2, "2026-03-01")),
        "date_range_invalid"
    );
}

#[test]
fn a_storekeeper_returns_and_voids_an_accountant_cannot() {
    let s = shop();
    let lines = ordered(&s);
    let got = received(&s, vec![take(lines[1], 40_000.0)]);
    received(&s, vec![take(lines[0], 1_000.0)]);

    let accountant = signed_in(&s.business, "محاسب", "accountant");
    assert_eq!(
        code(accountant.return_goods_receipt(&returning(1, vec![back(got[0], 1_000.0)]))),
        "not_allowed"
    );
    assert_eq!(
        code(accountant.void_goods_receipt(2, "2026-03-08")),
        "not_allowed"
    );
    assert_eq!(accountant.goods_receipt_returns().unwrap().len(), 0);

    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    storekeeper
        .return_goods_receipt(&returning(1, vec![back(got[0], 1_000.0)]))
        .unwrap();
    storekeeper.void_goods_receipt(2, "2026-03-08").unwrap();
    assert_eq!(
        storekeeper.goods_receipt_returns().unwrap()[0].returned_by,
        "مخزن"
    );
}
