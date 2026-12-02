//! Barcode labels: what each label shows, and an in-store barcode for items that have none.
mod common;

use common::*;
use manager_core::items::{ItemChanges, ItemInput, PackUnitInput};
use manager_core::labels::LabelUnit;

fn with_pack(
    business: &manager_core::Business,
    name: &str,
    pack_barcode: Option<&str>,
) -> ItemInput {
    ItemInput {
        pack: Some(PackUnitInput {
            name: "كرتونة".into(),
            size: 24.0,
            barcode: pack_barcode.map(Into::into),
            sale_price: 120_000.0,
            wholesale_price: None,
        }),
        ..piece(business, name, 5_700)
    }
}

/** The EAN-13 check digit of the first 12 digits. */
fn check_digit(first12: &str) -> u32 {
    let sum: u32 = first12
        .chars()
        .enumerate()
        .map(|(i, c)| c.to_digit(10).unwrap() * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    (10 - sum % 10) % 10
}

fn is_in_store_ean13(barcode: &str) -> bool {
    barcode.len() == 13
        && barcode.starts_with('2')
        && barcode.chars().all(|c| c.is_ascii_digit())
        && barcode[12..].parse::<u32>().unwrap() == check_digit(&barcode[..12])
}

#[test]
fn a_label_shows_the_name_the_vat_inclusive_price_and_the_barcode_of_each_unit() {
    let business = new_shop();
    let mut soap = with_pack(&business, "منظف أطباق", Some("16221000000032"));
    soap.name_en = Some("Dish soap".into());
    soap.barcode = Some("6221000000035".into());
    let id = business.add_item(&soap).unwrap();

    let labels = business.label_items(&[id]).unwrap();

    assert_eq!(labels.len(), 1);
    assert_eq!(labels[0].item_id, id);
    assert_eq!(labels[0].name_ar, "منظف أطباق");
    assert_eq!(labels[0].name_en, "Dish soap");
    assert_eq!(
        labels[0].units,
        vec![
            LabelUnit {
                kind: "base".into(),
                name: "قطعة".into(),
                barcode: "6221000000035".into(),
                price: 5_700,
            },
            LabelUnit {
                kind: "pack".into(),
                name: "كرتونة".into(),
                barcode: "16221000000032".into(),
                price: 120_000,
            },
        ]
    );
}

#[test]
fn an_item_without_a_barcode_gets_an_in_store_ean13_that_the_till_then_scans() {
    let business = new_shop();
    let id = business
        .add_item(&piece(&business, "جبنة بالوزن", 9_000))
        .unwrap();

    let barcode = business.label_items(&[id]).unwrap()[0].units[0]
        .barcode
        .clone();

    assert!(is_in_store_ean13(&barcode), "{barcode}");
    let scanned = business.find_by_barcode(&barcode).unwrap().unwrap();
    assert_eq!(scanned.item_id, id);
    // Asking again keeps the same barcode.
    assert_eq!(
        business.label_items(&[id]).unwrap()[0].units[0].barcode,
        barcode
    );
}

#[test]
fn each_unit_without_a_barcode_gets_its_own_and_none_repeats_one_in_use() {
    let business = new_shop();
    // A barcode typed by hand that looks like the first in-store one.
    let mut typed = piece(&business, "صنف قديم", 1_000);
    typed.barcode = Some("2000000000015".into());
    business.add_item(&typed).unwrap();
    let a = business
        .add_item(&with_pack(&business, "أرز", None))
        .unwrap();
    let b = business.add_item(&piece(&business, "سكر", 2_000)).unwrap();

    let labels = business.label_items(&[a, b]).unwrap();

    let codes: Vec<String> = labels
        .iter()
        .flat_map(|l| l.units.iter().map(|u| u.barcode.clone()))
        .collect();
    assert_eq!(codes.len(), 3);
    for c in &codes {
        assert!(is_in_store_ean13(c), "{c}");
        assert_ne!(c, "2000000000015");
    }
    let mut unique = codes.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 3);
}

#[test]
fn an_item_given_a_barcode_by_hand_later_keeps_it() {
    let business = new_shop();
    let id = business.add_item(&piece(&business, "شاي", 3_000)).unwrap();
    business
        .update_item(
            id,
            &ItemChanges {
                barcode: Some("6220000000017".into()),
                ..Default::default()
            },
        )
        .unwrap();

    assert_eq!(
        business.label_items(&[id]).unwrap()[0].units[0].barcode,
        "6220000000017"
    );
}

#[test]
fn labels_come_back_in_the_order_asked_and_an_unknown_item_is_refused() {
    let business = new_shop();
    let a = business.add_item(&piece(&business, "أ", 100)).unwrap();
    let b = business.add_item(&piece(&business, "ب", 200)).unwrap();

    let ids: Vec<i64> = business
        .label_items(&[b, a])
        .unwrap()
        .iter()
        .map(|l| l.item_id)
        .collect();
    assert_eq!(ids, vec![b, a]);
    assert_eq!(code(business.label_items(&[a, 9_999])), "item_not_found");
}

#[test]
fn a_storekeeper_prints_labels_a_cashier_may_not() {
    let business = new_shop();
    let id = business.add_item(&piece(&business, "شاي", 3_000)).unwrap();

    let storekeeper = signed_in(&business, "مخزن", "storekeeper");
    assert!(storekeeper.label_items(&[id]).is_ok());
    let cashier = signed_in(&business, "كاشير", "cashier");
    assert_eq!(code(cashier.label_items(&[id])), "not_allowed");
}
