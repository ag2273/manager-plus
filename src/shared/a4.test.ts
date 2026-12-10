import { describe, expect, test } from "vitest";
import books from "./__fixtures__/books/a4.json";
import { a4Html, creditNoteA4, deliveryA4, deliveryNoteA4, goodsReceiptA4, invoiceA4, purchaseOrderA4, quotationA4, salesOrderA4, statementA4 } from "./a4";
import type { CreditNote, SalesInvoice } from "./books/invoices";
import type { Customer } from "./books/customers";
import type { BusinessSettings } from "./books/business";
import type { Quotation } from "./books/quotations";
import type { PurchaseOrder } from "./books/purchase-orders";
import type { SalesOrder } from "./books/sales-orders";
import type { GoodsReceipt } from "./books/goods-receipts";
import type { Delivery } from "./books/deliveries";
import type { Supplier } from "./books/purchases";
import type { Statement } from "./books/settlements";

/** What the Rust core answers for a company invoice, its credit note and a quotation (crates/core/tests/screen_fixtures.rs). */
const settings = books.settings as BusinessSettings;
const customer = books.customer as Customer;
const invoice = books.invoice as SalesInvoice;

describe("A4 documents", () => {
  test("a tax invoice matches the golden file, with the buyer's tax number and the total in words", async () => {
    const doc = invoiceA4(invoice, settings, customer);

    expect(doc.title).toBe("فاتورة ضريبية");
    expect(doc.words).toBe("فقط ألفان وستمائة واثنان وعشرون جنيه مصري لا غير");
    expect(doc.rows[0]).toEqual(["1", "راوتر واي فاي 6", "قطعة", "2", "1,200.00", "100.00", "2,300.00", "322.00 (14%)", "2,622.00"]);
    await expect(a4Html(doc)).toMatchFileSnapshot("__golden__/sales-invoice.html");
  });

  test("the same invoice in English reads left to right, with English labels, names and words", async () => {
    const doc = invoiceA4(invoice, settings, customer, "en");

    expect(doc.title).toBe("Tax invoice");
    expect(doc.words).toBe("Only two thousand six hundred twenty-two Egyptian pounds");
    expect(doc.rows[0]).toEqual(["1", "Wi-Fi 6 router", "قطعة", "2", "1,200.00", "100.00", "2,300.00", "322.00 (14%)", "2,622.00"]);
    const html = a4Html(doc);
    expect(html).toContain('<html lang="en" dir="ltr">');
    await expect(html).toMatchFileSnapshot("__golden__/sales-invoice-en.html");
  });

  test("a credit note points to its invoice", () => {
    const doc = creditNoteA4(books.creditNote as CreditNote, settings, customer);

    expect(doc.meta).toContainEqual({ label: "على فاتورة رقم", value: "1" });
    expect(doc.totals.at(-1)).toEqual({ label: "إجمالي الإشعار", value: "1,311.00", strong: true });
  });

  test("a statement starts from the balance brought forward", () => {
    const st = books.statement as Statement;

    const doc = statementA4(st, settings, { kind: "customer", address: customer.address, taxRegistrationNumber: customer.taxRegistrationNumber });

    expect(doc.rows).toEqual([
      ["2026-11-01", "رصيد أول المدة", "", "", "0.00"],
      ["2026-11-20", "فاتورة مبيعات رقم 1 - شركة الأمل للتجارة", "2,622.00", "", "2,622.00"],
    ]);
    expect(doc.totals[0]!.value).toBe("2,622.00");
  });

  test("text from the business is escaped", () => {
    const html = a4Html(invoiceA4(invoice, settings, { ...customer, name: "<b>x</b>" }));
    expect(html).toContain("&lt;b&gt;x&lt;/b&gt;");
  });
});

describe("quotations and delivery notes", () => {
  test("a quotation shows its validity, and a delivery note shows quantities without prices", () => {
    const quote = quotationA4(books.quotation as Quotation, settings, customer);
    expect(quote.title).toBe("عرض سعر");
    expect(quote.meta).toContainEqual({ label: "ساري حتى", value: "2026-11-30" });
    expect(quote.totals.at(-1)).toEqual({ label: "الإجمالي", value: "4,104.00", strong: true });

    const note = deliveryNoteA4(invoice, settings, customer);
    expect(note.title).toBe("إذن تسليم");
    expect(note.columns.map((c) => c.label)).toEqual(["م", "الصنف", "الوحدة", "الكمية"]);
    expect(note.rows).toEqual([["1", "راوتر واي فاي 6", "قطعة", "2"]]);
    expect(note.totals).toEqual([]);
    expect(a4Html(note)).not.toContain("1,200.00");
  });
});

