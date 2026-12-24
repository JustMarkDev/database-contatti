const FRAME_WIDTH = 700;
const EMAIL_WIDTH = 600;
const IMAGE_WAIT_MS = 4000;
const MAX_COLUMNS = 4;
const NARROW_CELL = 0.2;
const UNSAFE = "script,noscript,iframe,object,embed,base,link,template,meta[http-equiv]";
const SAFE_HREF = /^(https?:|mailto:|tel:)/i;
const INVISIBLE = /\u00ad|\u034f|[\u200b-\u200f\u2060\ufeff]/g;
const LAZY_SOURCES = ["data-src", "data-original", "data-lazy-src", "data-lazy"];
const LAZY_SETS = ["data-srcset", "data-lazy-srcset"];
const PLACEHOLDER = /^data:image\/[^,]{1,60},.{0,1000}$/is;
const CSS_URL = /url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]+))\s*\)/i;

type Rgb = [number, number, number];

type TextStyle = {
  color: Rgb;
  size: number;
  line: number | null;
  spacing: number;
  weight: number;
};

type Segment = {
  text: string;
  italic: boolean;
  underline: boolean;
  strike: boolean;
  href: string | null;
  style: TextStyle;
};

type Edges = { left: number; right: number; top: number; bottom: number };

type Box = { element: Element; background: Rgb; border: string[]; radius: number };

type Block = { html: string; box: Box | null; area: Edges; bleed: boolean };

type Context = { box: Box | null; column: Element | null; fill: Rgb | null };

export type HtmlLayout = { html: string; title: string; previewText: string; page: string };

const WHITE: Rgb = [255, 255, 255];

const luminance = ([red, green, blue]: Rgb) => (0.299 * red + 0.587 * green + 0.114 * blue) / 255;

const hex = (color: Rgb) =>
  `#${color.map((channel) => Math.round(channel).toString(16).padStart(2, "0")).join("")}`;

const sameColor = (a: Rgb, b: Rgb) => a.every((channel, index) => Math.abs(channel - b[index]) < 3);

const px = (value: string) => Number.parseFloat(value) || 0;

function escapeText(text: string) {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

const escapeAttr = (text: string) => escapeText(text).replace(/"/g, "&quot;");

const cleanText = (text: string) => text.replace(INVISIBLE, "").replace(/\s+/g, " ").trim();

function parseColor(value: string): [number, number, number, number] | null {
  const match = /^rgba?\(([^)]+)\)$/.exec(value.trim());
  if (match) {
    const parts = match[1]
      .split(/[\s,/]+/)
      .filter(Boolean)
      .map(Number);
    if (parts.length >= 3 && parts.every(Number.isFinite)) {
      return [parts[0], parts[1], parts[2], parts[3] ?? 1];
    }
  }
  if (!value || value === "transparent" || value === "none") return null;
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const pen = canvas.getContext("2d", { willReadFrequently: true });
  if (!pen) return null;
  pen.fillStyle = value;
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue, alpha] = pen.getImageData(0, 0, 1, 1).data;
  return [red, green, blue, alpha / 255];
}

function over(value: string, behind: Rgb): Rgb | null {
  const color = parseColor(value);
  if (!color || color[3] < 0.04) return null;
  const alpha = color[3];
  return [0, 1, 2].map((index) => color[index] * alpha + behind[index] * (1 - alpha)) as Rgb;
}

function readable(color: Rgb, behind: Rgb): Rgb | null {
  const light = luminance(color);
  const contrast = Math.abs(light - luminance(behind));
  if (luminance(behind) > 0.985) {
    const plain = Math.max(...color) - Math.min(...color) <= 24;
    return contrast < 0.2 || (plain && light <= 0.12) ? null : color;
  }
  if (contrast >= 0.2) return color;
  return luminance(behind) < 0.5 ? WHITE : [28, 28, 28];
}

class LayoutReader {
  private readonly blocks: Block[] = [];
  private preheader = "";
  private readonly view: Window & typeof globalThis;

  constructor(private readonly document: Document) {
    this.view = document.defaultView as Window & typeof globalThis;
  }

  read(): HtmlLayout {
    this.container(this.document.body, { box: null, column: null, fill: null }, this.blocks);
    return {
      html: this.render(this.blocks),
      title: cleanText(this.document.title),
      previewText: this.preheader,
      page: documentHtml(this.document),
    };
  }

  private style(element: Element) {
    return this.view.getComputedStyle(element);
  }

