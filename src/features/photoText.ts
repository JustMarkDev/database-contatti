import { px } from "./colors";

const MIN_WIDTH = 200;
const MIN_HEIGHT = 80;
const MAX_CHARS = 300;
const MAX_NODES = 600;
const MAX_WIDTH = 1200;
const OVER_SHARE = 0.6;
const QUALITY = 0.88;
const CSS_URL = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]+))\s*\)/i;
const PICTURE = /^data:image\//i;
const SAFE_HREF = /^(https?:|mailto:|tel:)/i;

type Target = { root: Element; area: DOMRect; image: HTMLImageElement | null; texts: Text[] };

const words = (text: string) => text.replace(/\s+/g, " ").trim();

const chars = (texts: Text[]) =>
  texts.reduce((sum, text) => sum + words(text.textContent ?? "").length, 0);

export function photoBehind(element: Element) {
  const view = element.ownerDocument.defaultView;
  const match = CSS_URL.exec(view?.getComputedStyle(element).backgroundImage ?? "");
  return (match?.[1] ?? match?.[2] ?? match?.[3] ?? "").trim();
}

class PhotoTexts {
  private readonly view: Window & typeof globalThis;

  constructor(private readonly document: Document) {
    this.view = document.defaultView as Window & typeof globalThis;
  }

  async flatten() {
    const done: Element[] = [];
    for (const element of Array.from(this.document.body.querySelectorAll("*"))) {
      if (!element.isConnected || done.some((other) => other.contains(element))) continue;
      const target = this.target(element);
      if (!target) continue;
      const src = await this.draw(target).catch(() => null);
      if (!src) continue;
      done.push(this.replace(target, src));
    }
  }

  private style(element: Element) {
    return this.view.getComputedStyle(element);
  }

  private target(element: Element): Target | null {
    const area = element.getBoundingClientRect();
    if (area.width < MIN_WIDTH || area.height < MIN_HEIGHT) return null;
    if (element.matches("img")) return this.overImage(element as HTMLImageElement, area);
    if (!PICTURE.test(photoBehind(element))) return null;
    const texts = this.texts(element, area);
    const all = words(element.textContent ?? "").length;
    const open = texts.filter((text) => !this.covered(text, element));
    if (!this.fits(texts) || chars(open) < all * OVER_SHARE) return null;
    return { root: element, area, image: null, texts };
  }

  private overImage(image: HTMLImageElement, area: DOMRect): Target | null {
    if (!PICTURE.test(image.getAttribute("src") ?? "")) return null;
    const texts = this.texts(this.document.body, area).filter((text) => !this.covered(text, null));
    if (!this.fits(texts)) return null;
    let root = image.parentElement;
    while (root && !texts.every((text) => root?.contains(text))) root = root.parentElement;
    if (!root || root.querySelectorAll("*").length > MAX_NODES) return null;
    return { root, area, image, texts };
  }

  private fits(texts: Text[]) {
    const count = chars(texts);
    return count > 0 && count <= MAX_CHARS;
  }

  private texts(root: Element, area: DOMRect) {
    const walker = this.document.createTreeWalker(root, 4);
    const range = this.document.createRange();
    const out: Text[] = [];
    while (walker.nextNode()) {
      const text = walker.currentNode as Text;
      const parent = text.parentElement;
      if (!parent || words(text.textContent ?? "") === "") continue;
      if (this.style(parent).visibility === "hidden") continue;
      range.selectNodeContents(text);
      const rect = range.getBoundingClientRect();
      const x = rect.left + rect.width / 2;
      const y = rect.top + rect.height / 2;
      const inside = x > area.left && x < area.right && y > area.top && y < area.bottom;
      if (rect.width > 1 && rect.height > 1 && inside) out.push(text);
    }
    return out;
  }

  private covered(text: Text, photo: Element | null) {
    let node = text.parentElement;
    while (node && node !== photo && node !== this.document.body) {
      const alpha = /^rgba\(.*[,/]\s*([\d.]+)\)$/.exec(this.style(node).backgroundColor);
      if (!node.matches("a") && (!alpha || Number(alpha[1]) > 0.9)) return true;
      node = node.parentElement;
    }
    return false;
  }

  private copyStyle(source: CSSStyleDeclaration, copy: HTMLElement | SVGElement) {
    for (const name of Array.from(source))
      copy.style.setProperty(name, source.getPropertyValue(name));
    copy.style.setProperty("animation", "none");
    copy.style.setProperty("transition", "none");
  }

  private pseudo(element: Element, side: "::before" | "::after") {
    const style = this.view.getComputedStyle(element, side);
    if (!style.content || style.content === "none" || style.content === "normal") return null;
    const copy = this.document.createElement("span");
    this.copyStyle(style, copy);
    copy.textContent = /^"(.*)"$/s.exec(style.content)?.[1] ?? "";
    return copy;
  }

