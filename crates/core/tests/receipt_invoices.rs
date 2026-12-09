//! A supplier's invoice for goods already received (#117): it clears Goods received not invoiced,
//! and a price that differs from the order's goes to stock cost, or to cost of sales for units gone.
mod common;

use common::*;
use manager_core::goods_receipts::{
    GoodsReceiptInput, GoodsReceiptLineInput, ReceiptInvoiceInput, ReceiptPriceInput,
};
use manager_core::inventory::WriteOffInput;
use manager_core::purchase_orders::PurchaseOrderInput;
use manager_core::purchases::{PurchaseLineInput, SupplierInput};
use manager_core::stock::UnitLine;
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
        .add_item(&piece(&business, "راوتر", 114_000))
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

fn line(item_id: i64, quantity: f64, unit_price: f64) -> PurchaseLineInput {
    PurchaseLineInput {
        item_id,
        unit: "base".into(),
        quantity,
        unit_price,
        serials: None,
    }
}

/** Orders the lines from a supplier and receives all of each in one receipt per call; the receipt's number. */
fn order_and_receive(
    s: &Shop,
    supplier_id: i64,
    rate: Option<f64>,
    lines: Vec<PurchaseLineInput>,
) -> i64 {
    let order = s
        .business
        .save_purchase_order(&PurchaseOrderInput {
            date: "2026-03-01".into(),
            supplier_id,
            warehouse_id: s.main,
            reference: String::new(),
            notes: String::new(),
            rate,
            lines,
        })
        .unwrap();
    let lines = s.business.find_purchase_order(order).unwrap().lines;
    s.business
        .save_goods_receipt(&GoodsReceiptInput {
            date: "2026-03-05".into(),
            order_number: order,
            warehouse_id: None,
            rate: None,
            reference: String::new(),
            notes: String::new(),
            lines: lines
                .iter()
                .map(|l| GoodsReceiptLineInput {
                    line_id: l.line_id,
                    quantity: l.quantity as f64,
                    serials: None,
                })
                .collect(),
        })
        .unwrap()
}

fn invoice(receipts: Vec<i64>) -> ReceiptInvoiceInput {
    ReceiptInvoiceInput {
        date: "2026-03-10".into(),
        receipt_numbers: receipts,
        reference: "ف-900".into(),
        rate: None,
        prices: vec![],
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
fn an_invoice_at_the_order_price_clears_the_clearing_account_and_owes_the_supplier() {
    let s = shop();
    let first = order_and_receive(
        &s,
        s.supplier,
        None,
        vec![line(s.router, 10_000.0, 800_000.0)],
    );
    let second = order_and_receive(&s, s.supplier, None, vec![line(s.cable, 40_000.0, 500.0)]);

    let id = s
        .business
        .invoice_goods_receipts(&invoice(vec![first, second]))
        .unwrap();

    // 8,000,000 + 20,000 net, VAT 14%.
    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    assert_eq!(balance_of(&s.business, "input_vat"), 1_122_800);
    assert_eq!(s.business.supplier_balance(s.supplier).unwrap(), 9_142_800);
    assert_eq!(balance_of(&s.business, "stock"), 8_020_000);
    assert_eq!(s.business.stock_on_hand(s.router).unwrap().total, 10_000);
    assert!(s.business.received_not_invoiced().unwrap().rows.is_empty());
    books_agree(&s);

    let posted = s.business.purchase_invoices().unwrap();
    assert_eq!(posted[0].id, id);
    assert_eq!(posted[0].reference, "ف-900");
    assert_eq!(posted[0].goods_receipts, vec![first, second]);
    assert_eq!(posted[0].lines.len(), 2);
    assert_eq!(posted[0].total, 9_142_800);
    assert_eq!(
        s.business.find_goods_receipt(first).unwrap().invoice_id,
        Some(id)
    );
}

#[test]
fn a_higher_price_raises_the_cost_of_units_held_and_charges_units_gone_to_cost_of_sales() {
    let s = shop();
    let receipt = order_and_receive(
        &s,
        s.supplier,
        None,
        vec![line(s.router, 10_000.0, 800_000.0)],
    );
    s.business
        .write_off_stock(&WriteOffInput {
            date: "2026-03-06".into(),
            warehouse_id: s.main,
            reason: "تالف".into(),
            lines: vec![UnitLine {
                item_id: s.router,
                unit: "base".into(),
                quantity: 4_000.0,
                serials: None,
            }],
        })
        .unwrap();
    let receipt_line = s.business.find_goods_receipt(receipt).unwrap().lines[0].line_id;

    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            prices: vec![ReceiptPriceInput {
                line_id: receipt_line,
                unit_price: 850_000.0,
            }],
            ..invoice(vec![receipt])
        })
        .unwrap();

    // 500,000 more for ten routers: six still held, four gone.
    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 200_000);
    assert_eq!(balance_of(&s.business, "stock"), 6 * 850_000);
    assert_eq!(s.business.average_cost(s.router).unwrap(), 850_000);
    assert_eq!(s.business.supplier_balance(s.supplier).unwrap(), 9_690_000);
    books_agree(&s);
}

