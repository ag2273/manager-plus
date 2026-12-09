import type { IsoDate, Piastres } from "./ledger";
import type { BasisPoints, Quantity } from "./items";
import type { PurchaseLineInput } from "./purchases";
export type PurchaseOrderInput = {
    date: IsoDate;
    supplierId: number;
    /** Where the goods are expected; a goods receipt may take them into another. */
    warehouseId: number;
    reference?: string;
    notes?: string;
    /** EGP per unit of the supplier's currency, in millionths; required when they bill in another currency. */
    rate?: number;
    /** In the supplier's currency, VAT-exclusive. */
    lines: PurchaseLineInput[];
};
export type PurchaseOrderLine = {
    lineId: number;
    itemId: number;
    nameAr: string;
    nameEn: string;
    unit: "base" | "pack";
    unitName: string;
    quantity: Quantity;
    unitPrice: Piastres;
    net: Piastres;
    vatRate: BasisPoints;
    vat: Piastres;
    /** Taken in on goods receipts so far, in thousandths of the line's unit. */
    received: Quantity;
};
export type PurchaseOrder = {
    id: number;
    number: number;
    date: IsoDate;
    supplierId: number;
    supplierName: string;
    warehouseId: number;
    reference: string;
    notes: string;
    currency: string;
    rate: number;
    /** Open, part or fully received; once cancelled, "closed" if anything had come in. */
    status: "open" | "partly_received" | "received" | "cancelled" | "closed";
    preparedBy: string;
    net: Piastres;
    vat: Piastres;
    total: Piastres;
    lines: PurchaseOrderLine[];
};
