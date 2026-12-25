import {
  hex,
  INK,
  isDark,
  lineOnLight,
  luminance,
  over,
  painted,
  px,
  sameColor,
  surfaceOnLight,
  textOnLight,
  WHITE,
  type Rgb,
} from "./colors";
import { photoBehind } from "./photoText";

const PAGE_SHARE = 0.85;
const DARK_SHARE = 0.5;
const PICTURE_WEIGHT = 200;
const BAND_WIDTH = 560;
const BUTTON_WIDTH = 420;
const SIDES = ["top", "right", "bottom", "left"] as const;

type Zone = { was: Rgb; now: Rgb; frame: number; recolored: boolean };
type Change = { element: HTMLElement; name: string; value: string };
type Logo = { image: HTMLImageElement; behind: Rgb };

const words = (text: string | null) => (text ?? "").replace(/\s+/g, " ").trim();

class LightPage {
  private readonly view: Window & typeof globalThis;
  private readonly changes: Change[] = [];
  private readonly logos: Logo[] = [];
  private readonly total: number;
  private readonly last: Node | null;
  private readonly dark: boolean;

  constructor(private readonly document: Document) {
    this.view = document.defaultView as Window & typeof globalThis;
    this.total = this.weight(document.body);
    this.last = this.lastContent();
    this.dark = this.darkShare() > DARK_SHARE;
  }

  async apply() {
    const { body, documentElement } = this.document;
    const was = painted(this.style(documentElement), WHITE) ?? WHITE;
    this.visit(body, {
      was,
      now: WHITE,
      frame: body.getBoundingClientRect().width,
      recolored: false,
    });
    await Promise.all(this.logos.map(backLogo));
    for (const { element, name, value } of this.changes) {
      element.style.setProperty(name, value, "important");
    }
  }

  private style(element: Element) {
    return this.view.getComputedStyle(element);
  }

  private visible(element: Element) {
    return element.getClientRects().length > 0 && element.getBoundingClientRect().height > 1;
  }

  private weight(element: Element) {
    return (
      words(element.textContent).length + element.querySelectorAll("img").length * PICTURE_WEIGHT
    );
  }