#[test]
fn a_lower_price_lowers_the_cost_of_units_held() {
    let s = shop();
    let receipt = order_and_receive(
        &s,
        s.supplier,
        None,
        vec![line(s.router, 10_000.0, 800_000.0)],
    );
    let receipt_line = s.business.find_goods_receipt(receipt).unwrap().lines[0].line_id;

    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            prices: vec![ReceiptPriceInput {
                line_id: receipt_line,
                unit_price: 780_000.0,
            }],
            ..invoice(vec![receipt])
        })
        .unwrap();

    assert_eq!(balance_of(&s.business, "stock"), 7_800_000);
    assert_eq!(s.business.average_cost(s.router).unwrap(), 780_000);
    assert_eq!(balance_of(&s.business, "cost_of_goods_sold"), 0);
    books_agree(&s);
}

#[test]
fn a_foreign_invoice_at_another_rate_puts_the_difference_on_stock() {
    let s = shop();
    let shenzhen = s
        .business
        .add_supplier(&SupplierInput {
            name: "Shenzhen Net".into(),
            currency: Some("USD".into()),
            ..Default::default()
        })
        .unwrap();
    // 10 routers at $20, received at 48.5 and invoiced at 50.
    let receipt = order_and_receive(
        &s,
        shenzhen,
        Some(48_500_000.0),
        vec![line(s.router, 10_000.0, 2_000.0)],
    );
    assert_eq!(
        code(s.business.invoice_goods_receipts(&invoice(vec![receipt]))),
        "rate_invalid"
    );

    s.business
        .invoice_goods_receipts(&ReceiptInvoiceInput {
            rate: Some(50_000_000.0),
            ..invoice(vec![receipt])
        })
        .unwrap();

    assert_eq!(balance_of(&s.business, "goods_received"), 0);
    assert_eq!(balance_of(&s.business, "stock"), 1_000_000);
    assert_eq!(balance_of(&s.business, "input_vat"), 0);
    books_agree(&s);
}

#[test]
fn a_receipt_is_invoiced_once_and_only_with_others_from_the_same_supplier() {
    let s = shop();
    let other = s
        .business
        .add_supplier(&SupplierInput {
            name: "مورد آخر".into(),
            ..Default::default()
        })
        .unwrap();
    let first = order_and_receive(&s, s.supplier, None, vec![line(s.cable, 1_000.0, 500.0)]);
    let theirs = order_and_receive(&s, other, None, vec![line(s.cable, 1_000.0, 500.0)]);

    assert_eq!(
        code(s.business.invoice_goods_receipts(&invoice(vec![]))),
        "invoice_needs_receipts"
    );
    assert_eq!(
        code(s.business.invoice_goods_receipts(&invoice(vec![42]))),
        "goods_receipt_not_found"
    );
    assert_eq!(
        code(
            s.business
                .invoice_goods_receipts(&invoice(vec![first, theirs]))
        ),
        "receipt_supplier_differs"
    );
    assert_eq!(
        code(s.business.invoice_goods_receipts(&ReceiptInvoiceInput {
            prices: vec![ReceiptPriceInput {
                line_id: 9_999,
                unit_price: 1.0,
            }],
            ..invoice(vec![first])
        })),
        "line_not_found"
    );
    s.business
        .invoice_goods_receipts(&invoice(vec![first]))
        .unwrap();
    assert_eq!(
        code(s.business.invoice_goods_receipts(&invoice(vec![first]))),
        "goods_receipt_invoiced"
    );
    // Direct purchase invoices keep working beside them.
    buy(
        &s.business,
        s.supplier,
        s.main,
        "2026-03-11",
        &[(s.cable, 1_000, 500)],
    );
    assert_eq!(s.business.purchase_invoices().unwrap().len(), 2);
    books_agree(&s);
}

#[test]
fn an_accountant_invoices_receipts_a_storekeeper_may_not() {
    let s = shop();
    let receipt = order_and_receive(&s, s.supplier, None, vec![line(s.cable, 1_000.0, 500.0)]);

    let storekeeper = signed_in(&s.business, "مخزن", "storekeeper");
    assert_eq!(
        code(storekeeper.invoice_goods_receipts(&invoice(vec![receipt]))),
        "not_allowed"
    );
    let accountant = signed_in(&s.business, "محاسب", "accountant");
    accountant
        .invoice_goods_receipts(&invoice(vec![receipt]))
        .unwrap();
}
