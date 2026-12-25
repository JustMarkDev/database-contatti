const DROP = new Set(["SCRIPT", "STYLE", "META", "LINK", "TITLE", "HEAD", "TEMPLATE", "SVG"]);
const BLOCK = new Set([
  "P",
  "DIV",
  "H1",
  "H2",
  "H3",
  "H4",
  "H5",
  "H6",
  "UL",
  "OL",
  "LI",
  "BLOCKQUOTE",
  "TABLE",
  "TBODY",
  "THEAD",
  "TR",
  "TD",
  "TH",
  "SECTION",
  "ARTICLE",
  "HR",
  "IMG",
]);

function escapeText(text: string) {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
}

function escapeAttr(text: string) {
  return escapeText(text).replace(/"/g, "&quot;");
}

function hasBlockChild(element: Element) {
  return Array.from(element.children).some((child) => BLOCK.has(child.tagName));
}

function styleOf(element: Element) {
  return (element.getAttribute("style") ?? "").toLowerCase().replace(/\s+/g, "");
}

function inlineWrap(element: Element, inner: string) {
  const style = styleOf(element);
  let out = inner;
  if (/font-weight:(bold|[6-9]00)/.test(style)) out = `<strong>${out}</strong>`;
  if (style.includes("font-style:italic")) out = `<em>${out}</em>`;
  if (style.includes("text-decoration:underline")) out = `<u>${out}</u>`;
  return out;
}

const KEPT_STYLES = [
  "color",
  "background-color",
  "font-size",
  "font-weight",
  "line-height",
  "letter-spacing",
  "padding",
  "border-radius",
  "border-top-color",
  "text-decoration",
];

function layoutAttrs(element: Element) {
  const style = (element.getAttribute("style") ?? "")
    .split(";")
    .map((declaration) => declaration.split(":").map((part) => part.trim()))
    .filter(
      ([property, value]) =>
        KEPT_STYLES.includes(property.toLowerCase()) && value && !value.includes("("),
    )
    .map(([property, value]) => `${property.toLowerCase()}:${value}`)
    .join(";");
  const align = element.getAttribute("align") ?? "";
  return `${/^(left|center|right)$/.test(align) ? ` align="${align}"` : ""}${
    style ? ` style="${escapeAttr(style)}"` : ""
  }`;
}

function children(node: Node, layout: boolean): string {
  return Array.from(node.childNodes)
    .map((child) => convert(child, layout))
    .join("");
}

function convert(node: Node, layout: boolean): string {
  if (node.nodeType === 3) return escapeText(node.textContent ?? "");
  if (node.nodeType !== 1) return "";
  const element = node as Element;
  const tag = element.tagName.toUpperCase();
  if (DROP.has(tag)) return "";
  const inner = () => children(element, layout);
  const attrs = layout ? layoutAttrs(element) : "";
  switch (tag) {
    case "BR":
      return "<br>";
    case "HR":
      return `<hr${attrs}>`;
    case "IMG": {
      const src = element.getAttribute("src") ?? "";
      if (!/^(https?:\/\/|data:image\/)/i.test(src)) return "";
      const alt = element.getAttribute("alt") ?? "";
      const width = element.getAttribute("width") ?? "";
      const size = layout && /^\d+%?$/.test(width) ? ` width="${width}"` : "";
      return `<img src="${escapeAttr(src)}" alt="${escapeAttr(alt)}"${size}${attrs}>`;
    }
    case "A": {
      const href = element.getAttribute("href") ?? "";
      const body = inner();
      return /^(https?:|mailto:|tel:)/i.test(href)
        ? `<a${layout && element.hasAttribute("data-button") ? " data-button" : ""} href="${escapeAttr(href)}"${attrs}>${body}</a>`
        : body;
    }
    case "H1":
    case "H2":
    case "H3":
      return `<${tag.toLowerCase()}${attrs}>${inner()}</${tag.toLowerCase()}>`;
    case "H4":
    case "H5":
    case "H6":
      return `<h3>${inner()}</h3>`;
    case "UL":
    case "OL":
    case "LI":
    case "BLOCKQUOTE":
      return `<${tag.toLowerCase()}${attrs}>${inner()}</${tag.toLowerCase()}>`;
    case "B":
    case "STRONG": {
      const body = inner();
      return /font-weight:(normal|[1-4]00)/.test(styleOf(element)) || !body.trim()
        ? body
        : `<strong>${body}</strong>`;
    }
    case "I":
    case "EM": {
      const body = inner();
      return body.trim() ? `<em>${body}</em>` : body;
    }
    case "U":
      return `<u>${inner()}</u>`;
    case "SPAN":
    case "FONT": {
      const body = inner();
      if (!body.trim()) return body;
      const wrapped = inlineWrap(element, body);
      return attrs.includes("color:") ? `<span${attrs}>${wrapped}</span>` : wrapped;
    }
    case "P":
    case "DIV":
    case "TD":
    case "TH":
    case "SECTION":
    case "ARTICLE":
    case "HEADER":
    case "FOOTER":
    case "MAIN":
      if (layout && tag === "SECTION") return `<section${attrs}>${inner()}</section>`;
      if (layout && element.hasAttribute("data-columns")) {
        return `<div data-columns="${element.children.length}">${inner()}</div>`;
      }
      if (layout && element.hasAttribute("data-column")) {
        return `<div data-column${attrs}>${inner()}</div>`;
      }
      return hasBlockChild(element) ? inner() : `<p${attrs}>${inner()}</p>`;
    default:
      return inner();
  }
}

export function cleanPastedHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  return children(doc.body, false)
    .replace(/<p>(\s|&nbsp;|<br>)*<\/p>/g, "")
    .replace(/\s+/g, (space) => (space.includes("\n") ? "\n" : " "))
    .trim();
}

export function cleanDocumentHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  let loose: HTMLElement | null = null;
  for (const node of Array.from(doc.body.childNodes)) {
    if (node.nodeType === 1 && BLOCK.has((node as Element).tagName)) {
      loose = null;
    } else {
      if (!loose) {
        loose = doc.createElement("p");
        node.before(loose);
      }
      loose.append(node);
    }
  }
  return children(doc.body, true)
    .replace(/<(p|h[1-3])[^>]*>(\s|&nbsp;|\u00a0|<br>)*<\/\1>/g, "")
    .trim();
}

export function needsRichMessage(text: string, html: string) {
  return (
    text.trim().length > 280 ||
    /<(img|h[1-3]|ul|ol|strong|em|a|blockquote)\b/i.test(html) ||
    (html.match(/<p>/g)?.length ?? 0) > 2
  );
}

export function plainTextToHtml(text: string): string {
  return text
    .split(/\n\s*\n/)
    .map((paragraph) => paragraph.trim())
    .filter(Boolean)
    .map((paragraph) => `<p>${escapeText(paragraph).replace(/\n/g, "<br>")}</p>`)
    .join("");
}
