//! The Manager+ books in Rust: every business rule behind one `Business` facade, on the same
//! SQLite file format as the TypeScript core it replaces (#72). Money is whole piastres, and
//! every command writes all its rows and its audit entry in one transaction, or nothing.

pub mod backup;
pub mod business;
pub mod chart;
pub mod currency;
pub mod customers;
pub mod dates;
pub mod deliveries;
mod dispatch;
pub mod error;
pub mod eta;
pub mod file_lock;
pub mod goods_receipts;
pub mod import;
pub mod inventory;
pub mod invoices;
pub mod items;
pub mod labels;
pub mod ledger;
pub mod licence;
pub mod methods;
pub mod migrations;
pub mod money;
pub mod num;
pub mod purchase_orders;
pub mod purchases;
pub mod quotations;
pub mod reports;
pub mod returns;
pub mod sales;
pub mod sales_orders;
pub mod serials;
pub mod settlements;
pub mod setup;
pub mod shares;
pub mod shifts;
pub mod shipments;
pub mod stock;
pub mod updates;
pub mod users;
pub mod vat_return;
pub mod withholding;

pub use business::{Business, BusinessSettings, LicenceLimits, LicenceMode};
pub use error::{BusinessError, Result};
