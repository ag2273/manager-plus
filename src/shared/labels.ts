import { formatMoney } from "./money";
import type { DocLang } from "./receipt";

/** One label to print: an item's unit, its price and its barcode. */
export type Label = { name: string; unit: string; price: number; barcode: string };

/** Where labels go: one per label on a roll, or a grid on an A4 sticker sheet. */
export type LabelLayout =
  | { kind: "roll"; widthMm: number; heightMm: number }
  | { kind: "sheet"; columns: number; rows: number };

export const LABEL_SIZES: readonly { widthMm: number; heightMm: number }[] = [
  { widthMm: 38, heightMm: 25 },
  { widthMm: 50, heightMm: 30 },
  { widthMm: 40, heightMm: 30 },
  { widthMm: 58, heightMm: 40 },
];

export const DEFAULT_LABEL_LAYOUT: LabelLayout = { kind: "roll", widthMm: 38, heightMm: 25 };

/** The EAN-13 check digit of 12 digits. */
export function ean13CheckDigit(first12: string): number {
  let sum = 0;
  for (let i = 0; i < 12; i++) sum += Number(first12[i]) * (i % 2 === 0 ? 1 : 3);
  return (10 - (sum % 10)) % 10;
}

export function isEan13(code: string): boolean {
  return /^\d{13}$/.test(code) && ean13CheckDigit(code) === Number(code[12]);
}

const L = ["0001101", "0011001", "0010011", "0111101", "0100011", "0110001", "0101111", "0111011", "0110111", "0001011"];
const G = L.map((l) => [...l].map((b) => (b === "0" ? "1" : "0")).reverse().join(""));
const R = L.map((l) => [...l].map((b) => (b === "0" ? "1" : "0")).join(""));
const PARITY = ["LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL"];

/** The 95 modules of an EAN-13 symbol, "1" for a bar. */
export function ean13Modules(code: string): string {
  const parity = PARITY[Number(code[0])]!;
  let out = "101";
  for (let i = 1; i <= 6; i++) out += (parity[i - 1] === "L" ? L : G)[Number(code[i])];
  out += "01010";
  for (let i = 7; i <= 12; i++) out += R[Number(code[i])];
  return out + "101";
}

/** Code 128 patterns (bar, space widths) by symbol value; 106 is the stop. */
const C128 = [
  "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213",
  "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132",
  "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211",
  "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313",
  "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331",
  "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111",
  "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214",
  "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111",
  "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141",
  "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141",
  "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

/** The modules of a Code 128 symbol, set C for an even run of digits, else set B. */
export function code128Modules(text: string): string {
  const values: number[] = [];
  if (/^(\d\d)+$/.test(text)) {
    values.push(105);
    for (let i = 0; i < text.length; i += 2) values.push(Number(text.slice(i, i + 2)));
  } else {
    values.push(104);
    for (const ch of text) {
      const c = ch.charCodeAt(0);
      values.push(c >= 32 && c <= 127 ? c - 32 : 0);
    }
  }
  const check = values.reduce((sum, v, i) => sum + v * (i === 0 ? 1 : i), 0) % 103;
  values.push(check, 106);
  let out = "";
  for (const v of values) {
    const widths = C128[v]!;
    for (let i = 0; i < widths.length; i++) out += (i % 2 === 0 ? "1" : "0").repeat(Number(widths[i]));
  }
  return out;
}

/** The barcode as an SVG drawing that stretches to its box: EAN-13 when the code is one, else Code 128. */
export function barcodeSvg(code: string): string {
  const modules = isEan13(code) ? ean13Modules(code) : code128Modules(code);
  const quiet = 10;
  const width = modules.length + quiet * 2;
  let bars = "";
  for (let i = 0; i < modules.length; ) {
    if (modules[i] === "1") {
      let j = i;
      while (modules[j] === "1") j++;
      bars += `M${i + quiet} 0h${j - i}v1h-${j - i}z`;
      i = j;
    } else i++;
  }
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${width} 1" preserveAspectRatio="none"><path d="${bars}" fill="#000"/></svg>`;
}

function escape(text: string): string {
  return text.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function labelHtml(label: Label): string {
  return `<div class="label"><div class="name" dir="auto">${escape(label.name)}${label.unit ? ` <span class="unit">(${escape(label.unit)})</span>` : ""}</div>
<div class="bars">${barcodeSvg(label.barcode)}</div>
<div class="foot"><span class="code" dir="ltr">${escape(label.barcode)}</span><b class="price" dir="ltr">${escape(formatMoney(label.price))}</b></div></div>`;
}

/** The page that prints `labels`, one per roll label or in a grid on A4 sheets. */
export function labelsHtml(labels: Label[], layout: LabelLayout, lang: DocLang, fontCss = ""): string {
  const en = lang === "en";
  let page: string;
  let body: string;
  let size: string;
  if (layout.kind === "roll") {
    page = `@page { size: ${layout.widthMm}mm ${layout.heightMm}mm; margin: 0; }`;
    size = `.label { width: ${layout.widthMm}mm; height: ${layout.heightMm}mm; padding: 1.2mm 1.6mm; break-after: page; }
.label:last-child { break-after: auto; }`;
    body = labels.map(labelHtml).join("\n");
  } else {
    const perPage = layout.columns * layout.rows;
    page = "@page { size: A4; margin: 8mm; }";
    size = `.sheet { display: grid; grid-template-columns: repeat(${layout.columns}, 1fr); grid-auto-rows: calc((297mm - 16mm) / ${layout.rows} - 0.1mm); break-after: page; }
.sheet:last-child { break-after: auto; }
.label { padding: 2mm 3mm; border: 0.2mm dashed #ccc; }`;
    const sheets: string[] = [];
    for (let i = 0; i < labels.length; i += perPage) {
      sheets.push(`<div class="sheet">${labels.slice(i, i + perPage).map(labelHtml).join("\n")}</div>`);
    }
    body = sheets.join("\n");
  }
  return `<!doctype html>
<html lang="${en ? "en" : "ar"}" dir="${en ? "ltr" : "rtl"}"><head><meta charset="utf-8"><style>
${fontCss}
${page}
* { box-sizing: border-box; margin: 0; padding: 0; }
body { font-family: "IBM Plex Sans Arabic", Tahoma, "Segoe UI", sans-serif; color: #000; background: #fff; }
.label { display: flex; flex-direction: column; overflow: hidden; }
.name { font-size: 7.5pt; font-weight: 600; line-height: 1.2; max-height: 2.4em; overflow: hidden; }
.unit { font-weight: 400; }
.bars { flex: 1; min-height: 6mm; margin: 0.6mm 0; }
.bars svg { width: 100%; height: 100%; display: block; }
.foot { display: flex; justify-content: space-between; align-items: baseline; gap: 2mm; }
.code { font-size: 6pt; letter-spacing: 0.3pt; }
.price { font-size: 9pt; }
${size}
</style></head><body>
${body}
</body></html>`;
}