  private hidden(element: Element) {
    const style = this.style(element);
    if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") {
      return true;
    }
    const clipped =
      element.tagName.toUpperCase() !== "HR" &&
      (style.overflow === "hidden" || style.overflowY === "hidden");
    const media = element.matches("img,svg,table") || element.querySelector("img,table") !== null;
    return (
      (style.fontSize !== "" && px(style.fontSize) <= 1 && !media) ||
      (clipped &&
        [style.maxHeight, style.height, style.maxWidth].some((size) => /^[01]px$/.test(size)))
    );
  }

  private keepPreheader(element: Element) {
    const text = cleanText(element.textContent ?? "");
    if (!this.preheader && this.blocks.length === 0 && text.length >= 5 && text.length <= 250) {
      this.preheader = text.slice(0, 150);
    }
  }

  private pictures(element: Element) {
    const images = element.matches("img")
      ? [element]
      : Array.from(element.querySelectorAll<Element>("img"));
    return images.filter((image) => this.isPicture(image as HTMLImageElement));
  }

  private backgroundSrc(element: Element) {
    const value = this.style(element).backgroundImage;
    if (!value || value === "none") return null;
    const match = CSS_URL.exec(value);
    const src = (match?.[1] ?? match?.[2] ?? match?.[3] ?? "").trim();
    return /^(https?:|data:image\/|cid:)/i.test(src) ? src : null;
  }

  private isPicture(image: HTMLImageElement) {
    if (!/^(https?:|data:image\/|cid:)/i.test(image.getAttribute("src") ?? "")) return false;
    const { width, height } = image.getBoundingClientRect();
    const tracking = ["width", "height"].some((key) =>
      /^[01]$/.test(image.getAttribute(key) ?? ""),
    );
    return !tracking && !(width > 0 && width <= 2) && !(height > 0 && height <= 2);
  }

  private hasContent(element: Element) {
    return (
      cleanText(element.textContent ?? "") !== "" ||
      this.pictures(element).length > 0 ||
      this.backgroundSrc(element) !== null
    );
  }

  private background(element: Element, behind: Rgb): Rgb | null {
    const style = this.style(element);
    const color = over(style.backgroundColor, behind);
    if (color) return color;
    const gradient = /gradient\(.*?(rgba?\([^)]+\))/.exec(style.backgroundImage);
    return gradient ? over(gradient[1], behind) : null;
  }

  private border(element: Element, behind: Rgb) {
    const style = this.style(element);
    return (["top", "right", "bottom", "left"] as const).flatMap((side) => {
      const width = Math.min(px(style.getPropertyValue(`border-${side}-width`)), 4);
      const line = style.getPropertyValue(`border-${side}-style`);
      const color = over(style.getPropertyValue(`border-${side}-color`), behind);
      if (width < 0.5 || !line || line === "none" || line === "hidden" || !color) return [];
      return [
        `border-${side}-width:${Math.max(1, Math.round(width))}px`,
        `border-${side}-style:${line}`,
        `border-${side}-color:${hex(color)}`,
      ];
    });
  }

  private radius(element: Element) {
    const value = this.style(element).borderTopLeftRadius;
    return value.endsWith("%") ? 24 : Math.min(24, Math.round(px(value)));
  }

  private align(element: Element) {
    const value = this.style(element).textAlign;
    if (value.includes("center")) return "center";
    return value === "right" || value === "end" || value === "-webkit-right" ? "right" : "left";
  }

  private inner(element: Element): Edges {
    const rect = element.getBoundingClientRect();
    const style = this.style(element);
    return {
      left: rect.left + px(style.paddingLeft) + px(style.borderLeftWidth),
      right: rect.right - px(style.paddingRight) - px(style.borderRightWidth),
      top: rect.top + px(style.paddingTop) + px(style.borderTopWidth),
      bottom: rect.bottom - px(style.paddingBottom) - px(style.borderBottomWidth),
    };
  }

  private placed(element: Element) {
    const parent = element.parentElement ?? this.document.body;
    const rect = element.getBoundingClientRect();
    const block = this.blockParent(element);
    const space = this.inner(block);
    const left = rect.left - space.left;
    const right = space.right - rect.right;
    if (rect.width > 0 && left + right > 16) {
      if (Math.abs(left - right) <= 6) return "center";
      return right < left ? "right" : "left";
    }
    return this.align(parent);
  }

  private blockParent(element: Element): Element {
    let parent = element.parentElement;
    while (parent && parent !== this.document.body && this.style(parent).display === "inline") {
      parent = parent.parentElement;
    }
    return parent ?? this.document.body;
  }

  private behind(context: Context): Rgb {
    return context.fill ?? context.box?.background ?? WHITE;
  }

  private entered(element: Element, context: Context): Context {
    const behind = this.behind(context);
    const background = this.background(element, behind);
    const changes = background !== null && !sameColor(background, behind);
    if (context.column) return changes ? { ...context, fill: background } : context;
    const border = this.border(element, behind);
    if (!changes && border.length === 0) return context;
    const color = background ?? behind;
    if (border.length === 0 && luminance(color) > 0.985) return { ...context, box: null };
    return {
      ...context,
      box: { element, background: color, border, radius: this.radius(element) },
    };
  }

  private container(element: Element, outer: Context, out: Block[]) {
    if (this.hidden(element)) {
      this.keepPreheader(element);
      return;
    }
    const button = this.soleButton(element, outer);
    if (button) {
      this.push(out, this.button(button, element, outer), element, outer);
      return;
    }
    if (!this.hasContent(element)) {
      if (this.isDivider(element, outer)) this.push(out, "<hr>", element, outer);
      return;
    }
    const context = this.entered(element, outer);
    const background = this.backgroundSrc(element);
    if (background) this.backgroundImage(element, background, context, out);
    const rows = this.rows(element);
    if (rows) {
      for (const row of rows) this.row(row, context, out);
      return;
    }
    const run: Segment[] = [];
    const flush = () => {
      if (run.length > 0) this.text(run.splice(0), element, context, out);
    };
    this.children(element, context, out, run, flush);
    flush();
  }

  private children(
    element: Element,
    context: Context,
    out: Block[],
    run: Segment[],
    flush: () => void,
  ) {
    for (const node of Array.from(element.childNodes)) {
      if (node.nodeType === 3) {
        const segment = this.segment(node as Text);
        if (segment) run.push(segment);
      } else if (node.nodeType === 1) {
        this.child(node as Element, context, out, run, flush);
      }
    }
  }

  private child(
    element: Element,
    context: Context,
    out: Block[],
    run: Segment[],
    flush: () => void,
  ) {
    const tag = element.tagName.toUpperCase();
    if (tag === "BR") {
      run.push(this.lineBreak(element));
      return;
    }
    if (["STYLE", "TITLE", "META", "SVG", "HEAD"].includes(tag)) return;
    if (this.hidden(element)) {
      this.keepPreheader(element);
      return;
    }
    if (tag === "HR") {
      flush();
      this.push(out, "<hr>", element, context);
      return;
    }
    if (tag === "IMG") {
      if (!this.isPicture(element as HTMLImageElement)) return;
      flush();
      this.image(element as HTMLImageElement, context, out);
      return;
    }
    if (tag === "A" && this.looksLikeButton(element, context)) {
      flush();
      this.push(out, this.button(element, element, context), element, context);
      return;
    }
    if ((tag === "UL" || tag === "OL") && this.style(element).listStyleType !== "none") {
      flush();
      this.list(element, tag.toLowerCase(), context, out);
      return;
    }
    if (this.style(element).display.startsWith("inline") && !this.breaksText(element, context)) {
      const background = this.backgroundSrc(element);
      if (background) {
        flush();
        this.backgroundImage(element, background, context, out);
      }
      this.children(element, context, out, run, flush);
      return;
    }
    flush();
    this.container(element, context, out);
  }

  private breaksText(element: Element, context: Context): boolean {
    return Array.from(element.querySelectorAll("*")).some(
      (child) =>
        !["BR", "IMG"].includes(child.tagName.toUpperCase()) &&
        !this.style(child).display.startsWith("inline") &&
        this.style(child).display !== "none" &&
        !this.looksLikeButton(child, context),
    );
  }

  private isDivider(element: Element, context: Context) {
    const rect = element.getBoundingClientRect();
    if (rect.width < EMAIL_WIDTH * 0.3 || rect.height > 6 || rect.height === 0) return false;
    const behind = this.behind(context);
    const background = this.background(element, behind);
    return (
      (background !== null && !sameColor(background, behind)) ||
      this.border(element, behind).length > 0
    );
  }

  private link(element: Element) {
    const href = (element.getAttribute("href") ?? "").trim();
    return SAFE_HREF.test(href) ? href : null;
  }

  private looksLikeButton(element: Element, context: Context) {
    if (element.tagName.toUpperCase() !== "A" || !this.link(element)) return false;
    if (cleanText(element.textContent ?? "") === "" || this.pictures(element).length > 0) {
      return false;
    }
    const behind = this.behind(context);
    const background = this.background(element, behind);
    if (background && !sameColor(background, behind)) return true;
    const style = this.style(element);
    return (
      this.border(element, behind).length === 12 &&
      px(style.paddingTop) >= 4 &&
      px(style.paddingLeft) >= 8
    );
  }

  private soleButton(element: Element, context: Context): Element | null {
    const links = element.querySelectorAll("a[href]");
    if (links.length !== 1 || !this.link(links[0]) || this.pictures(element).length > 0) {
      return null;
    }
    if (cleanText(links[0].textContent ?? "") !== cleanText(element.textContent ?? "")) return null;
    if (this.looksLikeButton(links[0], context)) return null;
    const behind = this.behind(context);
    const background = this.background(element, behind);
    if (!background || sameColor(background, behind)) return null;
    return element.getBoundingClientRect().width <= EMAIL_WIDTH * 0.7 ? links[0] : null;
  }

  private button(link: Element, frame: Element, context: Context) {
    const behind = this.behind(context);
    const background = this.background(link, behind) ?? this.background(frame, behind);
    const inside = this.style(link);
    const outside = this.style(frame);
    const padding = (side: "Top" | "Left") =>
      Math.min(
        40,
        Math.round(
          px(inside[`padding${side}`]) + (frame === link ? 0 : px(outside[`padding${side}`])),
        ),
      );
    const color = over(inside.color, background ?? behind);
    const styles = [
      background && `background-color:${hex(background)}`,
      color && `color:${hex(readable(color, background ?? behind) ?? color)}`,
      ...this.border(frame, behind),
      `border-radius:${Math.max(this.radius(link), this.radius(frame))}px`,
      `padding:${padding("Top") || 12}px ${padding("Left") || 24}px`,
      `font-size:${Math.min(48, Math.max(12, Math.round(px(inside.fontSize)) || 16))}px`,
      `font-weight:${Number(inside.fontWeight) >= 600 ? 700 : 400}`,
    ].filter(Boolean);
    const label = this.transformed(cleanText(link.textContent ?? ""), inside.textTransform);
    return `<a data-button href="${escapeAttr(this.link(link) ?? "")}" align="${this.placed(frame)}" style="${styles.join(";")}">${escapeText(label)}</a>`;
  }

  private backgroundImage(element: Element, src: string, context: Context, out: Block[]) {
    const rect = element.getBoundingClientRect();
    if (rect.width < 24 || rect.height < 16) return;
    const shown = rect.width || EMAIL_WIDTH;
    const space = context.column
      ? context.column.getBoundingClientRect().width || EMAIL_WIDTH
      : EMAIL_WIDTH;
    const width =
      shown >= space * 0.8
        ? "100%"
        : String(Math.min(EMAIL_WIDTH, Math.max(16, Math.round(shown))));
    const align = this.placed(element);
    const alt = cleanText(element.getAttribute("aria-label") ?? "");
    const tag = `<img src="${escapeAttr(src)}" alt="${escapeAttr(alt)}" width="${width}"${align === "left" ? "" : ` align="${align}"`}>`;
    const frame = context.box?.element.getBoundingClientRect().width ?? 0;
    out.push({
      html: tag,
      box: context.box,
      area: rect,
      bleed: frame > 0 && rect.width >= frame * 0.97,
    });
  }

  private image(image: HTMLImageElement, context: Context, out: Block[]) {
    const rect = image.getBoundingClientRect();
    const attribute = image.getAttribute("width") ?? "";
    const shown = rect.width || px(attribute) || EMAIL_WIDTH;
    const space = context.column
      ? context.column.getBoundingClientRect().width || EMAIL_WIDTH
      : EMAIL_WIDTH;
    const wide =
      attribute.endsWith("%") && !rect.width ? px(attribute) >= 80 : shown >= space * 0.8;
    const width = wide ? "100%" : String(Math.min(EMAIL_WIDTH, Math.max(16, Math.round(shown))));
    const align = this.placed(image);
    const tag = `<img src="${escapeAttr(image.getAttribute("src") ?? "")}" alt="${escapeAttr(
      cleanText(image.getAttribute("alt") ?? ""),
    )}" width="${width}"${align === "left" ? "" : ` align="${align}"`}>`;
    const anchor = image.closest("a[href]");
    const href = anchor && this.link(anchor);
    const frame = context.box?.element.getBoundingClientRect().width ?? 0;
    out.push({
      html: href ? `<a href="${escapeAttr(href)}">${tag}</a>` : tag,
      box: context.box,
      area: rect,
      bleed: frame > 0 && rect.width >= frame * 0.97,
    });
  }

  private list(element: Element, tag: string, context: Context, out: Block[]) {
    const items: Segment[][] = [];
    const collect = (list: Element) => {
      for (const item of Array.from(list.children)) {
        if (item.tagName.toUpperCase() !== "LI" || this.hidden(item)) continue;
        items.push(this.segments(item, (child) => !/^(UL|OL)$/i.test(child.tagName)));
        for (const nested of Array.from(item.querySelectorAll("ul,ol"))) {
          if (nested.parentElement?.closest("li") === item) collect(nested);
        }
      }
    };
    collect(element);
    const lines = items.map((item) => this.lines(item)).filter((item) => item.length > 0);
    const main = this.dominant(lines.flatMap((item) => item.flat()));
    if (!main) return;
    const html = lines
      .map((item) => `<li>${item.map((line) => this.inline(line, main)).join("<br>")}</li>`)
      .join("");
    const styles = this.textStyles(main, context);
    this.push(out, `<${tag}${this.styleAttr(styles)}>${html}</${tag}>`, element, context);
    for (const image of this.pictures(element)) {
      this.image(image as HTMLImageElement, context, out);
    }
  }

  private rows(element: Element): Element[][] | null {
    const direct = Array.from(element.childNodes).some(
      (node) => node.nodeType === 3 && cleanText(node.textContent ?? "") !== "",
    );
    if (direct) return null;
    const kids = Array.from(element.children).filter(
      (child) =>
        !["STYLE", "TITLE", "META", "BR"].includes(child.tagName.toUpperCase()) &&
        !this.hidden(child),
    );
    if (kids.some((child) => this.style(child).display === "inline")) return null;
    const rows: Element[][] = [];
    let previous: DOMRect | null = null;
    for (const child of kids) {
      const rect = child.getBoundingClientRect();
      const beside =
        previous !== null &&
        rect.width > 0 &&
        rect.left >= previous.right - 2 &&
        rect.top < previous.bottom - 1;
      if (beside) rows[rows.length - 1].push(child);
      else rows.push([child]);
      previous = rect;
    }
    const filled = rows
      .map((row) => (row.length > 1 ? row.filter((cell) => this.hasContent(cell)) : row))
      .filter((row) => row.length > 0);
    return rows.some((row) => row.length > 1) ? filled : null;
  }

  private row(cells: Element[], context: Context, out: Block[]) {
    if (cells.length === 1) {
      this.container(cells[0], context, out);
      return;
    }
    const widths = cells.map((cell) => cell.getBoundingClientRect().width);
    const total = widths.reduce((sum, width) => sum + width, 0);
    const narrow = widths.some((width) => width < total * NARROW_CELL);
    if (!context.column && !narrow && cells.length <= MAX_COLUMNS) {
      const columns = cells.map((cell) => {
        const blocks: Block[] = [];
        this.container(cell, { ...context, column: cell }, blocks);
        return `<div data-column>${blocks.map((block) => block.html).join("")}</div>`;
      });
      const html = `<div data-columns="${columns.length}">${columns.join("")}</div>`;
      this.push(out, html, cells[0], context, cells[cells.length - 1]);
      return;
    }
    if (cells.every((cell) => this.isPlainText(cell, context))) {
      const run = cells.flatMap((cell, index) => {
        const segments = this.segments(cell);
        const gap = segments[0] && { ...segments[0], text: " \u00a0 ", href: null };
        return index > 0 && gap ? [gap, ...segments] : segments;
      });
      this.text(run, cells[0], context, out);
      return;
    }
    for (const cell of cells) this.container(cell, context, out);
  }

  private isPlainText(element: Element, context: Context) {
    return (
      this.pictures(element).length === 0 &&
      cleanText(element.textContent ?? "").length <= 200 &&
      !element.querySelector("ul,ol,h1,h2,h3") &&
      !Array.from(element.querySelectorAll("a")).some((link) => this.looksLikeButton(link, context))
    );
  }

  private transformed(text: string, transform: string) {
    if (transform === "uppercase") return text.toLocaleUpperCase("it");
    if (transform === "lowercase") return text.toLocaleLowerCase("it");
    return text;
  }

  private textStyle(element: Element): TextStyle {
    const style = this.style(element);
    const size = px(style.fontSize) || 16;
    const color = over(style.color, WHITE) ?? [0, 0, 0];
    const line = px(style.lineHeight);
    return {
      color,
      size,
      line: line > 0 && style.lineHeight.endsWith("px") ? line / size : null,
      spacing: px(style.letterSpacing),
      weight: style.fontWeight === "bold" ? 700 : Number(style.fontWeight) || 400,
    };
  }

  private formatted(text: string, parent: Element): Segment {
    const decoration = { underline: false, strike: false };
    let node: Element | null = parent;
    while (node && node !== this.document.body) {
      const style = this.style(node);
      const line = `${style.textDecorationLine} ${style.textDecoration}`;
      if (line.includes("underline")) decoration.underline = true;
      if (line.includes("line-through")) decoration.strike = true;
      if (!style.display.startsWith("inline")) break;
      node = node.parentElement;
    }
    const anchor = parent.closest("a[href]");
    return {
      text,
      ...decoration,
      italic: /italic|oblique/.test(this.style(parent).fontStyle),
      href: anchor && this.link(anchor),
      style: this.textStyle(parent),
    };
  }

  private segment(node: Text): Segment | null {
    const parent = node.parentElement;
    const raw = (node.textContent ?? "").replace(INVISIBLE, "");
    if (!parent || raw === "") return null;
    const style = this.style(parent);
    const text = /^(pre|break-spaces)/.test(style.whiteSpace)
      ? raw.replace(/\r/g, "")
      : raw.replace(/[ \t\r\n\f]+/g, " ");
    return this.formatted(this.transformed(text, style.textTransform), parent);
  }

  private lineBreak(element: Element) {
    return this.formatted("\n", element.parentElement ?? this.document.body);
  }

  private segments(element: Element, enter: (child: Element) => boolean = () => true): Segment[] {
    const out: Segment[] = [];
    for (const node of Array.from(element.childNodes)) {
      if (node.nodeType === 3) {
        const segment = this.segment(node as Text);
        if (segment) out.push(segment);
        continue;
      }
      if (node.nodeType !== 1) continue;
      const child = node as Element;
      if (child.tagName.toUpperCase() === "BR") {
        out.push(this.lineBreak(child));
        continue;
      }
      if (this.hidden(child) || !enter(child)) continue;
      const block = !this.style(child).display.startsWith("inline");
      if (block && out.length > 0) out.push(this.lineBreak(child));
      out.push(...this.segments(child, enter));
      if (block) out.push(this.lineBreak(child));
    }
    return out;
  }

  private lines(run: Segment[]): Segment[][] {
    const lines: Segment[][] = [[]];
    for (const segment of run) {
      segment.text.split("\n").forEach((part, index) => {
        if (index > 0) lines.push([]);
        const line = lines[lines.length - 1];
        const previous = line[line.length - 1];
        const joins = !previous || previous.text.endsWith(" ");
        const text = joins ? part.replace(/^ +/, "") : part;
        if (text) line.push({ ...segment, text });
      });
    }
    for (const line of lines) {
      while (line.length > 0) {
        const last = line[line.length - 1];
        last.text = last.text.replace(/[ \u00a0]+$/, "");
        if (last.text) break;
        line.pop();
      }
    }
    return lines.filter((line) => line.some((segment) => segment.text.trim() !== ""));
  }

  private dominant(line: Segment[]): TextStyle | null {
    const weights = new Map<string, { style: TextStyle; chars: number }>();
    for (const segment of line) {
      const chars = segment.text.replace(/\s/g, "").length;
      if (chars === 0) continue;
      const key = this.styleKey(segment.style);
      const known = weights.get(key) ?? { style: segment.style, chars: 0 };
      known.chars += segment.href ? chars / 4 : chars;
      weights.set(key, known);
    }
    let best: { style: TextStyle; chars: number } | null = null;
    for (const entry of weights.values()) if (!best || entry.chars > best.chars) best = entry;
    return best?.style ?? null;
  }

  private styleKey(style: TextStyle) {
    return [hex(style.color), Math.round(style.size), style.weight >= 600, style.spacing].join("|");
  }

  private inline(line: Segment[], main: TextStyle) {
    const merged: (Segment & { bold: boolean })[] = [];
    for (const segment of line) {
      const bold = segment.style.weight >= 600 && main.weight < 600;
      const last = merged[merged.length - 1];
      const same =
        last &&
        last.href === segment.href &&
        (segment.text.trim() === "" ||
          (last.bold === bold &&
            last.italic === segment.italic &&
            last.underline === segment.underline &&
            last.strike === segment.strike));
      if (same) last.text += segment.text;
      else merged.push({ ...segment, bold });
    }
    return merged
      .map((segment) => {
        let out = escapeText(segment.text);
        if (segment.text.trim() === "") return out;
        if (segment.strike) out = `<s>${out}</s>`;
        if (segment.underline && !segment.href) out = `<u>${out}</u>`;
        if (segment.italic) out = `<em>${out}</em>`;
        if (segment.bold) out = `<strong>${out}</strong>`;
        return segment.href ? `<a href="${escapeAttr(segment.href)}">${out}</a>` : out;
      })
      .join("");
  }

  private textStyles(main: TextStyle, context: Context) {
    const section = context.box?.background ?? WHITE;
    const filled =
      context.fill !== null && Math.abs(luminance(main.color) - luminance(section)) < 0.2;
    const behind = filled ? this.behind(context) : section;
    const color = readable(main.color, behind);
    return [
      filled && `background-color:${hex(behind)}`,
      filled && "padding:8px 12px",
      color && `color:${hex(color)}`,
      `font-size:${Math.min(48, Math.max(12, Math.round(main.size)))}px`,
      main.line !== null && `line-height:${Math.round(main.line * 100) / 100}`,
      Math.abs(main.spacing) >= 0.1 && `letter-spacing:${Math.round(main.spacing * 10) / 10}px`,
    ].filter((style): style is string => Boolean(style));
  }

  private styleAttr(styles: string[]) {
    return styles.length > 0 ? ` style="${styles.join(";")}"` : "";
  }

  private text(run: Segment[], owner: Element, context: Context, out: Block[]) {
    const heading = owner.closest("h1,h2,h3,h4,h5,h6");
    const level = heading ? Math.min(3, Number(heading.tagName[1])) : 0;
    const tag = level > 0 ? `h${level}` : "p";
    const align = this.align(owner);
    const groups: { key: string; main: TextStyle; lines: Segment[][] }[] = [];
    for (const line of this.lines(run)) {
      const main = this.dominant(line);
      if (!main) continue;
      const key = this.styleKey(main);
      const last = groups[groups.length - 1];
      if (last?.key === key) last.lines.push(line);
      else groups.push({ key, main, lines: [line] });
    }
    for (const { main, lines } of groups) {
      const styles = this.textStyles(main, context);
      const bold = main.weight >= 600;
      if (bold !== level > 0) styles.push(`font-weight:${bold ? 700 : 400}`);
      const html = lines.map((line) => this.inline(line, main)).join("<br>");
      this.push(
        out,
        `<${tag}${align === "left" ? "" : ` align="${align}"`}${this.styleAttr(styles)}>${html}</${tag}>`,
        owner,
        context,
      );
    }
  }

  private push(out: Block[], html: string, first: Element, context: Context, last = first) {
    const start = this.inner(first);
    const area = last === first ? start : { ...start, right: this.inner(last).right };
    out.push({ html, box: context.box, area, bleed: false });
  }

  private render(blocks: Block[]) {
    const groups: Block[][] = [];
    for (const block of blocks) {
      const last = groups[groups.length - 1];
      if (last && last[0].box === block.box && last[0].bleed === block.bleed) last.push(block);
      else groups.push([block]);
    }
    return groups
      .map((group, index) => {
        const { box, bleed } = group[0];
        const html = group.map((block) => block.html).join("");
        if (!box) return html;
        const starts = groups[index - 1]?.[0].box !== box;
        const ends = groups[index + 1]?.[0].box !== box;
        const padding = bleed ? "0px" : this.padding(group, box, starts, ends);
        const styles = [
          `background-color:${hex(box.background)}`,
          `padding:${padding}`,
          ...box.border.filter(
            (style) =>
              (starts || !style.startsWith("border-top")) &&
              (ends || !style.startsWith("border-bottom")),
          ),
          starts && ends && box.radius > 0 ? `border-radius:${box.radius}px` : "",
        ].filter(Boolean);
        return `<section style="${styles.join(";")}">${html}</section>`;
      })
      .join("");
  }

  private padding(group: Block[], box: Box, starts: boolean, ends: boolean) {
    const frame = box.element.getBoundingClientRect();
    if (frame.width === 0) return "16px 24px";
    const clamp = (value: number) => Math.round(Math.min(64, Math.max(0, value)));
    const top = starts ? group[0].area.top - frame.top : 8;
    const bottom = ends ? frame.bottom - group[group.length - 1].area.bottom : 8;
    const left = Math.min(...group.map((block) => block.area.left)) - frame.left;
    const right = frame.right - Math.max(...group.map((block) => block.area.right));
    return [top, right, bottom, left].map((side) => `${clamp(side)}px`).join(" ");
  }
}

