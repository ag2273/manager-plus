import type { IsoDate, Piastres } from "./ledger";
import type { Quantity } from "./items";
export type DeliveryLineInput = {
    /** The sales order line it delivers. */
    lineId: number;
    /** In thousandths of the order line's unit. */
    quantity: Quantity;
    /** One per unit, for a serialised item. */
    serials?: string[];
};
export type DeliveryInput = {
    date: IsoDate;
    orderNumber: number;
    /** The warehouse the goods leave; the order's when left out. */
    warehouseId?: number;
    notes?: string;
    lines: DeliveryLineInput[];
};
export type SavedDelivery = {
    number: number;
    /** What the goods cost, at weighted average, posted to cost of goods sold. */
    cost: Piastres;
    /** Items this delivery took below zero: a warning, never a refusal. */
    belowZero: number[];
};
export type DeliveryLine = {
    lineId: number;
    orderLineId: number;
    itemId: number;
    nameAr: string;
    nameEn: string;
    unit: "base" | "pack";
    unitName: string;
    /** Delivered. */
    quantity: Quantity;
    /** Brought back since by return notes (#124). */
    returned: Quantity;
    /** The order's VAT-exclusive price per unit of the line. */
    unitPrice: Piastres;
    /** At the order's price, after its discount, before VAT, for what the line still holds; as billed once invoiced. */
    net: Piastres;
    /** What the goods still out cost. */
    cost: Piastres;
    serials: string[];
    /** The warranty, which starts on the delivery date. */
    warrantyEnds: IsoDate | null;
};
export type Delivery = {
    id: number;
    number: number;
    date: IsoDate;
    orderNumber: number;
    customerId: number;
    customerName: string;
    warehouseId: number;
    warehouseName: string;
    /** The order's reference. */
    reference: string;
    notes: string;
    deliveredBy: string;
    /** The sales invoice that billed it (#123), once invoiced. */
    invoiceNumber: number | null;
    /** The date it was undone on (#124), for a voided delivery. */
    voidedOn: IsoDate | null;
    net: Piastres;
    cost: Piastres;
    lines: DeliveryLine[];
};
export type BackorderRow = {
    orderNumber: number;
    date: IsoDate;
    customerId: number;
    customerName: string;
    warehouseId: number;
    itemId: number;
    nameAr: string;
    unitName: string;
    /** In thousandths of the line's unit. */
    ordered: Quantity;
    delivered: Quantity;
    remaining: Quantity;
};
export type DeliveredNotInvoicedRow = {
    deliveryNumber: number;
    date: IsoDate;
    orderNumber: number;
    customerId: number;
    customerName: string;
    /** At the order's prices, before VAT. */
    net: Piastres;
};
export type DeliveredNotInvoiced = {
    rows: DeliveredNotInvoicedRow[];
    total: Piastres;
};
/** A sales invoice for delivery notes (#123): uninvoiced deliveries of one customer, at the orders' prices. */
export type DeliveryInvoiceInput = {
    date: IsoDate;
    deliveryNumbers: number[];
    /** The customer's reference; the orders' references when left out. */
    reference?: string;
    notes?: string;
};
/** Goods coming back from the customer against an uninvoiced delivery note (#124). */
export type DeliveryReturnInput = {
    date: IsoDate;
    deliveryNumber: number;
    reason?: string;
    /** `lineId` is the delivery note line's. */
    lines: DeliveryLineInput[];
};
export type DeliveryReturnLine = {
    deliveryLineId: number;
    itemId: number;
    nameAr: string;
    nameEn: string;
    unit: "base" | "pack";
    unitName: string;
    quantity: Quantity;
    /** At the delivery's cost. */
    cost: Piastres;
    serials: string[];
};
export type DeliveryReturn = {
    id: number;
    number: number;
    date: IsoDate;
    deliveryNumber: number;
    orderNumber: number;
    customerId: number;
    customerName: string;
    warehouseId: number;
    warehouseName: string;
    reason: string;
    returnedBy: string;
    cost: Piastres;
    lines: DeliveryReturnLine[];
};
