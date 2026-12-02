//! Barcode labels: what each label shows, and an in-store barcode for a unit that has none.

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::error::Result;
use crate::items::find_item;
use crate::ledger::Piastres;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelUnit {
    /** "base" or "pack". */
    pub kind: String,
    pub name: String,
    pub barcode: String,
    /** VAT-inclusive price of one of this unit. */
    pub price: Piastres,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelItem {
    pub item_id: i64,
    pub name_ar: String,
    pub name_en: String,
    /** The base unit first, then the pack unit if the item has one. */
    pub units: Vec<LabelUnit>,
}

/** The EAN-13 check digit of 12 digits. */
fn check_digit(first12: &str) -> u32 {
    let sum: u32 = first12
        .chars()
        .enumerate()
        .map(|(i, c)| c.to_digit(10).unwrap_or(0) * if i % 2 == 0 { 1 } else { 3 })
        .sum();
    (10 - sum % 10) % 10
}

fn taken(conn: &Connection, barcode: &str) -> Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM item_units WHERE barcode = ?",
            [barcode],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/**
 * The next free in-store EAN-13: "2", eleven digits counting up past the highest
 * in-store barcode already used, and the check digit.
 */
fn next_in_store_barcode(conn: &Connection) -> Result<String> {
    let highest: Option<String> = conn.query_row(
        "SELECT MAX(substr(barcode, 2, 11)) FROM item_units
          WHERE length(barcode) = 13 AND barcode GLOB '2[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'",
        [],
        |r| r.get(0),
    )?;
    let mut n: u64 = highest.and_then(|h| h.parse().ok()).unwrap_or(0) + 1;
    loop {
        let first12 = format!("2{n:011}");
        let barcode = format!("{first12}{}", check_digit(&first12));
        if !taken(conn, &barcode)? {
            return Ok(barcode);
        }
        n += 1;
    }
}

/** Each item's labels, in the order asked, giving an in-store barcode to any unit without one. */
pub fn label_items(conn: &Connection, item_ids: &[i64]) -> Result<Vec<LabelItem>> {
    let mut labels = Vec::with_capacity(item_ids.len());
    for &id in item_ids {
        let item = find_item(conn, id)?;
        let mut units = vec![("base", item.base_unit, item.barcode, item.sale_price)];
        if let Some(p) = item.pack {
            units.push(("pack", p.name, p.barcode, p.sale_price));
        }
        let mut out = Vec::with_capacity(units.len());
        for (kind, name, barcode, price) in units {
            let barcode = match barcode.filter(|b| !b.trim().is_empty()) {
                Some(b) => b,
                None => {
                    let b = next_in_store_barcode(conn)?;
                    conn.execute(
                        "UPDATE item_units SET barcode = ? WHERE item_id = ? AND kind = ?",
                        params![b, id, kind],
                    )?;
                    b
                }
            };
            out.push(LabelUnit {
                kind: kind.into(),
                name,
                barcode,
                price,
            });
        }
        labels.push(LabelItem {
            item_id: id,
            name_ar: item.name_ar,
            name_en: item.name_en,
            units: out,
        });
    }
    Ok(labels)
}
