import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { crc32 } from "node:zlib";

function zip(entries) {
  const locals = [];
  const central = [];
  let offset = 0;
  for (const [name, content] of Object.entries(entries)) {
    const data = Buffer.from(content);
    const path = Buffer.from(name);
    const fields = Buffer.alloc(26);
    fields.writeUInt16LE(20, 0);
    fields.writeUInt32LE(crc32(data), 10);
    fields.writeUInt32LE(data.length, 14);
    fields.writeUInt32LE(data.length, 18);
    fields.writeUInt16LE(path.length, 22);
    const local = Buffer.concat([Buffer.from("PK\u0003\u0004"), fields, path, data]);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    central.push(Buffer.concat([Buffer.from("PK\u0001\u0002\u0014\u0000"), fields, tail, path]));
    locals.push(local);
    offset += local.length;
  }
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.write("PK\u0005\u0006", "latin1");
  end.writeUInt16LE(central.length, 8);
  end.writeUInt16LE(central.length, 10);
  end.writeUInt32LE(directory.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...locals, directory, end]);
}

const docx = (pictures) =>
  zip({
    "word/_rels/document.xml.rels": `<Relationships>${Object.keys(pictures)
      .map((name, index) => `<Relationship Id="r${index}" Type="image" Target="media/${name}"/>`)
      .join("")}</Relationships>`,
    "word/document.xml": `<w:document><w:body><w:p><w:r><w:t>Proposta per la scuola</w:t></w:r></w:p>${Object.keys(
      pictures,
    )
      .map(
        (_, index) =>
          `<w:p><w:r><w:drawing><wp:inline><wp:extent cx="3810000" cy="2540000"/><a:blip r:embed="r${index}"/></wp:inline></w:drawing></w:r></w:p>`,
      )
      .join("")}</w:body></w:document>`,
    ...Object.fromEntries(
      Object.entries(pictures).map(([name, bytes]) => [`word/media/${name}`, bytes]),
    ),
  });

const page = (body, head = "") =>
  `<!doctype html><html><head><meta charset="utf-8"><title>Proposta</title>${head}</head><body><h1>Proposta per la scuola</h1><p>Un percorso di laboratori per tutte le classi dell'istituto.</p>${body}</body></html>`;

export async function pictures(app) {
  const make = async (type, width, height, noise, quality) =>
    Buffer.from(
      await app.evaluate(
        async (...input) => {
          const [kind, w, h, grain, q] = input;
          const canvas = document.createElement("canvas");
          canvas.width = w;
          canvas.height = h;
          const pen = canvas.getContext("2d");
          const fill = pen.createLinearGradient(0, 0, w, h);
          fill.addColorStop(0, "#c0392b");
          fill.addColorStop(1, "#2980b9");
          pen.fillStyle = fill;
          pen.fillRect(0, 0, w, h);
          if (grain) {
            const tile = new ImageData(512, 512);
            for (let i = 0; i < tile.data.length; i += 1) {
              tile.data[i] = i % 4 === 3 ? 255 : Math.random() * 255;
            }
            for (let x = 0; x < w; x += 512) {
              for (let y = 0; y < h; y += 512) pen.putImageData(tile, x, y);
            }
          }
          const blob = await new Promise((resolve) => {
            canvas.toBlob(resolve, kind, q);
          });
          const reader = new FileReader();
          reader.readAsDataURL(blob);
          await new Promise((resolve) => {
            reader.onload = resolve;
          });
          return reader.result.split(",")[1];
        },
        type,
        width,
        height,
        noise,
        quality,
      ),
      "base64",
    );
  const [jpg, png, webp, phone, huge] = await Promise.all([
    make("image/jpeg", 900, 600, false, 0.9),
    make("image/png", 900, 600, false),
    make("image/webp", 900, 600, false, 0.9),
    make("image/jpeg", 3000, 2250, true, 0.75),
    make("image/jpeg", 5000, 3800, true, 0.85),
  ]);
  const bmp = Buffer.alloc(54 + 64 * 64 * 3, 0x50);
  bmp.fill(0, 0, 54);
  bmp.write("BM", "latin1");
  bmp.writeUInt32LE(bmp.length, 2);
  bmp.writeUInt32LE(54, 10);
  bmp.writeUInt32LE(40, 14);
  bmp.writeInt32LE(64, 18);
  bmp.writeInt32LE(64, 22);
  bmp.writeUInt16LE(1, 26);
  bmp.writeUInt16LE(24, 28);
  const svg = Buffer.from(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 200"><rect width="300" height="200" fill="#16a085"/></svg>',
  );
  await app.evaluate(
    async (source) => {
      document.body.innerHTML = `<h1>Proposta per la scuola</h1><p>Un percorso di laboratori per tutte le classi.</p><img width="450" src="${source}">`;
      await document.querySelector("img").decode();
    },
    `data:image/jpeg;base64,${jpg.toString("base64")}`,
  );
  const printed = await app.send("Page.printToPDF", { printBackground: true });
  return { jpg, png, webp, phone, huge, bmp, svg, pdf: Buffer.from(printed.data, "base64") };
}

