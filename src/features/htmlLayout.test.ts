import { describe, expect, it } from "vite-plus/test";
import { describeLayout, documentHtml, readHtmlLayout, safeDocument } from "./htmlLayout";
import { mailPicture } from "./proposalImages";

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

function drawnPhoto() {
  const canvas = document.createElement("canvas");
  canvas.width = 600;
  canvas.height = 300;
  const pen = canvas.getContext("2d");
  if (!pen) throw new Error("canvas");
  pen.fillStyle = "#1030c0";
  pen.fillRect(0, 0, 600, 300);
  return canvas.toDataURL("image/png");
}

async function colorsOf(src: string) {
  const image = new Image();
  image.src = src;
  await image.decode();
  const canvas = document.createElement("canvas");
  canvas.width = image.naturalWidth;
  canvas.height = image.naturalHeight;
  const pen = canvas.getContext("2d");
  if (!pen) throw new Error("canvas");
  pen.drawImage(image, 0, 0);
  const { data } = pen.getImageData(0, 0, canvas.width, canvas.height);
  let [blue, white] = [0, 0];
  for (let index = 0; index < data.length; index += 4) {
    if (data[index] < 60 && data[index + 2] > 150) blue += 1;
    if (data[index] > 230 && data[index + 1] > 230) white += 1;
  }
  return { blue: (blue * 4) / data.length, white: (white * 4) / data.length };
}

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
    expect(html).not.toContain("#eef1f5");
    expect(html).toMatch(/<p align="center"[^>]*>Via Roma 1, Milano<\/p>$/);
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

  it("turns a dark page into a light email with readable text", async () => {
    const { html, page } = await convert(`<style>body{margin:0;background:#0b0b0d;color:#f2efe6}
      h1{color:#d9a441}.row{display:flex;gap:20px}.row>div{flex:1;background:#1a1a20;padding:16px;border-radius:12px}
      .offer{background:#d9a441;color:#1a1204;padding:24px;border-radius:12px;text-align:center;margin:0 20px}
      .cta{display:inline-block;background:#0b0b0d;color:#fff;padding:14px 28px;text-decoration:none}
      .white{display:inline-block;background:#fff;color:#111;padding:14px 28px}
      .end{color:#8d8a80}</style>
      <h1>Una serata d'arte</h1><p>Il programma è su <a href="https://example.org" style="color:#7fb4ff">questa pagina</a>.</p>
      <p><a class="white" href="https://example.org/a">Scopri</a></p>
      <div class="row"><div>Uno</div><div>Due</div></div>
      <div class="offer"><h2>Prenotate</h2><p>Gratis</p><a class="cta" href="https://example.org/p">Prenota</a></div>
      <p class="end">Associazione Esempio</p>`);
    expect(page).toContain("background:#0b0b0d;color:#f2efe6");
    expect(html).toMatch(/^<h1 style="color:#[0-9a-f]{6}/);
    expect(html).not.toMatch(/section style="background-color:#0b0b0d|#1a1a20|#f2efe6|#7fb4ff/);
    expect(html.match(/<div data-column style="background-color:#efefef/g)).toHaveLength(2);
    expect(html).toMatch(/<section style="background-color:#d9a441;[^>]*>.*Prenotate/);
    expect(html).toMatch(
      /href="https:\/\/example\.org\/p"[^>]*background-color:#0b0b0d;color:#ffffff/,
    );
    expect(html).toMatch(
      /href="https:\/\/example\.org\/a"[^>]*background-color:#181818;color:#ffffff/,
    );
    expect(html).toMatch(/<p style="color:#6[0-9a-f]{5}[^>]*>Associazione Esempio<\/p>$/);
  });

  it("keeps the colour of text on its own background inside a dark page", async () => {
    const { html } =
      await convert(`<body style="background:#0b0b0d;color:#fff"><p>Testo chiaro della pagina, abbastanza lungo.</p>
      <div style="color:#1a1204"><div style="background:#d9a441;margin:0 40px">Prenotate</div></div><p>Fine</p>`);
    expect(html).toMatch(/background-color:#d9a441[^>]*><p style="color:#1a1204/);
  });

  it("drops a coloured closing band but keeps coloured boxes", async () => {
    const { html } =
      await convert(`<style>body{margin:0}.box{background:#7c3aed;color:#fff;margin:0 20px;padding:20px}
      footer{background:#111827;color:#fff;padding:20px}</style><h1>Titolo dell'incontro</h1>
      <p>Un testo abbastanza lungo da occupare la parte principale di questa pagina.</p>
      <div class="box">Offerta</div><footer>Associazione Esempio</footer>`);
    expect(html).toMatch(/<section style="background-color:#7c3aed/);
    expect(html).not.toContain("#111827");
    expect(html).toMatch(/<p[^>]*>Associazione Esempio<\/p>$/);
  });

  it("keeps a title on its photo by drawing both in one picture", async () => {
    const photo = drawnPhoto();
    const { html, title } = await convert(`<style>body{margin:0}
      .hero{background:url("${photo}") center/cover;height:300px;color:#fff;display:flex;align-items:center;justify-content:center}
      .over{position:relative}.over h2{position:absolute;left:20px;top:20px;color:#fff;font-size:60px;margin:0}</style>
      <div class="hero"><h1 style="font-size:80px">FESTA</h1></div><p>Un testo normale sotto la foto.</p>
      <div class="over"><img src="${photo}" width="600" height="200" alt="Foto"><h2>MOSTRA</h2></div><p>Fine</p>`);
    const pictures = Array.from(
      new DOMParser().parseFromString(html, "text/html").querySelectorAll("img"),
    );
    expect(title).toBe("FESTA");
    expect(pictures.map((picture) => picture.alt)).toEqual(["FESTA", "MOSTRA"]);
    expect(html).not.toMatch(/<h1|<h2/);
    expect(html).toContain("Un testo normale sotto la foto.");
    for (const picture of pictures) {
      const { blue, white } = await colorsOf(picture.src);
      expect(blue).toBeGreaterThan(0.5);
      expect(white).toBeGreaterThan(0.01);
      expect(white).toBeLessThan(0.4);
    }
  });

  it("keeps the links of a photo with a title", async () => {
    const photo = drawnPhoto();
    const hero = (
      links: string,
    ) => `<body style="margin:0"><div style="background:url(${photo});height:300px;color:#fff">
      <h1>Festa</h1>${links}</div><p>Un testo normale sotto la foto, abbastanza lungo.</p>`;
    const link = (name: string) =>
      `<a href="https://example.org/${name}" style="background:#c8102e;color:#fff;padding:10px 20px">${name}</a>`;
    const one = await convert(hero(link("uno")));
    expect(one.html).toMatch(/<a href="https:\/\/example\.org\/uno"><img [^>]*alt="Festa – uno"/);
    const two = await convert(hero(link("uno") + link("due")));
    expect(two.html).toMatch(/^<img [^>]*><a data-button href="https:\/\/example\.org\/uno"/);
    expect(two.html).toContain('<a data-button href="https://example.org/due"');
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
  it("does not glue words split across lines", () => {
    const html = "<p>Un percorso per le classi. Ogni<br>gruppo realizza un'opera</p>";
    expect(describeLayout(html, "Titolo", "a.pdf").previewText).toContain("Ogni gruppo");
  });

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

describe("mailPicture", () => {
  it("turns a drawing that holds a photo into a light picture", async () => {
    const drawing = (inside: string) =>
      `data:image/svg+xml;base64,${btoa(`<svg xmlns="http://www.w3.org/2000/svg" width="300" height="100">${inside}</svg>`)}`;
    const photo = drawing('<rect width="300" height="100" fill="#123456"/><image href="" />');
    expect(await mailPicture(photo)).toMatch(/^data:image\/jpeg/);
    expect(await mailPicture(drawing('<circle r="40" fill="#c00"/>'))).toMatch(/^data:image\/png/);
  });
});