export function safeDocument(html: string) {
  const parsed = new DOMParser().parseFromString(html, "text/html");
  if (parsed.querySelector("script")) parsed.documentElement.dataset.scripted = "true";
  for (const node of Array.from(parsed.querySelectorAll(UNSAFE))) node.remove();
  const firstSrcsetUrl = (value: string) => {
    const token = value.trim().split(/\s+/)[0] ?? "";
    return token.startsWith("data:") ? token : token.replace(/,+$/, "");
  };
  for (const image of Array.from(parsed.querySelectorAll("img"))) {
    const src = image.getAttribute("src") ?? "";
    if (!src || PLACEHOLDER.test(src)) {
      const lazy =
        LAZY_SOURCES.map((name) => image.getAttribute(name)).find(Boolean) ??
        firstSrcsetUrl(LAZY_SETS.map((name) => image.getAttribute(name)).find(Boolean) ?? "");
      if (lazy) image.setAttribute("src", lazy);
    }
    if (!image.getAttribute("src")) {
      const srcset = image.getAttribute("srcset") ?? "";
      const first = srcset ? firstSrcsetUrl(srcset) : "";
      if (first) image.setAttribute("src", first);
    }
    image.removeAttribute("srcset");
    image.removeAttribute("loading");
  }
  for (const source of Array.from(parsed.querySelectorAll("picture source[srcset]"))) {
    const image = source.parentElement?.querySelector("img");
    if (image && !image.getAttribute("src")) {
      const first = firstSrcsetUrl(source.getAttribute("srcset") ?? "");
      if (first) image.setAttribute("src", first);
    }
  }
  return parsed;
}

