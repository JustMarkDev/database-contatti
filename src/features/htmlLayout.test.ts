import { describe, expect, it } from "vite-plus/test";
import { describeLayout, documentHtml, readHtmlLayout, safeDocument } from "./htmlLayout";

const PIXEL =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

export const PROPOSAL = `<!doctype html><html><head><title>Concerto di Natale</title><style>
body{margin:0;background:#eef1f5;font-family:Arial}
.card{width:600px;background:#ffffff}
h1{margin:0;font-size:30px;line-height:36px;color:#ffffff}
.cta{display:inline-block;background:#c8102e;color:#fff;padding:14px 28px;border-radius:8px;text-decoration:none;font-weight:bold}
.eyebrow{text-transform:uppercase;letter-spacing:2px;font-size:12px;color:#f4c95d}
.col{width:50%;padding:12px;vertical-align:top}
.note{border-left:4px solid #c8102e;background:#fdf3f4;padding:16px 20px;color:#5a1a24}
</style><script>window.bad=1</script></head><body>
<div style="display:none;max-height:0">Una serata di musica per tutta la comunità</div>
<table width="100%" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:24px 0">
<table class="card" cellpadding="0" cellspacing="0">
<tr><td style="background:#12305a;padding:32px 40px;text-align:center"><p class="eyebrow">Parrocchia San Marco</p><h1>Concerto di Natale</h1></td></tr>
<tr><td><img src="${PIXEL}" width="600" height="200" alt="Il coro" style="display:block"></td></tr>
<tr><td style="padding:32px 40px;font-size:16px;line-height:24px;color:#333333">
<p>Gentile <b>parroco</b>,<br>vi invitiamo il <a href="https://example.org/data">20 dicembre</a>.</p>
<ul><li>Ingresso <em>libero</em></li><li>Durata 90 minuti</li></ul>
<table width="100%"><tr><td class="col"><h3 style="color:#12305a;font-size:18px">Coro</h3><p>Trenta voci</p></td><td class="col"><h3 style="color:#12305a;font-size:18px">Organo</h3><p>Musiche di Bach</p></td></tr></table>
<div class="note">Prenotazione consigliata</div>
<p style="text-align:center"><a class="cta" href="https://example.org/prenota">Prenota ora</a></p>
</td></tr></table>
<p style="font-size:12px;color:#7a8594;text-align:center">Via Roma 1, Milano</p>
</td></tr></table></body></html>`;

const convert = async (html: string) => readHtmlLayout(documentHtml(safeDocument(html)));

