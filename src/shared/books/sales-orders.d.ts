import type { IsoDate, Piastres } from "./ledger";
import type { InvoiceLine, InvoiceLineInput } from "./invoices";
import type { Credentials } from "./users";
import type { Quantity } from "./items";
export type SalesOrderInput = {
    date: IsoDate;
    customerId: number;
    /** Where the goods are reserved; a delivery may take them from another. */
    warehouseId: number;
    /** The customer's purchase order number or similar. */
    reference?: string;
    notes?: string;
    /** VAT-exclusive prices, from the quotation or the customer's price level. Serials are ignored. */
    lines: Omit<InvoiceLineInput, "serials">[];
    /** The quotation this order comes from; it is marked converted. */
    quotationNumber?: number;
    /** A manager's sign-in when the order takes the customer past their credit limit. */
    creditApproval?: Credentials;
};
export type SavedSalesOrder = {
    number: number;
    total: Piastres;
    /** Items ordered beyond what their warehouse has available: a warning, never a refusal. */
    short: number[];
};
export type SalesOrderLine = InvoiceLine & {
    lineId: number;
    nameAr: string;
    nameEn: string;
    unitName: string;
    /** Delivered so far, in thousandths of the line's unit. */
    delivered: Quantity;
};
/** Once cancelled, "closed" if part was delivered (the rest was cancelled). */
export type SalesOrderStatus = "open" | "partly_delivered" | "delivered" | "cancelled" | "closed";
export type SalesOrder = {
    id: number;
    number: number;
    date: IsoDate;
    customerId: number;
    customerName: string;
    warehouseId: number;
    warehouseName: string;
    reference: string;
    notes: string;
    status: SalesOrderStatus;
    preparedBy: string;
    quotationNumber: number | null;
    gross: Piastres;
    discount: Piastres;
    net: Piastres;
    vat: Piastres;
    total: Piastres;
    lines: SalesOrderLine[];
};
