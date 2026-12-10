import { useCallback, useEffect, useState, type FormEvent } from "react";
import type { BackorderRow, DeliveredNotInvoiced, Delivery, DeliveryLineInput } from "../../../shared/books/deliveries";
import type { SalesOrder } from "../../../shared/books/sales-orders";
import type { Warehouse } from "../../../shared/books/stock";
import { formatMoney } from "../../../shared/money";
import { formatQuantity, parseQuantity } from "../../../shared/quantity";
import { business, errorText, today } from "../api";
import { ar } from "../strings";
import { useA4 } from "./Parties";
import { SerialsField, splitSerials } from "./Serials";

/** The storekeeper's side of a sales order (#122): pick an open order, then deliver what leaves now. */
export function DeliverView() {
  const [orders, setOrders] = useState<SalesOrder[]>([]);
  const [order, setOrder] = useState<SalesOrder | null>(null);
  const [done, setDone] = useState<string | null>(null);

  const reload = useCallback(async () => {
    const r = await business.openSalesOrders();
    if (r.ok) setOrders(r.value.filter((o) => o.status !== "delivered"));
  }, []);
  useEffect(() => {
    void reload();
  }, [reload]);

  if (order) {
    return (
      <>
        <button type="button" className="btn btn-small" onClick={() => setOrder(null)}>
          {ar.deliveries.back}
        </button>
        <DeliveryForm
          order={order}
          onSaved={async (text) => {
            setOrder(null);
            setDone(text);
            await reload();
          }}
        />
      </>
    );
  }

  return (
    <section className="table-card" aria-label={ar.warehouses.tabs.deliver}>
      {done && (
        <div role="status" className="ok">
          {done}
        </div>
      )}
      <p className="muted">{ar.deliveries.pickOrder}</p>
      {orders.length === 0 ? (
        <p className="muted empty">{ar.deliveries.noOpenOrders}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th className="col-type">{ar.deliveries.order}</th>
              <th className="col-type">{ar.deliveries.date}</th>
              <th>{ar.deliveries.customer}</th>
              <th>{ar.deliveries.warehouse}</th>
              <th className="col-type">{ar.salesOrders.status}</th>
              <th className="col-actions" />
            </tr>
          </thead>
          <tbody>
            {orders.map((o) => (
              <tr key={o.id}>
                <td>{o.number}</td>
                <td className="muted">{o.date}</td>
                <td>{o.customerName}</td>
                <td>{o.warehouseName}</td>
                <td>
                  <span className="chip">{ar.salesOrders.statuses[o.status]}</span>
                </td>
                <td>
                  <button
                    type="button"
                    className="btn btn-small btn-primary"
                    onClick={() => {
                      setDone(null);
                      setOrder(o);
                    }}
                  >
                    {ar.deliveries.deliver}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </section>
  );
}

/** What leaves now of each order line, from the order's warehouse or another; each line starts at what is left. */
function DeliveryForm({ order, onSaved }: { order: SalesOrder; onSaved: (message: string) => void | Promise<void> }) {
  const [warehouses, setWarehouses] = useState<Warehouse[]>([]);
  const [serialised, setSerialised] = useState<Set<number>>(new Set());
  const [warehouseId, setWarehouseId] = useState(order.warehouseId);
  const [date, setDate] = useState(today());
  const [notes, setNotes] = useState("");
  const left = (l: SalesOrder["lines"][number]) => Math.max(l.quantity - l.delivered, 0);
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
    const lines: DeliveryLineInput[] = [];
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
      lines.push({ lineId: l.lineId, quantity, ...(given.length > 0 ? { serials: given } : {}) });
    }
    setSaving(true);
    const result = await business.saveDelivery({ date, orderNumber: order.number, warehouseId, notes, lines });
    setSaving(false);
    if (!result.ok) {
      setError(errorText(result));
      return;
    }
    const saved = ar.deliveries.saved(result.value.number);
    await onSaved(result.value.belowZero.length > 0 ? `${saved} ${ar.deliveries.belowZero}` : saved);
  }

  return (
    <form className="card" onSubmit={submit} aria-label={ar.deliveries.title(order.number)}>
      <p className="muted">
        {ar.deliveries.title(order.number)} · {order.customerName} · {ar.deliveries.hint}
      </p>
      {error && (
        <div role="alert" className="error">
          {error}
        </div>
      )}
      <div className="form-row">
        <label className="field">
          {ar.deliveries.warehouse}
          <select value={warehouseId} onChange={(e) => setWarehouseId(Number(e.target.value))}>
            {warehouses.map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field narrow">
          {ar.deliveries.date}
          <input type="date" value={date} onChange={(e) => setDate(e.target.value)} />
        </label>
      </div>
      <table className="lines">
        <thead>
          <tr>
            <th>{ar.deliveries.item}</th>
            <th className="col-type">{ar.deliveries.unit}</th>
            <th className="col-money">{ar.deliveries.ordered}</th>
            <th className="col-money">{ar.deliveries.remaining}</th>
            <th className="col-money">{ar.deliveries.quantity}</th>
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
                  aria-label={`${ar.deliveries.quantity}: ${l.nameAr}`}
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
        {ar.deliveries.notes}
        <textarea rows={2} value={notes} onChange={(e) => setNotes(e.target.value)} />
      </label>
      <button type="submit" className="btn btn-primary" disabled={saving}>
        {ar.deliveries.save}
      </button>
    </form>
  );
}

/**
 * Delivery notes, newest first, printed with or without prices; what open orders still owe; and,
 * for those who see the books, what is delivered but not invoiced.
 */
export function DeliveryList({ canSeeValues }: { canSeeValues: boolean }) {
  const [deliveries, setDeliveries] = useState<Delivery[]>([]);
  const [backorders, setBackorders] = useState<BackorderRow[]>([]);
  const [pending, setPending] = useState<DeliveredNotInvoiced | null>(null);
  const [open, setOpen] = useState<number | null>(null);
  const { send, message } = useA4();

  useEffect(() => {
    void business.deliveries().then((r) => r.ok && setDeliveries(r.value));
    void business.backorders().then((r) => r.ok && setBackorders(r.value));
    if (canSeeValues) void business.deliveredNotInvoiced().then((r) => r.ok && setPending(r.value));
  }, [canSeeValues]);

  const columns = canSeeValues ? 8 : 7;
  return (
    <>
      {pending && (
        <section className="table-card" aria-label={ar.deliveries.notInvoiced}>
          <h2>
            {ar.deliveries.notInvoiced}: {formatMoney(pending.total)}
          </h2>
          <p className="muted small">{ar.deliveries.notInvoicedHint}</p>
          {pending.rows.length === 0 ? (
            <p className="muted empty">{ar.deliveries.notInvoicedNone}</p>
          ) : (
            <table>
              <thead>
                <tr>
                  <th className="col-type">{ar.deliveries.number}</th>
                  <th className="col-type">{ar.deliveries.date}</th>
                  <th className="col-type">{ar.deliveries.order}</th>
                  <th>{ar.deliveries.customer}</th>
                  <th className="col-money">{ar.deliveries.value}</th>
                </tr>
              </thead>
              <tbody>
                {pending.rows.map((r) => (
                  <tr key={r.deliveryNumber}>
                    <td>{r.deliveryNumber}</td>
                    <td className="muted">{r.date}</td>
                    <td>{r.orderNumber}</td>
                    <td>{r.customerName}</td>
                    <td className="num">{formatMoney(r.net)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </section>
      )}
      <section className="table-card" aria-label={ar.warehouses.tabs.deliveries}>
        {message && (
          <div role={message.ok ? "status" : "alert"} className={message.ok ? "ok" : "error"}>
            {message.text}
          </div>
        )}
        {deliveries.length === 0 ? (
          <p className="muted empty">{ar.deliveries.none}</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th className="col-type">{ar.deliveries.number}</th>
                <th className="col-type">{ar.deliveries.date}</th>
                <th className="col-type">{ar.deliveries.order}</th>
                <th>{ar.deliveries.customer}</th>
                <th>{ar.deliveries.warehouse}</th>
                {canSeeValues && <th className="col-money">{ar.deliveries.value}</th>}
                <th className="col-type">{ar.deliveries.deliveredBy}</th>
                <th className="col-actions" />
              </tr>
            </thead>
            <tbody>
              {deliveries.map((d) => [
                <tr key={d.id}>
                  <td>{d.number}</td>
                  <td className="muted">{d.date}</td>
                  <td>{d.orderNumber}</td>
                  <td>{d.customerName}</td>
                  <td>{d.warehouseName}</td>
                  {canSeeValues && <td className="num">{formatMoney(d.net)}</td>}
                  <td className="muted">{d.deliveredBy}</td>
                  <td>
                    <div className="actions">
                      <button type="button" className="btn btn-small" aria-expanded={open === d.id} onClick={() => setOpen(open === d.id ? null : d.id)}>
                        {ar.deliveries.details}
                      </button>
                      <button type="button" className="btn btn-small" onClick={() => void send({ kind: "delivery", number: d.number, prices: false, output: "print" })}>
                        {ar.parties.print} ({ar.deliveries.withoutPrices})
                      </button>
                      <button type="button" className="btn btn-small" onClick={() => void send({ kind: "delivery", number: d.number, prices: true, output: "print" })}>
                        {ar.parties.print} ({ar.deliveries.withPrices})
                      </button>
                      <button type="button" className="btn btn-small" onClick={() => void send({ kind: "delivery", number: d.number, prices: true, output: "pdf" })}>
                        {ar.parties.pdf}
                      </button>
                    </div>
                  </td>
                </tr>,
                open === d.id && (
                  <tr key={`${d.id}-lines`}>
                    <td colSpan={columns}>
                      <table className="lines" aria-label={ar.deliveries.details}>
                        <thead>
                          <tr>
                            <th>{ar.deliveries.item}</th>
                            <th className="col-type">{ar.deliveries.unit}</th>
                            <th className="col-money">{ar.deliveries.quantity}</th>
                            {canSeeValues && <th className="col-money">{ar.deliveries.value}</th>}
                            <th>{ar.deliveries.serials}</th>
                          </tr>
                        </thead>
                        <tbody>
                          {d.lines.map((l) => (
                            <tr key={l.lineId}>
                              <td>{l.nameAr}</td>
                              <td className="muted">{l.unitName}</td>
                              <td className="num">{formatQuantity(l.quantity)}</td>
                              {canSeeValues && <td className="num">{formatMoney(l.net)}</td>}
                              <td dir="ltr" className="small">
                                {l.serials.join("، ")}
                              </td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </td>
                  </tr>
                ),
              ])}
            </tbody>
          </table>
        )}
      </section>
      <section className="table-card" aria-label={ar.deliveries.backorders}>
        <h2>{ar.deliveries.backorders}</h2>
        {backorders.length === 0 ? (
          <p className="muted empty">{ar.deliveries.backordersNone}</p>
        ) : (
          <table>
            <thead>
              <tr>
                <th className="col-type">{ar.deliveries.order}</th>
                <th className="col-type">{ar.deliveries.date}</th>
                <th>{ar.deliveries.customer}</th>
                <th>{ar.deliveries.item}</th>
                <th className="col-type">{ar.deliveries.unit}</th>
                <th className="col-money">{ar.deliveries.ordered}</th>
                <th className="col-money">{ar.deliveries.delivered}</th>
                <th className="col-money">{ar.deliveries.remaining}</th>
              </tr>
            </thead>
            <tbody>
              {backorders.map((b, i) => (
                <tr key={`${b.orderNumber}-${b.itemId}-${i}`}>
                  <td>{b.orderNumber}</td>
                  <td className="muted">{b.date}</td>
                  <td>{b.customerName}</td>
                  <td>{b.nameAr}</td>
                  <td className="muted">{b.unitName}</td>
                  <td className="num">{formatQuantity(b.ordered)}</td>
                  <td className="num">{formatQuantity(b.delivered)}</td>
                  <td className="num">{formatQuantity(b.remaining)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>
    </>
  );
}
