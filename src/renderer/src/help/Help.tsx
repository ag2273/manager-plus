import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { help, searchHelp, type HelpField, type HelpHit, type HelpScreen } from "./index";
import type { Guide } from "./types";

/**
 * A "?" beside a field: what to enter there and why (#97, note 11, level 1). Hovering or focusing it
 * shows the note as a tooltip; clicking it (or Enter/Space) pins it until a click outside, Esc, or
 * another click. The note floats over the screen (fixed position, rendered on <body>) so opening it
 * never moves the form. The "?" sits inside the field's label, so it is a span acting as a button:
 * a real button would become the label's control, and clicking the label's text would open the help
 * instead of focusing the field.
 */
export function FieldHelp({ field }: { field: HelpField }) {
  const h = help();
  const [pinned, setPinned] = useState(false);
  const [hover, setHover] = useState(false);
  const open = pinned || hover;
  const id = useId();
  const dot = useRef<HTMLSpanElement>(null);
  const note = useRef<HTMLSpanElement>(null);
  const [pos, setPos] = useState<{ top: number; left: number; above: boolean } | null>(null);

  const toggle = (e: React.SyntheticEvent) => {
    e.preventDefault();
    e.stopPropagation();
    setPinned(!pinned);
  };

  // Place the note under the "?" (above it when there is no room below), kept inside the window.
  const place = useCallback(() => {
    const d = dot.current?.getBoundingClientRect();
    const n = note.current?.getBoundingClientRect();
    if (!d || !n) return;
    const gap = 6;
    const margin = 8;
    const vw = document.documentElement.clientWidth;
    const vh = document.documentElement.clientHeight;
    const above = d.bottom + gap + n.height > vh - margin && d.top - gap - n.height >= margin;
    const top = above ? d.top - gap - n.height : d.bottom + gap;
    const centre = d.left + d.width / 2 - n.width / 2;
    const left = Math.min(Math.max(centre, margin), vw - n.width - margin);
    setPos({ top, left, above });
  }, []);

  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    place();
    window.addEventListener("resize", place);
    window.addEventListener("scroll", place, true);
    return () => {
      window.removeEventListener("resize", place);
      window.removeEventListener("scroll", place, true);
    };
  }, [open, place]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setPinned(false);
        setHover(false);
      }
    };
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node;
      if (dot.current?.contains(t) || note.current?.contains(t)) return;
      setPinned(false);
    };
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onDown);
    return () => {
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onDown);
    };
  }, [open]);

  return (
    <>
      <span
        ref={dot}
        role="button"
        tabIndex={0}
        className="help-dot"
        aria-label={h.fieldHelp(h.fieldNames[field])}
        aria-expanded={pinned}
        aria-describedby={open ? id : undefined}
        onClick={toggle}
        onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && toggle(e)}
        onMouseEnter={() => setHover(true)}
        onMouseLeave={() => setHover(false)}
        onFocus={() => setHover(true)}
        onBlur={() => setHover(false)}
      >
        ?
      </span>
      {open &&
        createPortal(
          <span
            ref={note}
            id={id}
            role="tooltip"
            className="help-note"
            data-above={pos?.above || undefined}
            style={pos ? { top: pos.top, left: pos.left } : { top: 0, left: 0, visibility: "hidden" }}
            onMouseEnter={() => setHover(true)}
            onMouseLeave={() => setHover(false)}
          >
            {h.fields[field]}
          </span>,
          document.body,
        )}
    </>
  );
}

function GuideSteps({ guide, onGo }: { guide: Guide; onGo?: (screen: HelpScreen) => void }) {
  const h = help();
  return (
    <ol className="help-steps">
      {guide.steps.map((s, i) => (
        <li key={i}>
          {s.text}
          {s.screen && onGo && (
            <>
              {" "}
              <button type="button" className="link" onClick={() => onGo(s.screen!)}>
                {h.goTo}: {h.screens[s.screen].title}
              </button>
            </>
          )}
        </li>
      ))}
    </ol>
  );
}

/** What a screen is for and how to use it, with the guides that pass through it (level 2). */
export function ScreenHelpPanel({ screen, onClose, onManual }: { screen: HelpScreen; onClose: () => void; onManual: () => void }) {
  const h = help();
  const s = h.screens[screen];
  const [guide, setGuide] = useState<string | null>(null);
  return (
    <aside className="card help-panel" aria-labelledby="screen-help-title">
      <div className="row">
        <h2 id="screen-help-title">{s.title}</h2>
        <button type="button" className="btn btn-small" onClick={onClose}>
          {h.close}
        </button>
      </div>
      <p>{s.purpose}</p>
      <ul className="help-points">
        {s.points.map((p) => (
          <li key={p}>{p}</li>
        ))}
      </ul>
      {s.guides.length > 0 && (
        <>
          <h3>{h.sections.guides}</h3>
          {s.guides.map((id) => {
            const g = h.guides.find((x) => x.id === id)!;
            return (
              <div key={id}>
                <button type="button" className="link" aria-expanded={guide === id} onClick={() => setGuide(guide === id ? null : id)}>
                  {g.title}
                </button>
                {guide === id && <GuideSteps guide={g} />}
              </div>
            );
          })}
        </>
      )}
      <button type="button" className="link" onClick={onManual}>
        {h.openManual}
      </button>
    </aside>
  );
}