export function cases(root, art, remote) {
  const data = (type, bytes) => `data:${type};base64,${bytes.toString("base64")}`;
  const pixel = "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
  const phones = Object.fromEntries(
    Array.from({ length: 9 }, (_, index) => [
      `img/foto-${index}.jpg`,
      Buffer.concat([art.phone, Buffer.from([index])]),
    ]),
  );
  const list = {
    relativo: [1, page('<img src="img/foto.jpg">'), { "img/foto.jpg": art.jpg }],
    "senza-virgolette": [1, page("<img src=img/foto.jpg alt=Foto>"), { "img/foto.jpg": art.jpg }],
    "maggiore-in-alt": [
      1,
      page('<img alt="prima > dopo" src="img/foto.jpg">'),
      { "img/foto.jpg": art.jpg },
    ],
    "barre-windows": [1, page('<img src="img\\foto.jpg">'), { "img/foto.jpg": art.jpg }],
    "accenti-entita": [
      1,
      page('<img src="citt&agrave; d&#39;arte.jpg">'),
      { "città d'arte.jpg": art.jpg },
    ],
    "accenti-da-mac": [
      1,
      page(`<img src="${"città".normalize("NFC")}.jpg">`),
      { [`${"città".normalize("NFD")}.jpg`]: art.jpg },
    ],
    "cancelletto-nel-nome": [1, page('<img src="foto #1.jpg">'), { "foto #1.jpg": art.jpg }],
    "cartella-accanto": [
      1,
      page('<img src="../img/foto.jpg">'),
      { "../img/foto.jpg": art.jpg },
      "html/proposta.html",
    ],
    "percorso-dal-sito": [
      1,
      page('<img src="/assets/img/foto.jpg">'),
      { "assets/img/foto.jpg": art.jpg },
    ],
    "percorso-altro-pc": [
      2,
      page(
        '<img src="file:///C:/Users/altro/Desktop/Proposta/img/foto.jpg"><img src="D:\\Lavoro\\logo.png">',
      ),
      { "img/foto.jpg": art.jpg, "logo.png": art.png },
    ],
    "cartella-rinominata": [
      1,
      page('<img src="Proposta_files/foto.jpg">'),
      { "Proposta (1)_files/foto.jpg": art.jpg },
      "Proposta (1).html",
    ],
    "css-in-sottocartella": [
      1,
      page('<div class="hero"></div>', '<link rel="stylesheet" href="css/stile.css">'),
      {
        "css/stile.css": ".hero{height:300px;background:url(../img/foto.jpg) center/cover}",
        "img/foto.jpg": art.jpg,
      },
    ],
    "caricamento-pigro": [
      2,
      page(
        `<img src="${pixel}" data-src="img/foto.jpg" loading="lazy"><img data-original="img/logo.png">`,
      ),
      { "img/foto.jpg": art.jpg, "img/logo.png": art.png },
    ],
    "animazioni-senza-script": [
      2,
      page(
        '<section class="reveal"><h2>Laboratori</h2><img src="foto.jpg"></section><section class="reveal"><img src="logo.png"></section><script>document.querySelectorAll(".reveal").forEach((e)=>e.classList.add("on"))</script>',
        "<style>.reveal{opacity:0;transform:translateY(20px);transition:opacity 1s}.reveal.on{opacity:1}</style>",
      ),
      { "foto.jpg": art.jpg, "logo.png": art.png },
    ],
    "formati-diversi": [
      4,
      page('<img src="a.webp"><img src="b.bmp"><img src="c.svg" width="300"><img src="d.jfif">'),
      { "a.webp": art.webp, "b.bmp": art.bmp, "c.svg": art.svg, "d.jfif": art.jpg },
    ],
    "svg-incorporato": [
      2,
      page(
        `<img width="300" src="${data("image/svg+xml", art.svg)}"><img width="300" src="data:image/svg+xml,${encodeURIComponent(art.svg.toString())}">`,
      ),
      {},
    ],
    "picture-webp": [
      1,
      page('<picture><source srcset="foto.webp" type="image/webp"><img src="foto.jpg"></picture>'),
      { "foto.jpg": art.jpg, "foto.webp": art.webp },
    ],
    "word-htm": [
      1,
      page(
        '<p class=MsoNormal><!--[if gte vml 1]><v:shape><v:imagedata src="Proposta_file/image001.png"/></v:shape><![endif]--><![if !vml]><img width=300 height=200\nsrc="Proposta_file/image002.jpg" v:shapes="Immagine_1"><![endif]></p>',
      ),
      { "Proposta_file/image001.png": art.png, "Proposta_file/image002.jpg": art.jpg },
      "Proposta.htm",
    ],
    "foto-enorme": [1, page('<img src="foto.jpg">'), { "foto.jpg": art.huge }],
    "molte-foto-telefono": [
      9,
      page(
        Object.keys(phones)
          .map((name) => `<p>Foto</p><img src="${name}">`)
          .join(""),
      ),
      phones,
    ],
    "da-internet": [1, page(`<img src="${remote}/foto/foto.jpg">`), {}],
    incorporata: [1, page(`<img src="${data("image/jpg", art.jpg)}">`), {}],
    word: [2, docx({ "a.jpg": art.jpg, "b.png": art.png }), {}, "proposta.docx"],
    pdf: [1, art.pdf, {}, "proposta.pdf"],
    "word-foto-enorme": [1, docx({ "a.jpg": art.huge }), {}, "proposta.docx"],
  };
  return Object.entries(list).map(([name, [expected, content, files, file = "proposta.html"]]) => {
    const path = join(root, name, file);
    const folder = name === "cartella-accanto" ? join(root, name) : null;
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, content);
    for (const [relative, bytes] of Object.entries(files)) {
      const target = join(dirname(path), relative);
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, bytes);
    }
    return { name, expected, path, folder };
  });
}