export const documentHtml = (parsed: Document) =>
  `<!doctype html>${parsed.documentElement.outerHTML}`;

function reveal(inside: Document) {
  const view = inside.defaultView;
  if (!view) return;
  const scripted = inside.documentElement.dataset.scripted === "true";
  const waiting = Array.from(inside.body.querySelectorAll<HTMLElement>("*")).filter((element) => {
    const style = view.getComputedStyle(element);
    const faded = style.opacity === "0" || (scripted && style.visibility === "hidden");
    if (!faded || style.display === "none") return false;
    if ([style.maxHeight, style.height, style.maxWidth].some((size) => /^[01]px$/.test(size))) {
      return false;
    }
    const animated = style.animationName !== "" && style.animationName !== "none";
    return scripted || animated || element.matches("img") || element.querySelector("img") !== null;
  });
  const still = inside.createElement("style");
  still.textContent = "*,*::before,*::after{animation:none!important;transition:none!important}";
  inside.head.append(still);
  for (const element of waiting) {
    element.style.setProperty("opacity", "1", "important");
    element.style.setProperty("visibility", "visible", "important");
    element.style.setProperty("transform", "none", "important");
  }
}

function pictureReady(image: HTMLImageElement) {
  if (image.complete) return Promise.resolve();
  return new Promise<void>((resolve) => {
    image.addEventListener("load", () => resolve(), { once: true });
    image.addEventListener("error", () => resolve(), { once: true });
  });
}

