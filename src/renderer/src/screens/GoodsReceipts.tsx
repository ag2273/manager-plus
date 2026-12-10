import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { GoodsReceipt, GoodsReceiptLineInput, GoodsReceiptReturn, ReceivedNotInvoiced, ReturnLineInput } from "../../../shared/books/goods-receipts";
import type { PurchaseOrder } from "../../../shared/books/purchase-orders";
import type { Warehouse } from "../../../shared/books/stock";
import { formatMoney, parseMoney } from "../../../shared/money";
import { formatRate, parseRate } from "../../../shared/rate";
import type { PricedPurchase, PurchaseLineInput } from "../../../shared/books/purchases";
import type { Currency } from "../../../shared/books/currency";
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
  const foreign = order.currency !== "EGP";
  const [rateText, setRateText] = useState(foreign ? formatRate(order.rate) : "");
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
    const rate = foreign ? parseRate(rateText) : null;
    if (foreign && rate === null) {
      setError(ar.errors["rate_invalid"]!);
      return;
    }
    setSaving(true);
    const result = await business.saveGoodsReceipt({
      date,
      orderNumber: order.number,
      warehouseId,
      reference,
      notes,
      ...(rate !== null ? { rate } : {}),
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
        {foreign && (
          <label className="field narrow">
            {ar.goodsReceipts.receiptRate(order.currency)}
            <input dir="ltr" inputMode="decimal" value={rateText} onChange={(e) => setRateText(e.target.value)} />
          </label>
        )}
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

/**
 * Goods receipts, newest first, and (for those who see the books) what is received but not
 * invoiced. The storekeeper sends goods back from an uninvoiced receipt, or voids one (#119).
 */
export function ReceiptList({ canSeeValues, canReturn }: { canSeeValues: boolean; canReturn: boolean }) {
  const [receipts, setReceipts] = useState<GoodsReceipt[]>([]);
  const [returns, setReturns] = useState<GoodsReceiptReturn[]>([]);
  const [returning, setReturning] = useState<GoodsReceipt | null>(null);
  const [voiding, setVoiding] = useState<GoodsReceipt | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [pending, setPending] = useState<ReceivedNotInvoiced | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const [picked, setPicked] = useState<number[]>([]);
  const [invoicing, setInvoicing] = useState(false);
  const [posted, setPosted] = useState(false);
  const { send, message } = useA4();

  const reload = useCallback(async () => {
    const r = await business.goodsReceipts();
    if (r.ok) setReceipts(r.value);
    const n = await business.goodsReceiptReturns();
    if (n.ok) setReturns(n.value);
    if (canSeeValues) {
      const p = await business.receivedNotInvoiced();
      if (p.ok) setPending(p.value);
    }
  }, [canSeeValues]);
  useEffect(() => {
    void reload();
  }, [reload]);

  const togglePick = (n: number) => setPicked(picked.includes(n) ? picked.filter((x) => x !== n) : [...picked, n]);
  const chosen = receipts.filter((g) => picked.includes(g.number)).sort((a, b) => a.number - b.number);

  const standing = (g: GoodsReceipt) => canReturn && g.invoiceId === null && g.voidedOn === null;

  return (
    <>
      {done && (
        <div role="status" className="ok">
          {done}
        </div>
      )}
      {returning && (
        <ReturnForm
          receipt={returning}
          onCancel={() => setReturning(null)}
          onSaved={async (number) => {
            setReturning(null);
            setDone(ar.goodsReceipts.returnSaved(number));
            await reload();
          }}
        />
      )}
      {voiding && (
        <VoidForm
          receipt={voiding}
          onCancel={() => setVoiding(null)}
          onVoided={async () => {
            setDone(ar.goodsReceipts.voidDone(voiding.number));
            setVoiding(null);
            await reload();
          }}
        />
      )}
      {posted && (
        <div role="status" className="ok">
          {ar.goodsReceipts.posted}
        </div>
      )}
      {invoicing && chosen.length > 0 && (
        <ReceiptInvoiceForm
          receipts={chosen}
          onPosted={async () => {
            setInvoicing(false);
            setPicked([]);
            setPosted(true);
            await reload();
          }}
        />
      )}
      {pending && (
        <section className="table-card" aria-label={ar.goodsReceipts.notInvoiced}>
          <h2>
            {ar.goodsReceipts.notInvoiced}: {formatMoney(pending.total)}
          </h2>
          <p className="muted small">{ar.goodsReceipts.notInvoicedHint}</p>
          {picked.length > 0 && (
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => {
                setPosted(false);
                setInvoicing(true);
              }}
            >
              {ar.goodsReceipts.invoice(picked.length)}
            </button>
          )}
          {pending.rows.length === 0 ? (
            <p className="muted empty">{ar.goodsReceipts.notInvoicedNone}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th className="col-check" />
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
                    <td>
                      <input type="checkbox" aria-label={ar.goodsReceipts.pick(r.receiptNumber)} checked={picked.includes(r.receiptNumber)} onChange={() => togglePick(r.receiptNumber)} />
                    </td>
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
                  <td className="muted">
                    {g.receivedBy}
                    {g.invoiceId !== null && <span className="chip"> {ar.goodsReceipts.invoiced}</span>}
                    {g.voidedOn !== null && <span className="chip"> {ar.goodsReceipts.voidedChip}</span>}
                  </td>
                  <td>
                    <div className="actions">
                      <button type="button" className="btn btn-small" aria-expanded={open === g.id} onClick={() => setOpen(open === g.id ? null : g.id)}>
                        {ar.goodsReceipts.details}
                      </button>
                      {standing(g) && (
                        <>
                          <button
                            type="button"
                            className="btn btn-small"
                            onClick={() => {
                              setDone(null);
                              setVoiding(null);
                              setReturning(g);
                            }}
                          >
                            {ar.goodsReceipts.returnAction}
                          </button>
                          {g.lines.every((l) => l.returned === 0) && (
                            <button
                              type="button"
                              className="btn btn-small"
                              onClick={() => {
                                setDone(null);
                                setReturning(null);
                                setVoiding(g);
                              }}
                            >
                              {ar.goodsReceipts.voidAction}
                            </button>
                          )}
                        </>
                      )}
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
                            <th className="col-money">{ar.goodsReceipts.returned}</th>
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
                              <td className="num">{l.returned > 0 ? formatQuantity(l.returned) : ""}</td>
                              {canSeeValues && <td className="num">{formatMoney(l.value - l.returnedValue)}</td>}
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
      <section className="table-card" aria-label={ar.goodsReceipts.returns}>
        <h2>{ar.goodsReceipts.returns}</h2>
        {returns.length === 0 ? (
          <p className="muted empty">{ar.goodsReceipts.returnsNone}</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th className="col-type">{ar.goodsReceipts.returnNumber}</th>
                <th className="col-type">{ar.purchases.date}</th>
                <th className="col-type">{ar.goodsReceipts.receipt}</th>
                <th>{ar.goodsReceipts.supplier}</th>
                <th>{ar.goodsReceipts.details}</th>
                <th>{ar.goodsReceipts.reason}</th>
                {canSeeValues && <th className="col-money">{ar.goodsReceipts.value}</th>}
                <th className="col-type">{ar.goodsReceipts.returnedBy}</th>
              </tr>
            </thead>
            <tbody>
              {returns.map((n) => (
                <tr key={n.id}>
                  <td>{n.number}</td>
                  <td className="muted">{n.date}</td>
                  <td>{n.receiptNumber}</td>
                  <td>{n.supplierName}</td>
                  <td className="small">
                    {n.lines.map((l) => (
                      <div key={l.receiptLineId}>
                        {l.nameAr}: {formatQuantity(l.quantity)} {l.unitName}
                        {l.serials.length > 0 && <span dir="ltr"> ({l.serials.join("، ")})</span>}
                      </div>
                    ))}
                  </td>
                  <td className="muted" dir="auto">
                    {n.reason}
                  </td>
                  {canSeeValues && <td className="num">{formatMoney(n.value)}</td>}
                  <td className="muted">{n.returnedBy}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}

/** Goods going back to the supplier from one uninvoiced receipt, at the receipt's cost (#119). */
function ReturnForm({ receipt, onSaved, onCancel }: { receipt: GoodsReceipt; onSaved: (number: number) => void | Promise<void>; onCancel: () => void }) {
  const [serialised, setSerialised] = useState<Set<number>>(new Set());
  const [date, setDate] = useState(today());
  const [reason, setReason] = useState("");
  const [quantities, setQuantities] = useState<Record<number, string>>({});
  const [serials, setSerials] = useState<Record<number, string>>({});
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const kept = (l: GoodsReceipt["lines"][number]) => l.quantity - l.returned;

  useEffect(() => {
    void business.items().then((r) => r.ok && setSerialised(new Set(r.value.filter((i) => i.serialised).map((i) => i.id))));
  }, []);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const lines: ReturnLineInput[] = [];
    for (const l of receipt.lines) {
      const text = (quantities[l.lineId] ?? "").trim();
      if (text === "") continue;
      const quantity = parseQuantity(text);
      if (quantity === null) {
        setError(ar.errors["quantity_invalid"]!);
        return;
      }
      if (quantity === 0) continue;
      const given = splitSerials(serials[l.lineId] ?? "");
      lines.push({ lineId: l.lineId, quantity, ...(given.length > 0 ? { serials: given } : {}) });
    }
    setSaving(true);
    const result = await business.returnGoodsReceipt({ date, receiptNumber: receipt.number, reason, lines });
    setSaving(false);
    if (!result.ok) {
      setError(errorText(result));
      return;
    }
    await onSaved(result.value);
  }

  return (
    <form className="card" onSubmit={submit} aria-label={ar.goodsReceipts.returnTitle(receipt.number)}>
      <p className="muted">
        {ar.goodsReceipts.returnTitle(receipt.number)} · {ar.goodsReceipts.returnHint}
      </p>
      {error && (
        <div role="alert" className="error">
          {error}
        </div>
      )}
      <div className="form-row">
        <label className="field narrow">
          {ar.purchases.date}
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
        <label className="field">
          {ar.goodsReceipts.reason}
          <input dir="auto" value={reason} onChange={(e) => setReason(e.target.value)} />
        </label>
      </div>
      <table className="lines">
        <thead>
          <tr>
            <th>{ar.purchases.item}</th>
            <th className="col-type">{ar.purchases.unit}</th>
            <th className="col-money">{ar.goodsReceipts.kept}</th>
            <th className="col-money">{ar.goodsReceipts.returnQuantity}</th>
          </tr>
        </thead>
        <tbody>
          {receipt.lines.map((l) => (
            <tr key={l.lineId}>
              <td>
                {l.nameAr}
                {serialised.has(l.itemId) && kept(l) > 0 && <SerialsField name={l.nameAr} value={serials[l.lineId] ?? ""} onChange={(text) => setSerials({ ...serials, [l.lineId]: text })} />}
              </td>
              <td className="muted">{l.unitName}</td>
              <td className="num">{formatQuantity(kept(l))}</td>
              <td>
                <input
                  dir="ltr"
                  inputMode="decimal"
                  aria-label={`${ar.goodsReceipts.returnQuantity}: ${l.nameAr}`}
                  disabled={kept(l) === 0}
                  value={quantities[l.lineId] ?? ""}
                  onChange={(e) => setQuantities({ ...quantities, [l.lineId]: e.target.value })}
                />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="actions">
        <button type="submit" className="btn btn-primary" disabled={saving}>
          {ar.goodsReceipts.saveReturn}
        </button>
        <button type="button" className="btn" onClick={onCancel}>
          {ar.goodsReceipts.cancel}
        </button>
      </div>
    </form>
  );
}

/** Voiding a receipt with nothing invoiced or returned, by a reversing entry on the date given. */
function VoidForm({ receipt, onVoided, onCancel }: { receipt: GoodsReceipt; onVoided: () => void | Promise<void>; onCancel: () => void }) {
  const [date, setDate] = useState(today());
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  async function submit(event: FormEvent) {
    event.preventDefault();
    setSaving(true);
    const result = await business.voidGoodsReceipt(receipt.number, date);
    setSaving(false);
    if (!result.ok) {
      setError(errorText(result));
      return;
    }
    await onVoided();
  }

  return (
    <form className="card" onSubmit={submit} aria-label={ar.goodsReceipts.confirmVoid(receipt.number)}>
      <p className="muted">{ar.goodsReceipts.voidHint}</p>
      {error && (
        <div role="alert" className="error">
          {error}
        </div>
      )}
      <div className="form-row">
        <label className="field narrow">
          {ar.goodsReceipts.voidDate}
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
      </div>
      <div className="actions">
        <button type="submit" className="btn btn-danger" disabled={saving}>
          {ar.goodsReceipts.confirmVoid(receipt.number)}
        </button>
        <button type="button" className="btn" onClick={onCancel}>
          {ar.goodsReceipts.cancel}
        </button>
      </div>
    </form>
  );
}

/**
 * The supplier's invoice for picked receipts (#117): each line at the order price unless the
 * invoice says otherwise. Net, VAT and totals come from the core.
 */
function ReceiptInvoiceForm({ receipts, onPosted }: { receipts: GoodsReceipt[]; onPosted: () => void | Promise<void> }) {
  const currency = receipts[0]!.currency;
  const foreign = currency !== "EGP";
  // What each receipt kept after returns to the supplier; a line sent back in full is not billed.
  const lines = receipts.flatMap((g) => g.lines).flatMap((l) => (l.quantity > l.returned ? [{ ...l, quantity: l.quantity - l.returned }] : []));
  const [date, setDate] = useState(today());
  const [reference, setReference] = useState("");
  const [rateText, setRateText] = useState(foreign ? formatRate(receipts[0]!.rate) : "");
  const [prices, setPrices] = useState<Record<number, string>>(() => Object.fromEntries(lines.map((l) => [l.lineId, formatMoney(l.unitPrice).replace(/,/g, "")])));
  const [priced, setPriced] = useState<PricedPurchase | null>(null);
  const [error, setError] = useState<string | null>(null);
  const rate = foreign ? parseRate(rateText) : null;

  const priceOf = (lineId: number) => parseMoney(prices[lineId] ?? "");
  const asPurchase = (): PurchaseLineInput[] | null => {
    const out: PurchaseLineInput[] = [];
    for (const l of lines) {
      const unitPrice = priceOf(l.lineId);
      if (unitPrice === null) return null;
      out.push({ itemId: l.itemId, unit: l.unit, quantity: l.quantity, unitPrice });
    }
    return out;
  };

  useEffect(() => {
    const purchase = asPurchase();
    if (purchase === null || (foreign && rate === null)) {
      setPriced(null);
      return;
    }
    let stale = false;
    const money = foreign && rate !== null ? { currency: currency as Currency, rate } : undefined;
    void business.pricePurchase(date, purchase, money).then((r) => {
      if (!stale) setPriced(r.ok ? r.value : null);
    });
    return () => {
      stale = true;
    };
  }, [date, prices, rateText]);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const changed = [];
    for (const l of lines) {
      const unitPrice = priceOf(l.lineId);
      if (unitPrice === null) {
        setError(ar.errors["price_invalid"]!);
        return;
      }
      if (unitPrice !== l.unitPrice) changed.push({ lineId: l.lineId, unitPrice });
    }
    const result = await business.invoiceGoodsReceipts({
      date,
      receiptNumbers: receipts.map((g) => g.number),
      reference,
      ...(foreign && rate !== null ? { rate } : {}),
      prices: changed,
    });
    if (!result.ok) {
      setError(errorText(result));
      return;
    }
    await onPosted();
  }

  return (
    <form className="card" onSubmit={submit} aria-label={ar.goodsReceipts.invoiceTitle}>
      <h2>
        {ar.goodsReceipts.invoiceTitle}: {receipts[0]!.supplierName}
      </h2>
      <p className="muted small">
        {ar.goodsReceipts.fromReceipts(receipts.map((g) => g.number).join("، "))} · {ar.goodsReceipts.invoiceHint}
      </p>
      {error && (
        <div role="alert" className="error">
          {error}
        </div>
      )}
      <div className="form-row">
        <label className="field narrow">
          {ar.purchases.date}
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
        <label className="field">
          {ar.goodsReceipts.supplierInvoice}
          <input dir="auto" value={reference} onChange={(e) => setReference(e.target.value)} />
        </label>
        {foreign && (
          <label className="field narrow">
            {ar.goodsReceipts.rate} ({currency})
            <input dir="ltr" inputMode="decimal" value={rateText} onChange={(e) => setRateText(e.target.value)} />
          </label>
        )}
      </div>
      <table className="lines">
        <thead>
          <tr>
            <th>{ar.purchases.item}</th>
            <th className="col-type">{ar.purchases.unit}</th>
            <th className="col-money">{ar.purchases.quantity}</th>
            <th className="col-money">{ar.goodsReceipts.orderPrice}</th>
            <th className="col-money">{ar.goodsReceipts.invoicePrice}</th>
            <th className="col-money">{ar.purchases.net}</th>
            <th className="col-money">{ar.purchases.vat}</th>
          </tr>
        </thead>
        <tbody>
          {lines.map((l, i) => (
            <tr key={l.lineId}>
              <td>{l.nameAr}</td>
              <td className="muted">{l.unitName}</td>
              <td className="num">{formatQuantity(l.quantity)}</td>
              <td className="num muted">{formatMoney(l.unitPrice)}</td>
              <td>
                <input
                  dir="ltr"
                  inputMode="decimal"
                  aria-label={`${ar.goodsReceipts.invoicePrice}: ${l.nameAr}`}
                  value={prices[l.lineId] ?? ""}
                  onChange={(e) => setPrices({ ...prices, [l.lineId]: e.target.value })}
                />
              </td>
              <td className="num">{priced?.lines[i] && formatMoney(priced.lines[i]!.net)}</td>
              <td className="num">{priced?.lines[i] && formatMoney(priced.lines[i]!.vat)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {priced && (
        <p className="totals">
          {ar.purchases.net}: {formatMoney(priced.net)} · {ar.purchases.vat}: {formatMoney(priced.vat)} · {ar.purchases.totalWithVat}: {foreign && `${currency} `}
          {formatMoney(priced.total)}
          {foreign && ` (${formatMoney(priced.totalEgp)})`}
        </p>
      )}
      <button type="submit" className="btn btn-primary">
        {ar.goodsReceipts.post}
      </button>
    </form>
  );
}
