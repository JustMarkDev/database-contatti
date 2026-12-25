import { safeDocument } from "./htmlLayout";
import type { ProposalFile } from "../types";

const MAIL_PICTURE = /^data:image\/(png|jpe?g|gif);base64,/i;
const LIGHT_CHARS = 1_400_000;
const GIF_CHARS = 11_000_000;
const MAX_WIDTH = 1200;
const MAX_HEIGHT = 4000;
const CSS_URL = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]+))\s*\)/gi;
const REMOTE = /^(https?:)?\/\//i;
const ROOTED = /^([a-z][a-z\d+.-]*:|[\\/#])/i;
const TOGETHER = 4;

export type ProposalReader = {
  file: (reference: string) => Promise<ProposalFile | null>;
  download: (url: string) => Promise<string>;
};

async function inTurns<T>(items: T[], run: (item: T) => Promise<void>) {
  const queue = [...items];
  await Promise.all(
    Array.from({ length: TOGETHER }, async () => {
      for (let item = queue.shift(); item !== undefined; item = queue.shift()) await run(item);
    }),
  );
}

function opaque(pen: CanvasRenderingContext2D, width: number, height: number) {
  const { data } = pen.getImageData(0, 0, width, height);
  for (let index = 3; index < data.length; index += 4) if (data[index] < 250) return false;
  return true;
}

function holdsPhoto(svg: string) {
  const [head, body] = [svg.slice(0, svg.indexOf(",")), svg.slice(svg.indexOf(",") + 1)];
  return /;base64$/i.test(head) && atob(body.replace(/\s/g, "")).includes("<image ");
}

export async function mailPicture(src: string): Promise<string> {
  const gif = /^data:image\/gif/i.test(src);
  if (MAIL_PICTURE.test(src) && src.length <= (gif ? GIF_CHARS : LIGHT_CHARS)) return src;
  const image = new Image();
  image.src = src;
  await image.decode();
  const vector = /^data:image\/svg/i.test(src);
  const fit = Math.min(MAX_WIDTH / image.naturalWidth, MAX_HEIGHT / image.naturalHeight);
  const scale = vector ? fit : Math.min(1, fit);
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
  const pen = canvas.getContext("2d");
  if (!pen) throw new Error("Immagine non leggibile.");
  pen.imageSmoothingQuality = "high";
  pen.drawImage(image, 0, 0, canvas.width, canvas.height);
  const photo = !vector || holdsPhoto(src);
  const type = photo && opaque(pen, canvas.width, canvas.height) ? "image/jpeg" : "image/png";
  return canvas.toDataURL(type, 0.86);
}

const escapeAttr = (text: string) =>
  text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

export async function mailPictures(html: string) {
  const parsed = new DOMParser().parseFromString(html, "text/html");
  const sources = new Set(
    Array.from(parsed.querySelectorAll("img"))
      .map((image) => image.getAttribute("src") ?? "")
      .filter((src) => /^data:/i.test(src)),
  );
  let out = html;
  await inTurns([...sources], async (src) => {
    const ready = await mailPicture(src).catch(() => src);
    if (ready !== src) out = out.split(`src="${escapeAttr(src)}"`).join(`src="${ready}"`);
  });
  return out;
}

function pictureName(reference: string) {
  const name = /([^\\/]+)[\\/]*$/.exec(reference.replace(/[?#].*$/, ""))?.[1] ?? reference;
  try {
    return decodeURIComponent(name);
  } catch {
    return name;
  }
}

function cssReferences(css: string) {
  return Array.from(css.matchAll(CSS_URL), (match) =>
    (match[1] ?? match[2] ?? match[3] ?? "").trim(),
  );
}

function swapCss(css: string, swap: (reference: string) => string) {
  return css.replace(CSS_URL, (whole: string, a?: string, b?: string, c?: string) => {
    const reference = (a ?? b ?? c ?? "").trim();
    const next = swap(reference);
    return next === reference ? whole : `url("${next}")`;
  });
}

async function withStylesheets(content: string, reader: ProposalReader) {
  const parsed = new DOMParser().parseFromString(content, "text/html");
  const links = Array.from(parsed.querySelectorAll<HTMLLinkElement>('link[rel~="stylesheet" i]'));
  await Promise.all(
    links.map(async (link) => {
      const href = link.getAttribute("href") ?? "";
      if (!href || REMOTE.test(href)) return;
      const file = await reader.file(href).catch(() => null);
      if (file?.kind !== "style") return;
      const folder = /^(.*[\\/])?/.exec(href.replace(/[?#].*$/, ""))?.[0] ?? "";
      const style = parsed.createElement("style");
      const media = link.getAttribute("media");
      if (media) style.setAttribute("media", media);
      style.textContent = swapCss(file.content, (reference) =>
        !reference || ROOTED.test(reference) ? reference : `${folder}${reference}`,
      );
      link.replaceWith(style);
    }),
  );
  return parsed.documentElement.outerHTML;
}

export async function proposalPage(content: string, reader: ProposalReader) {
  const page = safeDocument(await withStylesheets(content, reader));
  const images = Array.from(page.querySelectorAll("img"));
  const styles = Array.from(page.querySelectorAll("style"));
  const styled = Array.from(page.querySelectorAll("[style]"));
  const ready = new Map<string, string | null>();
  const wanted = (reference: string) =>
    reference !== "" && !/^(cid:|#)/i.test(reference) && !/^data:(?!image\/)/i.test(reference);
  const css = [
    ...styles.map((node) => node.textContent ?? ""),
    ...styled.map((node) => node.getAttribute("style") ?? ""),
  ].flatMap(cssReferences);
  const pictures = images.map((image) => (image.getAttribute("src") ?? "").trim());

  async function load(reference: string) {
    if (/^data:/i.test(reference)) return reference;
    if (REMOTE.test(reference)) {
      const url = reference.replace(/^\/\//, "https://");
      const downloaded = await reader.download(url).catch(() => null);
      if (downloaded) return downloaded;
    }
    const file = await reader.file(reference);
    return file?.kind === "image" ? file.content : null;
  }

  await inTurns([...new Set([...pictures, ...css].filter(wanted))], async (reference) => {
    const source = await load(reference).catch(() => null);
    const vector = source !== null && /^data:image\/svg/i.test(source);
    ready.set(
      reference,
      source === null || vector ? source : await mailPicture(source).catch(() => null),
    );
  });

  images.forEach((image, index) => {
    const source = ready.get(pictures[index]);
    if (source) image.setAttribute("src", source);
    else image.remove();
  });
  const swap = (reference: string) => ready.get(reference) ?? reference;
  for (const node of styles) node.textContent = swapCss(node.textContent ?? "", swap);
  for (const node of styled) {
    node.setAttribute("style", swapCss(node.getAttribute("style") ?? "", swap));
  }
  const fonts = /\.(woff2?|ttf|otf|eot)([?#]|$)/i;
  const missing = [...ready]
    .filter(([reference, source]) => source === null && !fonts.test(reference))
    .map(([reference]) => (reference.startsWith("data:") ? "immagine" : pictureName(reference)));
  return { page, missing: [...new Set(missing)] };
}
