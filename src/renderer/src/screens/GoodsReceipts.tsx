import { useEffect, useState, type FormEvent } from "react";
import type { GoodsReceipt, GoodsReceiptLineInput, ReceivedNotInvoiced } from "../../../shared/books/goods-receipts";
import type { PurchaseOrder } from "../../../shared/books/purchase-orders";
import type { Warehouse } from "../../../shared/books/stock";
import { formatMoney } from "../../../shared/money";
import { formatQuantity, parseQuantity } from "../../../shared/quantity";
import { business, errorText, today } from "../api";
import { ar } from "../strings";
import { useA4 } from "./Parties";
import { SerialsField, splitSerials } from "./Serials";

/**
 * Receiving goods against an open purchase order (#116): what arrived of each line, into the
 * order's warehouse or another, with serials for serialised items. Each line starts at what is left.
 */
export function ReceiptForm({ order, onSaved }: { order: PurchaseOrder; onSaved: (number: number) => void | Promise<void> }) {
  const [warehouses, setWarehouses] = useState<Warehouse[]>([]);
  const [serialised, setSerialised] = useState<Set<number>>(new Set());
  const [warehouseId, setWarehouseId] = useState(order.warehouseId);
  const [date, setDate] = useState(today());
  const [reference, setReference] = useState("");
  const [notes, setNotes] = useState("");
  const left = (l: PurchaseOrder["lines"][number]) => Math.max(l.quantity - l.received, 0);
  const [quantities, setQuantities] = useState<Record<number, string>>(() => Object.fromEntries(order.lines.map((l) => [l.lineId, left(l) > 0 ? formatQuantity(left(l)) : ""])));
  const [serials, setSerials] = useState<Record<number, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    void business.warehouses().then((r) => r.ok && setWarehouses(r.value.filter((w) => w.active)));
    void business.items().then((r) => r.ok && setSerialised(new Set(r.value.filter((i) => i.serialised).map((i) => i.id))));
  }, []);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const lines: GoodsReceiptLineInput[] = [];
    for (const l of order.lines) {
      const text = (quantities[l.lineId] ?? "").trim();
      if (text === "") continue;
      const quantity = parseQuantity(text);
      if (quantity === null) {
        setError(ar.errors["quantity_invalid"]!);
        return;
      }
      if (quantity === 0) continue;
      const given = splitSerials(serials[l.lineId] ?? "");
      lines.push({
        lineId: l.lineId,
        quantity,
        ...(given.length > 0 ? { serials: given } : {}),
      });
    }
    setSaving(true);
    const result = await business.saveGoodsReceipt({
      date,
      orderNumber: order.number,
      warehouseId,
      reference,
      notes,
      lines,
    });
    setSaving(false);
    if (!result.ok) {
      setError(errorText(result));
      return;
    }
    await onSaved(result.value);
  }

  return (
    <form className="card" onSubmit={submit} aria-label={ar.goodsReceipts.title(order.number)}>
      <p className="muted">
        {ar.goodsReceipts.title(order.number)} · {ar.goodsReceipts.hint}
      </p>
      {error && (
        <div role="alert" className="error">
          {error}
        </div>
      )}
      <div className="form-row">
        <label className="field">
          {ar.goodsReceipts.warehouse}
          <select value={warehouseId} onChange={(e) => setWarehouseId(Number(e.target.value))}>
            {warehouses.map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field narrow">
          {ar.purchases.date}
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
        <label className="field">
          {ar.goodsReceipts.reference}
          <input dir="auto" value={reference} onChange={(e) => setReference(e.target.value)} />
        </label>
      </div>
      <table className="lines">
        <thead>
          <tr>
            <th>{ar.purchases.item}</th>
            <th className="col-type">{ar.purchases.unit}</th>
            <th className="col-money">{ar.goodsReceipts.ordered}</th>
            <th className="col-money">{ar.goodsReceipts.remaining}</th>
            <th className="col-money">{ar.goodsReceipts.quantity}</th>
          </tr>
        </thead>
        <tbody>
          {order.lines.map((l) => (
            <tr key={l.lineId}>
              <td>
                {l.nameAr}
                {serialised.has(l.itemId) && left(l) > 0 && <SerialsField name={l.nameAr} value={serials[l.lineId] ?? ""} onChange={(text) => setSerials({ ...serials, [l.lineId]: text })} />}
              </td>
              <td className="muted">{l.unitName}</td>
              <td className="num">{formatQuantity(l.quantity)}</td>
              <td className="num">{formatQuantity(left(l))}</td>
              <td>
                <input
                  dir="ltr"
                  inputMode="decimal"
                  aria-label={`${ar.goodsReceipts.quantity}: ${l.nameAr}`}
                  disabled={left(l) === 0}
                  value={quantities[l.lineId] ?? ""}
                  onChange={(e) => setQuantities({ ...quantities, [l.lineId]: e.target.value })}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <label className="field">
        {ar.goodsReceipts.notes}
        <textarea rows={2} value={notes} onChange={(e) => setNotes(e.target.value)} />
      </label>
      <button type="submit" className="btn btn-primary" disabled={saving}>
        {ar.goodsReceipts.save}
      </button>
    </form>
  );
}

/** Goods receipts, newest first, and (for those who see the books) what is received but not invoiced. */
export function ReceiptList({ canSeeValues }: { canSeeValues: boolean }) {
  const [receipts, setReceipts] = useState<GoodsReceipt[]>([]);
  const [pending, setPending] = useState<ReceivedNotInvoiced | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const { send, message } = useA4();

  useEffect(() => {
    void business.goodsReceipts().then((r) => r.ok && setReceipts(r.value));
    if (canSeeValues) void business.receivedNotInvoiced().then((r) => r.ok && setPending(r.value));
  }, [canSeeValues]);

  return (
    <>
      {pending && (
        <section className="table-card" aria-label={ar.goodsReceipts.notInvoiced}>
          <h2>
            {ar.goodsReceipts.notInvoiced}: {formatMoney(pending.total)}
          </h2>
          <p className="muted small">{ar.goodsReceipts.notInvoicedHint}</p>
          {pending.rows.length === 0 ? (
            <p className="muted empty">{ar.goodsReceipts.notInvoicedNone}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th className="col-type">{ar.goodsReceipts.number}</th>
                  <th className="col-type">{ar.purchases.date}</th>
                  <th className="col-type">{ar.goodsReceipts.order}</th>
                  <th>{ar.goodsReceipts.supplier}</th>
                  <th className="col-money">{ar.goodsReceipts.value}</th>
                </tr>
              </thead>
              <tbody>
                {pending.rows.map((r) => (
                  <tr key={r.receiptNumber}>
                    <td>{r.receiptNumber}</td>
                    <td className="muted">{r.date}</td>
                    <td>{r.orderNumber}</td>
                    <td>{r.supplierName}</td>
                    <td className="num">{formatMoney(r.value)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      )}
      <section className="table-card" aria-label={ar.purchases.tabs.receipts}>
        {message && (
          <div role={message.ok ? "status" : "alert"} className={message.ok ? "ok" : "error"}>
            {message.text}
          </div>
        )}
        {receipts.length === 0 ? (
          <p className="muted empty">{ar.goodsReceipts.none}</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th className="col-type">{ar.goodsReceipts.number}</th>
                <th className="col-type">{ar.purchases.date}</th>
                <th className="col-type">{ar.goodsReceipts.order}</th>
                <th>{ar.goodsReceipts.supplier}</th>
                <th>{ar.goodsReceipts.warehouse}</th>
                <th className="col-type">{ar.goodsReceipts.reference}</th>
                {canSeeValues && <th className="col-money">{ar.goodsReceipts.value}</th>}
                <th className="col-type">{ar.goodsReceipts.receivedBy}</th>
                <th className="col-actions" />
              </tr>
            </thead>
            <tbody>
              {receipts.map((g) => [
                <tr key={g.id}>
                  <td>{g.number}</td>
                  <td className="muted">{g.date}</td>
                  <td>{g.orderNumber}</td>
                  <td>{g.supplierName}</td>
                  <td>{g.warehouseName}</td>
                  <td className="muted" dir="auto">
                    {g.reference}
                  </td>
                  {canSeeValues && <td className="num">{formatMoney(g.value)}</td>}
                  <td className="muted">{g.receivedBy}</td>
                  <td>
                    <div className="actions">
                      <button type="button" className="btn btn-small" aria-expanded={open === g.id} onClick={() => setOpen(open === g.id ? null : g.id)}>
                        {ar.goodsReceipts.details}
                      </button>
                      <button
                        type="button"
                        className="btn btn-small"
                        onClick={() =>
                          void send({
                            kind: "goodsReceipt",
                            number: g.number,
                            output: "print",
                          })
                        }
                      >
                        {ar.parties.print}
                      </button>
                      <button
                        type="button"
                        className="btn btn-small"
                        onClick={() =>
                          void send({
                            kind: "goodsReceipt",
                            number: g.number,
                            output: "pdf",
                          })
                        }
                      >
                        {ar.parties.pdf}
                      </button>
                    </div>
                  </td>
                </tr>,
                open === g.id && (
                  <tr key={`${g.id}-lines`}>
                    <td colSpan={canSeeValues ? 9 : 8}>
                      <table className="lines" aria-label={ar.goodsReceipts.details}>
                        <thead>
                          <tr>
                            <th>{ar.purchases.item}</th>
                            <th className="col-type">{ar.purchases.unit}</th>
                            <th className="col-money">{ar.purchases.quantity}</th>
                            {canSeeValues && <th className="col-money">{ar.goodsReceipts.value}</th>}
                            <th>{ar.goodsReceipts.serials}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {g.lines.map((l) => (
                            <tr key={l.lineId}>
                              <td>{l.nameAr}</td>
                              <td className="muted">{l.unitName}</td>
                              <td className="num">{formatQuantity(l.quantity)}</td>
                              {canSeeValues && <td className="num">{formatMoney(l.value)}</td>}
                              <td dir="ltr" className="small">
                                {l.serials.join("، ")}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                      {g.notes && <p className="muted small">{g.notes}</p>}
                    </td>
                  </tr>
                ),
              ])}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}