  private contents() {
    const walker = this.document.createTreeWalker(this.document.body, 5);
    const out: Node[] = [];
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const element = node.nodeType === 3 ? node.parentElement : (node as Element);
      if (!element || element.closest("style,script,title")) continue;
      const filled = node.nodeType === 3 ? words(node.textContent) !== "" : element.matches("img");
      if (filled && this.visible(element)) out.push(node);
    }
    return out;
  }

  private lastContent() {
    const all = this.contents();
    return all.length > 0 ? all[all.length - 1] : null;
  }

  private behind(element: Element | null): Rgb {
    if (!element) return WHITE;
    const below = this.behind(element.parentElement);
    return painted(this.style(element), below) ?? below;
  }

  private darkShare() {
    let dark = 0;
    let all = 0;
    for (const node of this.contents()) {
      const parent = node.parentElement;
      if (node.nodeType !== 3 || !parent) continue;
      const length = words(node.textContent).length;
      all += length;
      if (isDark(this.behind(parent))) dark += length;
    }
    return all > 0 ? dark / all : 0;
  }

  private isPage(element: Element, color: Rgb | null, frame: number) {
    if (this.weight(element) >= this.total * PAGE_SHARE) return true;
    if (!color) return false;
    const { width } = element.getBoundingClientRect();
    const square = px(this.style(element).borderTopLeftRadius) === 0;
    const wide = width >= frame * 0.97 || (square && width >= BAND_WIDTH);
    if (!wide) return false;
    const closing = square && this.last !== null && element.contains(this.last);
    return closing || (this.dark && isDark(color));
  }

  private isButton(element: Element) {
    const link = element.matches("a[href]") ? element : element.querySelector("a[href]");
    return (
      link !== null &&
      words(link.textContent) !== "" &&
      words(link.textContent) === words(element.textContent) &&
      element.getBoundingClientRect().width <= BUTTON_WIDTH
    );
  }

  private set(element: Element, name: string, value: string) {
    this.changes.push({ element: element as HTMLElement, name, value });
  }

  private clear(element: Element) {
    const photo = photoBehind(element);
    this.set(element, "background-color", "transparent");
    this.set(element, "background-image", photo ? `url("${photo}")` : "none");
  }

  private visit(element: Element, zone: Zone) {
    if (element.matches("style,script,title,meta,svg")) return;
    const style = this.style(element);
    if (style.display === "none") return;
    const color = painted(style, zone.was);
    const own = color && !sameColor(color, zone.was) ? color : null;
    const turned = isDark(zone.was) && !isDark(zone.now);
    const page = this.isPage(element, own, zone.frame);
    let { was, now, frame } = zone;
    if (page) {
      was = color ?? zone.was;
      now = WHITE;
      frame = Math.min(frame, element.getBoundingClientRect().width);
      if (color) this.clear(element);
    } else if (own) {
      was = own;
      now = own;
      if (this.isButton(element)) {
        const lost = Math.abs(luminance(own) - luminance(zone.now)) < 0.12;
        if (lost && !sameColor(zone.was, zone.now)) now = INK;
      } else if (turned && isDark(own)) {
        now = surfaceOnLight(own);
      }
      if (!sameColor(was, now)) {
        this.set(element, "background-image", "none");
        this.set(element, "background-color", hex(now));
      }
    } else if (color && !sameColor(zone.was, zone.now)) {
      this.clear(element);
    }
    this.borders(element, style, zone, page && turnedFrame(style));
    const recolored = zone.recolored || isDark(was) !== isDark(now);
    if (recolored) this.text(element, style, was, now);
    if (element.matches("img") && turned) {
      this.logos.push({ image: element as HTMLImageElement, behind: zone.was });
    }
    for (const child of Array.from(element.children))
      this.visit(child, { was, now, frame, recolored });
  }

  private text(element: Element, style: CSSStyleDeclaration, was: Rgb, now: Rgb) {
    const color = over(style.color, was) ?? WHITE;
    if (isDark(was) === isDark(now)) {
      this.set(element, "color", hex(color));
      return;
    }
    const size = px(style.fontSize);
    const large = size >= 24 || (size >= 18 && Number(style.fontWeight) >= 700);
    const next = isDark(now) ? WHITE : textOnLight(color, now, large ? 3 : 4.5);
    this.set(element, "color", hex(next));
  }

  private borders(element: Element, style: CSSStyleDeclaration, zone: Zone, framed: boolean) {
    if (framed) {
      this.set(element, "border-style", "none");
      return;
    }
    if (isDark(zone.was) === isDark(zone.now)) return;
    for (const side of SIDES) {
      if (px(style.getPropertyValue(`border-${side}-width`)) === 0) continue;
      const color = over(style.getPropertyValue(`border-${side}-color`), zone.was);
      if (color) this.set(element, `border-${side}-color`, hex(lineOnLight(color, zone.was)));
    }
  }
}

function turnedFrame(style: CSSStyleDeclaration) {
  return SIDES.every(
    (side) =>
      px(style.getPropertyValue(`border-${side}-width`)) > 0 &&
      style.getPropertyValue(`border-${side}-style`) !== "none",
  );
}

async function backLogo({ image, behind }: Logo) {
  const src = image.getAttribute("src") ?? "";
  if (!/^data:image\/(?!jpe?g)/i.test(src)) return;
  const picture = new Image();
  picture.src = src;
  const ready = await picture.decode().then(
    () => true,
    () => false,
  );
  if (!ready || !picture.naturalWidth) return;
  const shown = image.getBoundingClientRect().width * 2;
  const vector = /^data:image\/svg/i.test(src);
  const scale = vector ? Math.max(1, shown / picture.naturalWidth) : 1;
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(picture.naturalWidth * scale);
  canvas.height = Math.round(picture.naturalHeight * scale);
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (!pen) return;
  pen.drawImage(picture, 0, 0, canvas.width, canvas.height);
  const { data } = pen.getImageData(0, 0, canvas.width, canvas.height);
  let [clear, solid, light] = [0, 0, 0];
  for (let index = 0; index < data.length; index += 4) {
    if (data[index + 3] < 128) {
      clear += 1;
      continue;
    }
    solid += 1;
    if (luminance([data[index], data[index + 1], data[index + 2]]) > 0.75) light += 1;
  }
  if (clear < (clear + solid) * 0.1 || light < solid * 0.4) return;
  pen.globalCompositeOperation = "destination-over";
  pen.fillStyle = hex(behind);
  pen.fillRect(0, 0, canvas.width, canvas.height);
  image.src = canvas.toDataURL("image/png");
}

export async function lightenPage(document: Document) {
  await new LightPage(document).apply();
}
