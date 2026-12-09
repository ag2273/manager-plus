import type { IsoDate, Piastres } from "./ledger";
import type { Quantity } from "./items";
export type GoodsReceiptLineInput = {
    /** The purchase order line it takes from. */
    lineId: number;
    /** In thousandths of the order line's unit. */
    quantity: Quantity;
    /** One per unit, for a serialised item. */
    serials?: string[];
};
export type GoodsReceiptInput = {
    date: IsoDate;
    orderNumber: number;
    /** The warehouse the goods go into; the order's when left out. */
    warehouseId?: number;
    /** The supplier's delivery note number. */
    reference?: string;
    notes?: string;
    /** EGP per unit of a foreign order's currency, in millionths; the order's when left out. */
    rate?: number;
    lines: GoodsReceiptLineInput[];
};
export type GoodsReceiptLine = {
    lineId: number;
    orderLineId: number;
    itemId: number;
    nameAr: string;
    nameEn: string;
    unit: "base" | "pack";
    unitName: string;
    quantity: Quantity;
    /** The order's price per unit of the line, in the supplier's currency. */
    unitPrice: Piastres;
    /** In EGP, at the order's price and rate. */
    value: Piastres;
    /** Sent back to the supplier on return notes, in thousandths of the line's unit. */
    returned: Quantity;
    /** What those returns took out of stock, in EGP. */
    returnedValue: Piastres;
    serials: string[];
};
export type GoodsReceipt = {
    id: number;
    number: number;
    date: IsoDate;
    orderNumber: number;
    supplierId: number;
    supplierName: string;
    warehouseId: number;
    warehouseName: string;
    reference: string;
    notes: string;
    currency: string;
    rate: number;
    receivedBy: string;
    /** In EGP, after returns. */
    value: Piastres;
    /** The purchase invoice that billed it, once the supplier's invoice is in. */
    invoiceId: number | null;
    /** Set once the receipt is undone by a reversal. */
    voidedOn: IsoDate | null;
    lines: GoodsReceiptLine[];
};
/** A line of a return note, against one goods receipt line. */
export type ReturnLineInput = {
    /** The goods receipt line. */
    lineId: number;
    /** In thousandths of the line's unit. */
    quantity: Quantity;
    /** One per unit, for a serialised item; each received on that receipt. */
    serials?: string[];
};
/** Goods sent back to the supplier from a receipt that is not invoiced yet (#119). */
export type GoodsReceiptReturnInput = {
    date: IsoDate;
    receiptNumber: number;
    reason?: string;
    lines: ReturnLineInput[];
};
export type GoodsReceiptReturnLine = {
    /** The goods receipt line it takes from. */
    receiptLineId: number;
    itemId: number;
    nameAr: string;
    nameEn: string;
    unit: "base" | "pack";
    unitName: string;
    /** In thousandths of the line's unit. */
    quantity: Quantity;
    /** In EGP, at the receipt's cost. */
    value: Piastres;
    serials: string[];
};
export type GoodsReceiptReturn = {
    id: number;
    number: number;
    date: IsoDate;
    receiptNumber: number;
    orderNumber: number;
    supplierId: number;
    supplierName: string;
    warehouseId: number;
    warehouseName: string;
    reason: string;
    returnedBy: string;
    /** In EGP. */
    value: Piastres;
    lines: GoodsReceiptReturnLine[];
};
export type ReceivedNotInvoiced = {
    rows: {
        receiptNumber: number;
        date: IsoDate;
        orderNumber: number;
        supplierId: number;
        supplierName: string;
        value: Piastres;
    }[];
    /** Equals the credit balance of Goods received not invoiced. */
    total: Piastres;
};
/** A price on the supplier's invoice that differs from the order's, for one receipt line. */
export type ReceiptPriceInput = {
    /** The goods receipt line. */
    lineId: number;
    /** In the supplier's currency, VAT-exclusive, per unit of the line. */
    unitPrice: Piastres;
};
/** A supplier's invoice for goods already received (#117). */
export type GoodsReceiptInvoiceInput = {
    date: IsoDate;
    /** Uninvoiced receipts of one supplier. */
    receiptNumbers: number[];
    /** The supplier's own invoice number. */
    reference?: string;
    /** EGP per unit of the supplier's currency, in millionths; required when they bill in another currency. */
    rate?: number;
    /** Prices that differ from the order's; every other line is billed at the order price. */
    prices?: ReceiptPriceInput[];
};