type Open = Pick<HelpHit, "kind" | "id">;
type Section = "guides" | "screens" | "concepts" | "fields";

function Article({ open, onGo }: { open: Open; onGo: (screen: HelpScreen) => void }) {
  const h = help();
  if (open.kind === "screen") {
    const s = h.screens[open.id as HelpScreen];
    return (
      <article aria-labelledby="help-article">
        <h2 id="help-article">{s.title}</h2>
        <p>{s.purpose}</p>
        <ul className="help-points">
          {s.points.map((p) => (
            <li key={p}>{p}</li>
          ))}
        </ul>
        <button type="button" className="btn" onClick={() => onGo(open.id as HelpScreen)}>
          {h.goTo}
        </button>
      </article>
    );
  }
  if (open.kind === "guide") {
    const g = h.guides.find((x) => x.id === open.id)!;
    return (
      <article aria-labelledby="help-article">
        <h2 id="help-article">{g.title}</h2>
        <p className="muted">{g.summary}</p>
        <GuideSteps guide={g} onGo={onGo} />
      </article>
    );
  }
  if (open.kind === "concept") {
    const c = h.concepts.find((x) => x.id === open.id)!;
    return (
      <article aria-labelledby="help-article">
        <h2 id="help-article">{c.title}</h2>
        {c.paragraphs.map((p) => (
          <p key={p}>{p}</p>
        ))}
      </article>
    );
  }
  const f = open.id as HelpField;
  return (
    <article aria-labelledby="help-article">
      <h2 id="help-article">{h.fieldNames[f]}</h2>
      <p>{h.fields[f]}</p>
    </article>
  );
}

/** The whole help in one place, browsed or searched, without the internet (all four levels). */
export function HelpManual({ onGo }: { onGo: (screen: HelpScreen) => void }) {
  const h = help();
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState<Open | null>(null);
  const hits = useMemo(() => searchHelp(h, query), [h, query]);
  // Each part of the contents folds, so a long part never pushes the others (or the article) out of sight.
  const [shown, setShown] = useState<Record<Section, boolean>>({ guides: true, screens: false, concepts: false, fields: false });
  const article = useRef<HTMLElement>(null);

  const choose = (o: Open) => {
    setOpen(o);
    // The contents and the article both stay in view (sticky); bring the article's top back if the page was scrolled past it.
    const top = article.current?.getBoundingClientRect().top;
    if (top !== undefined && top < 0) article.current?.scrollIntoView({ block: "start" });
  };

  const section = (key: Section, items: React.ReactNode[]) => (
    <div className="help-toc-part">
      <h3>
        <button type="button" className="help-toc-toggle" aria-expanded={shown[key]} onClick={() => setShown({ ...shown, [key]: !shown[key] })}>
          <span aria-hidden="true" className="help-toc-chevron">
            ›
          </span>
          {h.sections[key]}
          <span className="muted"> ({items.length})</span>
        </button>
      </h3>
      {shown[key] && <ul>{items}</ul>}
    </div>
  );

  const link = (o: Open, title: string) => (
    <li key={`${o.kind}-${o.id}`}>
      <button type="button" className="link" aria-current={open?.kind === o.kind && open.id === o.id ? "true" : undefined} onClick={() => choose(o)}>
        {title}
      </button>
    </li>
  );

  return (
    <>
      <header className="screen-head">
        <div>
          <h1>{h.manualTitle}</h1>
          <span className="muted">{h.manualIntro}</span>
        </div>
      </header>
      <div className="row">
        <label className="field">
          {h.searchLabel}
          <input type="search" placeholder={h.searchHint} value={query} onChange={(e) => setQuery(e.target.value)} />
        </label>
      </div>
      <div className="help-manual">
        <nav className="card help-toc" aria-label={h.manualTitle}>
          {query.trim() !== "" ? (
            hits.length === 0 ? (
              <p className="muted">{h.noResults}</p>
            ) : (
              <ul>{hits.map((x) => link(x, x.title))}</ul>
            )
          ) : (
            <>
              {section("guides", h.guides.map((g) => link({ kind: "guide", id: g.id }, g.title)))}
              {section("screens", (Object.keys(h.screens) as HelpScreen[]).map((id) => link({ kind: "screen", id }, h.screens[id].title)))}
              {section("concepts", h.concepts.map((c) => link({ kind: "concept", id: c.id }, c.title)))}
              {section("fields", (Object.keys(h.fields) as HelpField[]).map((id) => link({ kind: "field", id }, h.fieldNames[id])))}
            </>
          )}
        </nav>
        <section ref={article} className="card help-article">{open ? <Article open={open} onGo={onGo} /> : <p className="muted">{h.manualIntro}</p>}</section>
      </div>
    </>
  );
}