describe("readHtmlLayout", () => {
  it("keeps the design of a table based proposal", async () => {
    const { html, title, previewText } = await convert(PROPOSAL);
    expect(title).toBe("Concerto di Natale");
    expect(previewText).toBe("Una serata di musica per tutta la comunità");
    expect(html).not.toContain("Una serata di musica");
    expect(html).toContain('<section style="background-color:#12305a;padding:');
    expect(html).toContain("PARROCCHIA SAN MARCO");
    expect(html).toMatch(/<h1 align="center" style="color:#ffffff;font-size:30px[^>]*>Concerto/);
    expect(html).toContain('alt="Il coro" width="100%"');
    expect(html).toContain(
      'Gentile <strong>parroco</strong>,<br>vi invitiamo il <a href="https://example.org/data">20 dicembre</a>.',
    );
    expect(html).toContain("<li>Ingresso <em>libero</em></li><li>Durata 90 minuti</li>");
    expect(html).toMatch(
      /<div data-columns="2"><div data-column><h3[^>]*>Coro<\/h3><p[^>]*>Trenta voci<\/p><\/div><div data-column>/,
    );
    expect(html).toMatch(/<section style="background-color:#fdf3f4;[^"]*border-left-width:4px/);
    expect(html).toMatch(
      /<a data-button href="https:\/\/example\.org\/prenota" align="center" style="background-color:#c8102e;color:#ffffff;border-radius:8px;padding:14px 28px;font-size:16px;font-weight:700">Prenota ora<\/a>/,
    );
    expect(html).toMatch(/<section style="background-color:#eef1f5[^>]*><p align="center"/);
    expect(html).not.toMatch(/<table|<td|class=|<script|<span|font-family/);
  });

  it("only uses the elements Nightmail accepts and never nests sections", async () => {
    const { html } = await convert(PROPOSAL);
    const parsed = new DOMParser().parseFromString(html, "text/html");
    const tags = new Set(Array.from(parsed.body.querySelectorAll("*")).map((node) => node.tagName));
    const allowed = "A BR DIV EM H1 H3 IMG LI P SECTION STRONG UL".split(" ");
    expect([...tags].filter((tag) => !allowed.includes(tag))).toEqual([]);
    expect(parsed.querySelector("section section, [data-column] section")).toBeNull();
    expect(parsed.querySelector("[data-column] [data-columns], p a[data-button]")).toBeNull();
  });

  it("reads modern CSS, keeps text readable and drops unsafe content", async () => {
    const { html } = await convert(`<style>.row{display:flex;gap:10px}.row>div{flex:1}
      .hero{background:linear-gradient(90deg,#102040,#405080);padding:20px;color:#fff}</style>
      <div class="hero"><h2>Titolo</h2></div>
      <div class="row"><div>Uno</div><div>Due</div><div>Tre</div></div>
      <p style="color:#fff">Bianco su bianco</p>
      <p><a href="javascript:alert(1)">Non cliccare</a></p>
      <img src="${PIXEL}" width="1" height="1"><hr>`);
    expect(html).toContain('<section style="background-color:#102040');
    expect(html).toContain('data-columns="3"');
    expect(html).toMatch(/<p style="font-size:16px">Bianco su bianco<\/p>/);
    expect(html).toMatch(/<p[^>]*>(<u>)?Non cliccare(<\/u>)?<\/p>/);
    expect(html).toContain("<hr>");
    expect(html).not.toMatch(/javascript|<img/);
  });

  it("keeps pictures inside zero-font wrappers and CSS background photos", async () => {
    const { html } =
      await convert(`<div style="font-size:0"><img src="${PIXEL}" width="120" height="80" alt="Foto"></div>
      <div style="width:300px;height:120px;background-image:url('${PIXEL}');background-size:cover" aria-label="Sfondo"></div>`);
    expect(html).toContain('alt="Foto"');
    expect(html).toContain('alt="Sfondo"');
    expect(html.match(/<img src="data:image\/png;base64,/g)?.length).toBeGreaterThanOrEqual(2);
  });

  it("keeps a picture given only with srcset", async () => {
    const { html } = await convert(
      `<img srcset="${PIXEL} 480w" width="120" height="80" alt="Srcset">`,
    );
    expect(html).toContain('alt="Srcset"');
    expect(html).toContain('<img src="data:image/png;base64,');
  });

  it("shows what scripts and animations would have revealed", async () => {
    const parsed = safeDocument(`<style>.reveal{opacity:0}</style>
      <div class="reveal"><h2>Laboratori</h2><img src="${PIXEL}" width="120" height="80" alt="Foto"></div>
      <div style="opacity:0;max-height:0px;overflow:hidden">Anteprima nascosta</div><script>go()</script>`);
    const { html, page } = await readHtmlLayout(documentHtml(parsed));
    expect(html).toContain("Laboratori");
    expect(html).toContain('alt="Foto"');
    expect(html).not.toContain("Anteprima nascosta");
    expect(page).toContain("opacity: 1 !important");
  });

  it("does not run scripts while reading the page", async () => {
    await readHtmlLayout("<script>parent.hacked=true</script><p onclick='x()'>Ciao</p>");
    expect((window as { hacked?: boolean }).hacked).toBeUndefined();
  });
});

describe("describeLayout", () => {
  it("proposes a subject and a preview without asking the AI", () => {
    const html = "<h1>Festa di <em>maggio</em></h1><p>Ciao</p><p>Vi aspettiamo tutti in piazza</p>";
    expect(describeLayout(html, "", "invito.docx")).toEqual({
      name: "invito",
      subject: "Festa di maggio",
      previewText: "Vi aspettiamo tutti in piazza",
    });
    expect(describeLayout("<p>Solo testo</p>", "Titolo", "a.html").subject).toBe("Titolo");
  });
});
