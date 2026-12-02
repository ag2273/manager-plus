import { useEffect, useState, type FormEvent } from "react";
import { DEFAULT_LABEL_SETTINGS, type LabelSettings } from "../../../shared/api";
import type { Item } from "../../../shared/books/items";
import { LABEL_SIZES, type Label, type LabelLayout } from "../../../shared/labels";
import { business, errorText } from "../api";
import { ar, currentLanguage } from "../strings";

/** How many labels to print of an item's unit and of its pack. */
type Counts = { unit: string; pack: string };

const MAX = 999;

function count(text: string): number | null {
  const t = text.trim();
  if (t === "") return 0;
  if (!/^\d+$/.test(t)) return null;
  const n = Number(t);
  return n <= MAX ? n : null;
}

function sizeKey(layout: LabelLayout): string {
  if (layout.kind !== "roll") return "custom";
  const known = LABEL_SIZES.find((s) => s.widthMm === layout.widthMm && s.heightMm === layout.heightMm);
  return known ? `${known.widthMm}x${known.heightMm}` : "custom";
}

/**
 * Barcode labels for the items picked on the Items screen (#114): a count per unit and pack,
 * the paper and printer of this PC, then print. Items without a barcode get one on the way.
 */
export function LabelsPanel({ items, onClose, onPrinted }: { items: Item[]; onClose: () => void; onPrinted: () => void }) {
  const [counts, setCounts] = useState<Record<number, Counts>>(() =>
    Object.fromEntries(items.map((i) => [i.id, { unit: "1", pack: "0" }])),
  );
  const [settings, setSettings] = useState<LabelSettings>(DEFAULT_LABEL_SETTINGS);
  const [printers, setPrinters] = useState<string[]>([]);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [custom, setCustom] = useState(false);

  useEffect(() => {
    void window.api.preferences().then((p) => setSettings(p.labels ?? DEFAULT_LABEL_SETTINGS));
    void window.api.printers().then(setPrinters);
  }, []);

  const layout = settings.layout;
  const showCustom = layout.kind === "roll" && (custom || sizeKey(layout) === "custom");
  const setLayout = (next: LabelLayout) => setSettings({ ...settings, layout: next });
  const total = items.reduce((sum, i) => {
    const c = counts[i.id];
    return sum + (count(c?.unit ?? "") ?? 0) + (i.pack ? (count(c?.pack ?? "") ?? 0) : 0);
  }, 0);

  async function print(e: FormEvent) {
    e.preventDefault();
    setMessage(null);
    const wanted: { id: number; unit: number; pack: number }[] = [];
    for (const i of items) {
      const unit = count(counts[i.id]?.unit ?? "");
      const pack = i.pack ? count(counts[i.id]?.pack ?? "") : 0;
      if (unit === null || pack === null) return setMessage({ ok: false, text: ar.labels.badCount });
      if (unit + pack > 0) wanted.push({ id: i.id, unit, pack });
    }
    if (wanted.length === 0) return setMessage({ ok: false, text: ar.labels.nothing });
    const sizes = layout.kind === "roll" ? [layout.widthMm, layout.heightMm] : [layout.columns, layout.rows];
    if (sizes.some((n) => !Number.isFinite(n) || n <= 0 || n > 300)) return setMessage({ ok: false, text: ar.labels.badSize });
    setBusy(true);
    try {
      await window.api.setPreferences({ labels: settings });
      const found = await business.labelItems(wanted.map((w) => w.id));
      if (!found.ok) return setMessage({ ok: false, text: errorText(found)! });
      const english = currentLanguage() === "en";
      const labels: Label[] = [];
      found.value.forEach((item, n) => {
        const name = english && item.nameEn ? item.nameEn : item.nameAr;
        for (const unit of item.units) {
          const times = unit.kind === "base" ? wanted[n]!.unit : wanted[n]!.pack;
          const unitName = item.units.length > 1 ? unit.name : "";
          for (let k = 0; k < times; k++) labels.push({ name, unit: unitName, price: unit.price, barcode: unit.barcode });
        }
      });
      const printed = await window.api.printLabels(labels);
      setMessage(printed.ok ? { ok: true, text: ar.labels.sent(labels.length) } : { ok: false, text: errorText(printed)! });
      onPrinted();
    } finally {
      setBusy(false);
    }
  }

  return (
    <form className="card" onSubmit={print} aria-label={ar.labels.title}>
      <div className="row">
        <h2>{ar.labels.title}</h2>
        <button type="button" className="btn" onClick={onClose}>
          {ar.labels.close}
        </button>
      </div>
      <p className="muted small">{ar.labels.hint}</p>
      <table>
        <thead>
          <tr>
            <th>{ar.labels.item}</th>
            <th className="col-money">{ar.labels.piece}</th>
            <th className="col-money">{ar.labels.pack}</th>
          </tr>
        </thead>
        <tbody>
          {items.map((i) => (
            <tr key={i.id}>
              <td>
                <div className="stack">
                  <span className="strong">{i.nameAr}</span>
                  <span className="muted small" dir="ltr">
                    {i.barcode ?? ""}
                  </span>
                </div>
              </td>
              <td>
                <input
                  inputMode="numeric"
                  aria-label={`${ar.labels.piece}: ${i.nameAr} (${i.baseUnit})`}
                  value={counts[i.id]?.unit ?? ""}
                  onChange={(e) => setCounts({ ...counts, [i.id]: { ...counts[i.id]!, unit: e.target.value } })}
                />
              </td>
              <td>
                {i.pack ? (
                  <input
                    inputMode="numeric"
                    aria-label={`${ar.labels.pack}: ${i.nameAr} (${i.pack.name})`}
                    value={counts[i.id]?.pack ?? ""}
                    onChange={(e) => setCounts({ ...counts, [i.id]: { ...counts[i.id]!, pack: e.target.value } })}
                  />
                ) : (
                  <span className="muted">{ar.labels.noPack}</span>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <div className="row">
        <label className="field">
          {ar.labels.layout}
          <select
            value={layout.kind}
            onChange={(e) =>
              setLayout(e.target.value === "sheet" ? { kind: "sheet", columns: 3, rows: 8 } : DEFAULT_LABEL_SETTINGS.layout)
            }
          >
            <option value="roll">{ar.labels.layouts.roll}</option>
            <option value="sheet">{ar.labels.layouts.sheet}</option>
          </select>
        </label>
        {layout.kind === "roll" ? (
          <>
            <label className="field">
              {ar.labels.size}
              <select
                value={showCustom ? "custom" : sizeKey(layout)}
                onChange={(e) => {
                  const [w, h] = e.target.value.split("x").map(Number);
                  setCustom(!(w && h));
                  if (w && h) setLayout({ kind: "roll", widthMm: w, heightMm: h });
                }}
              >
                {LABEL_SIZES.map((s) => (
                  <option key={`${s.widthMm}x${s.heightMm}`} value={`${s.widthMm}x${s.heightMm}`}>
                    {s.widthMm} × {s.heightMm}
                  </option>
                ))}
                <option value="custom">{ar.labels.custom}</option>
              </select>
            </label>
            {showCustom && (
              <>
                <label className="field">
                  {ar.labels.width}
                  <input
                    inputMode="numeric"
                    value={String(layout.widthMm)}
                    onChange={(e) => setLayout({ ...layout, widthMm: Number(e.target.value) })}
                  />
                </label>
                <label className="field">
                  {ar.labels.height}
                  <input
                    inputMode="numeric"
                    value={String(layout.heightMm)}
                    onChange={(e) => setLayout({ ...layout, heightMm: Number(e.target.value) })}
                  />
                </label>
              </>
            )}
            <label className="field">
              {ar.labels.printer}
              <select value={settings.printer} onChange={(e) => setSettings({ ...settings, printer: e.target.value })}>
                <option value="">{ar.labels.askEachTime}</option>
                {printers.map((p) => (
                  <option key={p} value={p}>
                    {p}
                  </option>
                ))}
              </select>
            </label>
          </>
        ) : (
          <>
            <label className="field">
              {ar.labels.columns}
              <input
                inputMode="numeric"
                value={String(layout.columns)}
                onChange={(e) => setLayout({ ...layout, columns: Number(e.target.value) })}
              />
            </label>
            <label className="field">
              {ar.labels.rows}
              <input inputMode="numeric" value={String(layout.rows)} onChange={(e) => setLayout({ ...layout, rows: Number(e.target.value) })} />
            </label>
            <p className="muted small">{ar.labels.sheetDialog}</p>
          </>
        )}
      </div>
      {message && (
        <div role={message.ok ? "status" : "alert"} className={message.ok ? "ok" : "error"}>
          {message.text}
        </div>
      )}
      <div className="row">
        <span className="muted">{ar.labels.total(total)}</span>
        <button type="submit" className="btn btn-primary" disabled={busy}>
          {ar.labels.print}
        </button>
      </div>
    </form>
  );
}
