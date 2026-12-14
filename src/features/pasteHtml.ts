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

function children(node: Node): string {
  return Array.from(node.childNodes).map(convert).join("");
}

function convert(node: Node): string {
  if (node.nodeType === 3) return escapeText(node.textContent ?? "");
  if (node.nodeType !== 1) return "";
  const element = node as Element;
  const tag = element.tagName.toUpperCase();
  if (DROP.has(tag)) return "";
  const inner = () => children(element);
  switch (tag) {
    case "BR":
      return "<br>";
    case "HR":
      return "<hr>";
    case "IMG": {
      const src = element.getAttribute("src") ?? "";
      if (!/^(https?:\/\/|data:image\/)/i.test(src)) return "";
      const alt = element.getAttribute("alt") ?? "";
      return `<img src="${escapeAttr(src)}" alt="${escapeAttr(alt)}">`;
    }
    case "A": {
      const href = element.getAttribute("href") ?? "";
      const body = inner();
      return /^(https?:|mailto:|tel:)/i.test(href)
        ? `<a href="${escapeAttr(href)}">${body}</a>`
        : body;
    }
    case "H1":
    case "H2":
    case "H3":
      return `<${tag.toLowerCase()}>${inner()}</${tag.toLowerCase()}>`;
    case "H4":
    case "H5":
    case "H6":
      return `<h3>${inner()}</h3>`;
    case "UL":
    case "OL":
    case "LI":
    case "BLOCKQUOTE":
      return `<${tag.toLowerCase()}>${inner()}</${tag.toLowerCase()}>`;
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
      return body.trim() ? inlineWrap(element, body) : body;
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
      return hasBlockChild(element) ? inner() : `<p>${inner()}</p>`;
    default:
      return inner();
  }
}

export function cleanPastedHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  return children(doc.body)
    .replace(/<p>(\s|&nbsp;|<br>)*<\/p>/g, "")
    .replace(/\s+/g, (space) => (space.includes("\n") ? "\n" : " "))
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
