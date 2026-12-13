import { gen, property } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/vitest";
import { describe, expect, it } from "vite-plus/test";
import { cleanPastedHtml, needsRichMessage } from "./pasteHtml";

const GOOGLE_DOCS = `<meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1"><p dir="ltr" style="line-height:1.38"><span style="font-size:20pt;font-family:Arial;font-weight:700">Concerto di Natale</span></p><p dir="ltr"><span style="font-family:Arial;font-weight:400">Vi aspettiamo il </span><span style="font-weight:700">20 dicembre</span><span style="font-style:italic"> in parrocchia</span></p><p dir="ltr"><span style="border:none;display:inline-block"><img src="https://lh7-rt.googleusercontent.com/docsz/AD_4?key=a&amp;b=c" width="602" height="339" style="margin-left:0px"></span></p><ul><li dir="ltr"><p dir="ltr"><span>Ingresso libero</span></p></li></ul><p><a href="https://example.org/biglietti"><span style="color:#1155cc;text-decoration:underline">Prenota</span></a></p><p><a href="javascript:alert(1)">x</a></p><script>alert(1)</script></b>`;

describe("cleanPastedHtml", () => {
  it("keeps Google Docs images, emphasis, lists and links", () => {
    const html = cleanPastedHtml(GOOGLE_DOCS);
    expect(html).toContain("<strong>Concerto di Natale</strong>");
    expect(html).toContain("<strong>20 dicembre</strong>");
    expect(html).toContain("<em> in parrocchia</em>");
    expect(html).toContain(
      '<img src="https://lh7-rt.googleusercontent.com/docsz/AD_4?key=a&amp;b=c" alt="">',
    );
    expect(html).toContain("<ul><li><p>Ingresso libero</p></li></ul>");
    expect(html).toContain('<a href="https://example.org/biglietti"><u>Prenota</u></a>');
    expect(html).not.toMatch(/style=|font-family|script|javascript|docs-internal/);
  });

  it("keeps pasted image data and drops unsafe sources", () => {
    expect(cleanPastedHtml('<img src="data:image/png;base64,AAAA" alt="logo">')).toBe(
      '<img src="data:image/png;base64,AAAA" alt="logo">',
    );
    expect(cleanPastedHtml('<img src="file:///Users/x.png"><img src="data:text/html,x">')).toBe("");
  });

  it("asks for the rich message only when the paste has structure", () => {
    expect(needsRichMessage("Due righe", "Due righe")).toBe(false);
    expect(needsRichMessage("foto", '<p>foto</p><img src="data:image/png;base64,A">')).toBe(true);
    expect(needsRichMessage("x".repeat(300), "x")).toBe(true);
  });
});

const word = gen.constantFrom("ciao", "<b>", "a & b", '"q"', "<script>", "é", " ");

propTest(
  "plain text survives cleaning without becoming markup",
  property(gen.array(word, { maxLength: 8 }), (words) => {
    const text = words.join("");
    const source = document.createElement("p");
    source.textContent = text;
    const doc = new DOMParser().parseFromString(cleanPastedHtml(source.outerHTML), "text/html");
    expect(doc.body.querySelector("script, b")).toBeNull();
    expect(doc.body.textContent?.replace(/\s+/g, " ").trim()).toBe(
      text.replace(/\s+/g, " ").trim(),
    );
  }),
);