  private copy(element: Element, hidden: Element[]): Element {
    const copy = element.cloneNode(false) as HTMLElement;
    this.copyStyle(this.style(element), copy);
    if (hidden.includes(element)) copy.style.setProperty("visibility", "hidden");
    const before = this.pseudo(element, "::before");
    if (before) copy.append(before);
    for (const node of Array.from(element.childNodes)) {
      if (node.nodeType === 3) copy.append(node.cloneNode());
      else if (node.nodeType === 1 && !(node as Element).matches("style,script,title,meta,link")) {
        copy.append(this.copy(node as Element, hidden));
      }
    }
    const after = this.pseudo(element, "::after");
    if (after) copy.append(after);
    return copy;
  }

  private fonts() {
    return Array.from(this.document.querySelectorAll("style"))
      .flatMap((node) => node.textContent?.match(/@font-face\s*\{[^}]*\}/gi) ?? [])
      .filter((rule) => /url\(\s*["']?data:/i.test(rule))
      .join("");
  }

  private links({ texts }: Target) {
    const links = texts.flatMap((text) => {
      const link = text.parentElement?.closest("a[href]");
      return link && SAFE_HREF.test(link.getAttribute("href")?.trim() ?? "") ? [link] : [];
    });
    const unique = [...new Set(links)];
    const places = new Set(unique.map((link) => link.getAttribute("href")?.trim()));
    return { links: unique, single: places.size === 1 };
  }

  private async draw(target: Target) {
    const { root, area } = target;
    const { links, single } = this.links(target);
    const frame = root.getBoundingClientRect();
    const copy = this.copy(root, single ? [] : links) as HTMLElement;
    for (const [name, value] of [
      ["position", "relative"],
      ["inset", "auto"],
      ["margin", "0"],
      ["float", "none"],
      ["transform", "none"],
      ["box-sizing", "border-box"],
      ["width", `${frame.width}px`],
      ["height", `${frame.height}px`],
    ]) {
      copy.style.setProperty(name, value);
    }
    const holder = this.document.createElement("div");
    const [left, top] = [frame.left - area.left, frame.top - area.top];
    holder.setAttribute(
      "style",
      `position:absolute;left:${left}px;top:${top}px;width:${frame.width}px;height:${frame.height}px`,
    );
    holder.append(copy);
    const fonts = this.document.createElement("style");
    fonts.textContent = this.fonts();
    const page = this.document.createElement("div");
    page.setAttribute(
      "style",
      `position:relative;overflow:hidden;width:${area.width}px;height:${area.height}px`,
    );
    page.append(fonts, holder);
    const scale = Math.min(2, MAX_WIDTH / area.width);
    const [width, height] = [Math.round(area.width * scale), Math.round(area.height * scale)];
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${area.width} ${area.height}"><foreignObject width="100%" height="100%">${new XMLSerializer().serializeToString(page)}</foreignObject></svg>`;
    const image = new Image();
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
    await image.decode();
    const canvas = document.createElement("canvas");
    canvas.width = width;
    canvas.height = height;
    const pen = canvas.getContext("2d");
    if (!pen) return null;
    pen.fillStyle = "#ffffff";
    pen.fillRect(0, 0, width, height);
    pen.drawImage(image, 0, 0, width, height);
    return canvas.toDataURL("image/jpeg", QUALITY);
  }

  private alt(target: Target) {
    const blocks = new Map<Element, string>();
    for (const text of target.texts) {
      let block = text.parentElement ?? target.root;
      while (block !== target.root && this.style(block).display === "inline") {
        block = block.parentElement ?? target.root;
      }
      blocks.set(block, `${blocks.get(block) ?? ""}${text.textContent ?? ""}`);
    }
    return Array.from(blocks.values(), words).filter(Boolean).join(" – ");
  }

  private heading({ texts }: Target) {
    const heading = texts
      .map((text) => text.parentElement?.closest("h1,h2,h3"))
      .find((element) => element !== null && element !== undefined);
    return words((heading as HTMLElement | undefined)?.innerText ?? "");
  }

  private replace(target: Target, src: string) {
    const { root, area, image } = target;
    const { links, single } = this.links(target);
    const picture = this.document.createElement("img");
    const radius = Math.max(
      px(this.style(root).borderTopLeftRadius),
      image ? px(this.style(image).borderTopLeftRadius) : 0,
    );
    picture.src = src;
    picture.alt = this.alt(target);
    picture.dataset.heading = this.heading(target);
    picture.setAttribute(
      "style",
      `display:block;position:static;width:${area.width}px;height:${area.height}px;max-width:none;border-radius:${radius}px`,
    );
    let shown: HTMLElement = picture;
    if (single && !(image ?? root).closest("a[href]")) {
      shown = this.document.createElement("a");
      shown.setAttribute("href", links[0].getAttribute("href") ?? "");
      shown.append(picture);
    }
    const buttons = single ? [] : links;
    if (!image) {
      root.replaceChildren(shown, ...buttons);
      (root as HTMLElement).style.setProperty("background", "none", "important");
      (root as HTMLElement).style.setProperty("padding", "0", "important");
      (root as HTMLElement).style.setProperty("border", "0", "important");
      if (!root.matches("table,tbody,tr,td,th")) {
        (root as HTMLElement).style.setProperty("display", "block", "important");
      }
      return root;
    }
    for (const text of target.texts) text.remove();
    image.replaceWith(shown, ...buttons);
    return shown;
  }
}

export async function flattenPhotoTexts(document: Document) {
  await new PhotoTexts(document).flatten();
}
