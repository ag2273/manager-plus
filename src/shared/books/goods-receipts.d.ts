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
    /** In EGP. */
    value: Piastres;
    /** The purchase invoice that billed it, once the supplier's invoice is in. */
    invoiceId: number | null;
    lines: GoodsReceiptLine[];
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