describe("purchase orders", () => {
  test("an order to a supplier shows their name, our reference and the priced lines", () => {
    const doc = purchaseOrderA4(books.purchaseOrder as PurchaseOrder, settings, books.supplier as Supplier);
    expect(doc.title).toBe("أمر شراء");
    expect(doc.party?.name).toBe("شركة المورد للشبكات");
    expect(doc.meta).toContainEqual({ label: "رقم الأمر", value: "1" });
    expect(doc.meta).toContainEqual({ label: "المرجع", value: "Q-88" });
    expect(doc.rows[0]).toEqual(["1", "راوتر واي فاي 6", "قطعة", "5", "900.00", "4,500.00", "630.00 (14%)", "5,130.00"]);
    expect(doc.totals.at(-1)).toEqual({ label: "الإجمالي", value: "5,130.00", strong: true });
    expect(doc.notes).toBe("التسليم خلال أسبوع");

    const en = purchaseOrderA4(books.purchaseOrder as PurchaseOrder, settings, books.supplier as Supplier, "en");
    expect(en.title).toBe("Purchase order");
  });
});

describe("sales orders", () => {
  test("a sales order names the customer and their reference, with the fixed prices and VAT", () => {
    const doc = salesOrderA4(books.salesOrder as SalesOrder, settings, books.customer as Customer);
    expect(doc.title).toBe("أمر بيع");
    expect(doc.party?.name).toBe("شركة الأمل للتجارة");
    expect(doc.meta).toContainEqual({ label: "رقم الأمر", value: "1" });
    expect(doc.meta).toContainEqual({ label: "مرجع العميل", value: "PO-22" });
    expect(doc.rows[0]).toEqual(["1", "راوتر واي فاي 6", "قطعة", "2", "1,200.00", "", "2,400.00", "336.00 (14%)", "2,736.00"]);
    expect(doc.totals.at(-1)).toEqual({ label: "الإجمالي", value: "2,736.00", strong: true });
    expect(doc.notes).toBe("يُسلَّم على دفعتين");
    expect(salesOrderA4(books.salesOrder as SalesOrder, settings, books.customer as Customer, "en").title).toBe("Sales order");
  });
});

describe("goods receipts", () => {
  test("a goods receipt names the order, the warehouse and the supplier's note, with quantities and no prices", () => {
    const doc = goodsReceiptA4(books.goodsReceipt as GoodsReceipt, settings, books.supplier as Supplier);
    expect(doc.title).toBe("إذن استلام");
    expect(doc.party?.name).toBe("شركة المورد للشبكات");
    expect(doc.meta).toContainEqual({ label: "رقم الأمر", value: "1" });
    expect(doc.meta).toContainEqual({ label: "المخزن", value: "المخزن الرئيسي" });
    expect(doc.meta).toContainEqual({ label: "رقم إذن المورد", value: "DN-401" });
    expect(doc.rows).toEqual([["1", "راوتر واي فاي 6", "قطعة", "3"]]);
    expect(doc.totals).toEqual([]);
    expect(a4Html(doc)).not.toContain("900.00");
  });
});

describe("delivery notes against a sales order", () => {
  test("a delivery shows the order, the warehouse and the quantities, with prices only when asked", () => {
    const delivery = books.delivery as Delivery;
    const bare = deliveryA4(delivery, settings, books.customer as Customer, false);
    expect(bare.title).toBe("إذن تسليم");
    expect(bare.party?.name).toBe("شركة الأمل للتجارة");
    expect(bare.meta).toContainEqual({ label: "رقم إذن التسليم", value: "1" });
    expect(bare.meta).toContainEqual({ label: "رقم الأمر", value: "1" });
    expect(bare.meta).toContainEqual({ label: "مرجع العميل", value: "PO-22" });
    expect(bare.rows).toEqual([["1", "راوتر واي فاي 6", "قطعة", "1"]]);
    expect(bare.totals).toEqual([]);
    expect(bare.notes).toContain("الدفعة الأولى");

    const priced = deliveryA4(delivery, settings, books.customer as Customer, true);
    expect(priced.columns.map((c) => c.label)).toEqual(["م", "الصنف", "الوحدة", "الكمية", "سعر الوحدة", "الصافي"]);
    expect(priced.rows).toEqual([["1", "راوتر واي فاي 6", "قطعة", "1", "1,200.00", "1,200.00"]]);
    expect(priced.totals).toEqual([{ label: "الصافي قبل الضريبة", value: "1,200.00", strong: true }]);
    expect(deliveryA4(delivery, settings, books.customer as Customer, false, "en").title).toBe("Delivery note");
  });
});
