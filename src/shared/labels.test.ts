import { describe, expect, it } from "vitest";
import { barcodeSvg, code128Modules, ean13CheckDigit, ean13Modules, isEan13, labelsHtml } from "./labels";

describe("EAN-13", () => {
  it("works out the check digit", () => {
    expect(ean13CheckDigit("400638133393")).toBe(1);
    expect(ean13CheckDigit("200000000001")).toBe(5);
    expect(isEan13("4006381333931")).toBe(true);
    expect(isEan13("4006381333932")).toBe(false);
  });

  it("draws 95 modules with the guard bars and the standard digit patterns", () => {
    const m = ean13Modules("4006381333931");
    expect(m).toHaveLength(95);
    expect(m.slice(0, 3)).toBe("101");
    expect(m.slice(45, 50)).toBe("01010");
    expect(m.slice(92)).toBe("101");
    // First digit 4 sets parity L G L L G G: the second digit, 0, is in set L; the third, 0, in set G.
    expect(m.slice(3, 10)).toBe("0001101");
    expect(m.slice(10, 17)).toBe("0100111");
    // The right half is set R: the last digit, 1, is 1100110.
    expect(m.slice(85, 92)).toBe("1100110");
  });
});

describe("Code 128", () => {
  it("uses set C for an even run of digits, with its check symbol and stop", () => {
    // Start C (105) + 16 + 22 + 10 + 00 + 00 + 00 + 03 + 2, check, stop: 11 modules each, the stop 13.
    const m = code128Modules("16221000000032");
    expect(m).toHaveLength(11 * 9 + 13);
    expect(m.slice(0, 11)).toBe("11010011100");
    expect(m.slice(-13)).toBe("1100011101011");
  });

  it("uses set B for other text", () => {
    const m = code128Modules("A-1");
    expect(m).toHaveLength(11 * 5 + 13);
    expect(m.slice(0, 11)).toBe("11010010000");
  });
});

describe("label pages", () => {
  const labels = [
    { name: "منظف أطباق", unit: "قطعة", price: 5_700, barcode: "6221000000035" },
    { name: "منظف أطباق", unit: "كرتونة", price: 120_000, barcode: "16221000000032" },
  ];

  it("sizes the page to the roll label and breaks after each", () => {
    const html = labelsHtml(labels, { kind: "roll", widthMm: 38, heightMm: 25 }, "ar");
    expect(html).toContain("@page { size: 38mm 25mm; margin: 0; }");
    expect(html.match(/class="label"/g)).toHaveLength(2);
    expect(html).toContain("57.00");
    expect(html).toContain("1,200.00");
    expect(html).toContain('dir="rtl"');
  });

  it("fills A4 sheets in a grid, a new sheet when one is full", () => {
    const many = Array.from({ length: 5 }, () => labels[0]!);
    const html = labelsHtml(many, { kind: "sheet", columns: 2, rows: 2 }, "en");
    expect(html).toContain("size: A4");
    expect(html.match(/class="sheet"/g)).toHaveLength(2);
    expect(html.match(/class="label"/g)).toHaveLength(5);
  });

  it("escapes item names", () => {
    const html = labelsHtml([{ ...labels[0]!, name: "<b>" }], { kind: "roll", widthMm: 38, heightMm: 25 }, "ar");
    expect(html).not.toContain("<b>&");
    expect(html).toContain("&#60;b&#62;");
  });

  it("draws bars as one SVG path", () => {
    expect(barcodeSvg("4006381333931")).toMatch(/^<svg[^>]*viewBox="0 0 115 1"/);
  });
});
