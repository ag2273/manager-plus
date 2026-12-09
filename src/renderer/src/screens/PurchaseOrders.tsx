import { useCallback, useEffect, useState } from "react";
import type { PurchaseOrder } from "../../../shared/books/purchase-orders";
import { formatMoney } from "../../../shared/money";
import { formatQuantity } from "../../../shared/quantity";
import { formatRate } from "../../../shared/rate";
import { business, errorText } from "../api";
import { ar } from "../strings";
import { useA4 } from "./Parties";
import { ReceiptForm } from "./GoodsReceipts";

/** An order that still expects goods. */
const receivable = (o: PurchaseOrder) => o.status === "open" || o.status === "partly_received";

/** Purchase orders, newest first: their lines, A4 print, receiving goods, and edit or cancel while open. */
export function OrderList({ canOrder, canReceive, onEdit }: { canOrder: boolean; canReceive: boolean; onEdit: (o: PurchaseOrder) => void }) {
  const [orders, setOrders] = useState<PurchaseOrder[]>([]);
  const [open, setOpen] = useState<{ id: number; view: "lines" | "receive" } | null>(null);
  const [confirming, setConfirming] = useState<number | null>(null);
  const [note, setNote] = useState<{ ok: boolean; text: string } | null>(null);
  const { send, message } = useA4();

  const reload = useCallback(async () => {
    const r = await business.purchaseOrders();
    if (r.ok) setOrders(r.value);
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const cancel = async (number: number) => {
    setConfirming(null);
    const r = await business.cancelPurchaseOrder(number);
    setNote(r.ok ? { ok: true, text: ar.purchaseOrders.cancelled(number) } : { ok: false, text: errorText(r) ?? "" });
    await reload();
  };
  const toggle = (id: number, view: "lines" | "receive") => setOpen(open?.id === id && open.view === view ? null : { id, view });

  const shown = note ?? message;
  return (
    <section className="table-card" aria-label={ar.purchases.tabs.orders}>
      {shown && (
        <div role={shown.ok ? "status" : "alert"} className={shown.ok ? "ok" : "error"}>
          {shown.text}
        </div>
      )}
      {orders.length === 0 ? (
        <p className="muted empty">{ar.purchaseOrders.none}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th className="col-type">{ar.purchaseOrders.number}</th>
              <th className="col-type">{ar.purchases.date}</th>
              <th>{ar.purchases.supplier}</th>
              <th className="col-type">{ar.purchaseOrders.reference}</th>
              <th className="col-money">{ar.purchases.totalWithVat}</th>
              <th className="col-type">{ar.purchaseOrders.status}</th>
              <th className="col-actions" />
            </tr>
          </thead>
          <tbody>
            {orders.map((o) => [
              <tr key={o.id}>
                <td>{o.number}</td>
                <td className="muted">{o.date}</td>
                <td>{o.supplierName}</td>
                <td className="muted" dir="auto">
                  {o.reference}
                </td>
                <td className="num">
                  {o.currency !== "EGP" && `${o.currency} `}
                  {formatMoney(o.total)}
                  {o.currency !== "EGP" && <div className="muted small">@ {formatRate(o.rate)}</div>}
                </td>
                <td>
                  <span className={`chip${o.status === "cancelled" || o.status === "closed" ? " chip-warn" : ""}`}>{ar.purchaseOrders.statuses[o.status]}</span>
                </td>
                <td>
                  <div className="actions">
                    <button type="button" className="btn btn-small" aria-expanded={open?.id === o.id && open.view === "lines"} onClick={() => toggle(o.id, "lines")}>
                      {ar.purchaseOrders.details}
                    </button>
                    {canReceive && receivable(o) && (
                      <button type="button" className="btn btn-small btn-primary" aria-expanded={open?.id === o.id && open.view === "receive"} onClick={() => toggle(o.id, "receive")}>
                        {ar.purchaseOrders.receive}
                      </button>
                    )}
                    <button type="button" className="btn btn-small" onClick={() => void send({ kind: "purchaseOrder", number: o.number, output: "print" })}>
                      {ar.parties.print}
                    </button>
                    <button type="button" className="btn btn-small" onClick={() => void send({ kind: "purchaseOrder", number: o.number, output: "pdf" })}>
                      {ar.parties.pdf}
                    </button>
                    {canOrder && receivable(o) && (
                      <>
                        {o.status === "open" && (
                          <button type="button" className="btn btn-small" onClick={() => onEdit(o)}>
                            {ar.purchaseOrders.edit}
                          </button>
                        )}
                        {confirming === o.number ? (
                          <>
                            <button type="button" className="btn btn-small btn-danger" onClick={() => void cancel(o.number)}>
                              {ar.purchaseOrders.confirmCancel}
                            </button>
                            <button type="button" className="btn btn-small" onClick={() => setConfirming(null)}>
                              {ar.purchaseOrders.keep}
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className="btn btn-small"
                            title={o.status === "partly_received" ? ar.purchaseOrders.closeHint : undefined}
                            onClick={() => setConfirming(o.number)}
                          >
                            {o.status === "partly_received" ? ar.purchaseOrders.close : ar.purchaseOrders.cancel}
                          </button>
                        )}
                      </>
                    )}
                  </div>
                </td>
              </tr>,
              open?.id === o.id && (
                <tr key={`${o.id}-${open.view}`}>
                  <td colSpan={7}>
                    {open.view === "lines" ? (
                      <OrderLines order={o} />
                    ) : (
                      <ReceiptForm
                        order={o}
                        onSaved={async (number) => {
                          setOpen(null);
                          setNote({ ok: true, text: ar.goodsReceipts.saved(number) });
                          await reload();
                        }}
                      />
                    )}
                  </td>
                </tr>
              ),
            ])}
          </tbody>
        </table>
      )}
    </section>
  );
}

function OrderLines({ order }: { order: PurchaseOrder }) {
  return (
    <>
      <table className="lines" aria-label={ar.purchaseOrders.details}>
        <thead>
          <tr>
            <th>{ar.purchases.item}</th>
            <th className="col-type">{ar.purchases.unit}</th>
            <th className="col-money">{ar.purchases.quantity}</th>
            <th className="col-money">{ar.purchases.unitPrice}</th>
            <th className="col-money">{ar.purchases.net}</th>
            <th className="col-money">{ar.purchases.vat}</th>
            <th className="col-money">{ar.purchaseOrders.received}</th>
          </tr>
        </thead>
        <tbody>
          {order.lines.map((l) => (
            <tr key={l.lineId}>
              <td>{l.nameAr}</td>
              <td className="muted">{l.unitName}</td>
              <td className="num">{formatQuantity(l.quantity)}</td>
              <td className="num">{formatMoney(l.unitPrice)}</td>
              <td className="num">{formatMoney(l.net)}</td>
              <td className="num">{formatMoney(l.vat)}</td>
              <td className="num muted">{l.received > 0 && formatQuantity(l.received)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {order.notes && <p className="muted small">{order.notes}</p>}
    </>
  );
}
