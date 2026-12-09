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