export async function readHtmlLayout(html: string): Promise<HtmlLayout> {
  const frame = document.createElement("iframe");
  frame.setAttribute("sandbox", "allow-same-origin");
  frame.setAttribute("aria-hidden", "true");
  frame.tabIndex = -1;
  frame.style.cssText = `position:fixed;left:-10000px;top:0;width:${FRAME_WIDTH}px;height:1000px;border:0`;
  document.body.append(frame);
  try {
    const inside = frame.contentDocument;
    if (!inside?.defaultView) throw new Error("Impossibile leggere la proposta HTML.");
    inside.open();
    inside.write(html);
    inside.close();
    reveal(inside);
    await Promise.race([
      Promise.all(Array.from(inside.images).map(pictureReady)),
      new Promise((resolve) => {
        window.setTimeout(resolve, IMAGE_WAIT_MS);
      }),
    ]);
    return new LayoutReader(inside).read();
  } finally {
    frame.remove();
  }
}

export function describeLayout(html: string, title: string, documentName: string) {
  const parsed = new DOMParser().parseFromString(html, "text/html");
  const texts = (selector: string) =>
    Array.from(parsed.querySelectorAll(selector))
      .map((node) => cleanText(node.textContent ?? ""))
      .filter(Boolean);
  const fileName = documentName.replace(/\.[^.]+$/, "");
  const heading = texts("h1")[0] ?? texts("h2,h3")[0];
  const subject = title || heading || texts("p")[0] || fileName;
  const previewText = texts("p").find((text) => text.length >= 20 && text !== subject) ?? "";
  return {
    name: (fileName || subject).slice(0, 120),
    subject: subject.slice(0, 200),
    previewText: previewText.slice(0, 150),
  };
}
