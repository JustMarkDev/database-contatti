import { Extension, Mark, Node, mergeAttributes, type Extensions } from "@tiptap/core";
import Bold from "@tiptap/extension-bold";
import Italic from "@tiptap/extension-italic";
import Strike from "@tiptap/extension-strike";
import Underline from "@tiptap/extension-underline";
import StarterKit from "@tiptap/starter-kit";

const BLOCKS = [
  "paragraph",
  "heading",
  "bulletList",
  "orderedList",
  "listItem",
  "blockquote",
  "horizontalRule",
];

const kept = (name: string) => ({
  default: null,
  parseHTML: (element: HTMLElement) => element.getAttribute(name),
  renderHTML: (attributes: Record<string, unknown>) =>
    attributes[name] ? { [name]: attributes[name] } : {},
});

const Formatting = Extension.create({
  name: "emailFormatting",
  addGlobalAttributes() {
    return [
      { types: BLOCKS, attributes: { align: kept("align"), style: kept("style") } },
      { types: ["link"], attributes: { style: kept("style") } },
    ];
  },
});

const tags = (...names: string[]) => names.map((tag) => ({ tag }));

const Superscript = Mark.create({
  name: "superscript",
  parseHTML: () => tags("sup"),
  renderHTML: () => ["sup", 0],
});

const isPictureSource = (source: string | null) => /^(cid:|https?:\/\/)/i.test(source ?? "");

function pictureAttributes(image: Element, href: string | null) {
  const src = image.getAttribute("src");
  if (!isPictureSource(src)) return false as const;
  return {
    src,
    href,
    alt: image.getAttribute("alt"),
    width: image.getAttribute("width"),
    align: image.getAttribute("align"),
    style: image.getAttribute("style"),
  };
}

const present = (attributes: Record<string, unknown>) =>
  Object.fromEntries(Object.entries(attributes).filter(([, value]) => value !== null));

export type PictureOptions = { resolve: (source: string) => string };

export const Picture = Node.create<PictureOptions>({
  name: "image",
  group: "block",
  atom: true,
  draggable: true,
  addOptions: () => ({ resolve: (source) => source }),
  addAttributes: () => ({
    src: { default: null },
    href: { default: null },
    alt: { default: null },
    width: { default: null },
    align: { default: null },
    style: { default: null },
  }),
  parseHTML: () => [
    {
      tag: "a[href]",
      priority: 100,
      getAttrs: (link) => {
        const image = link.querySelector(":scope > img");
        if (!image || link.textContent?.trim()) return false;
        return pictureAttributes(image, link.getAttribute("href"));
      },
    },
    { tag: "img[src]", getAttrs: (image) => pictureAttributes(image, null) },
  ],
  renderHTML: ({ node }) => {
    const { href, ...attributes } = node.attrs;
    const image = ["img", present(attributes)] as const;
    return href ? ["a", { href }, image] : ["img", present(attributes)];
  },
  addNodeView() {
    return ({ node }) => {
      const image = document.createElement("img");
      for (const [name, value] of Object.entries(present(node.attrs))) {
        if (name !== "href" && name !== "src") image.setAttribute(name, String(value));
      }
      const source = String(node.attrs.src);
      image.dataset.source = source;
      image.src = this.options.resolve(source);
      return { dom: image };
    };
  },
});

export const EmailButton = Node.create({
  name: "button",
  group: "block",
  content: "text*",
  marks: "",
  defining: true,
  addAttributes: () => ({
    href: kept("href"),
    align: kept("align"),
    style: kept("style"),
  }),
  parseHTML: () => [{ tag: "a[data-button]", priority: 100 }],
  renderHTML: ({ HTMLAttributes }) => [
    "a",
    mergeAttributes({ "data-button": "" }, HTMLAttributes),
    0,
  ],
  addKeyboardShortcuts() {
    return {
      Enter: () => {
        const { $from } = this.editor.state.selection;
        if ($from.parent.type.name !== this.name) return false;
        const after = $from.after();
        return this.editor
          .chain()
          .insertContentAt(after, { type: "paragraph" })
          .setTextSelection(after + 1)
          .run();
      },
    };
  },
});

const Columns = Node.create({
  name: "columns",
  group: "block",
  content: "column{2,4}",
  isolating: true,
  addAttributes: () => ({ style: kept("style") }),
  parseHTML: () => tags("div[data-columns]"),
  renderHTML: ({ node, HTMLAttributes }) => [
    "div",
    mergeAttributes({ "data-columns": String(node.childCount) }, HTMLAttributes),
    0,
  ],
});

const Column = Node.create({
  name: "column",
  content: "block+",
  isolating: true,
  addAttributes: () => ({ style: kept("style") }),
  parseHTML: () => tags("div[data-column]"),
  renderHTML: ({ HTMLAttributes }) => [
    "div",
    mergeAttributes({ "data-column": "" }, HTMLAttributes),
    0,
  ],
});

const Section = Node.create({
  name: "section",
  group: "block",
  content: "block+",
  defining: true,
  addAttributes: () => ({ style: kept("style") }),
  parseHTML: () => tags("section"),
  renderHTML: ({ HTMLAttributes }) => ["section", HTMLAttributes, 0],
});

export function emailExtensions(picture: PictureOptions): Extensions {
  return [
    StarterKit.configure({
      bold: false,
      italic: false,
      strike: false,
      underline: false,
      codeBlock: false,
      trailingNode: false,
      heading: { levels: [1, 2, 3] },
      link: {
        openOnClick: false,
        autolink: false,
        HTMLAttributes: { target: null, rel: null, class: null },
      },
    }),
    Bold.extend({ parseHTML: () => tags("strong", "b") }),
    Italic.extend({ parseHTML: () => tags("em", "i") }),
    Strike.extend({ parseHTML: () => tags("s", "del", "strike") }),
    Underline.extend({ parseHTML: () => tags("u") }),
    Superscript,
    Formatting,
    Picture.configure(picture),
    EmailButton,
    Columns,
    Column,
    Section,
  ];
}

export function toEmailHtml(html: string) {
  const document = new DOMParser().parseFromString(html, "text/html");
  for (const item of document.querySelectorAll("li")) {
    const [only] = item.children;
    if (item.children.length === 1 && only.tagName === "P" && only.attributes.length === 0) {
      only.replaceWith(...only.childNodes);
    }
  }
  for (const paragraph of document.querySelectorAll("p")) {
    if (!paragraph.hasChildNodes()) paragraph.append(document.createElement("br"));
  }
  for (const element of document.querySelectorAll("[style]")) {
    element.setAttribute("style", compactStyle(element.getAttribute("style") ?? ""));
  }
  return document.body.innerHTML;
}

const hex = (channel: string) => Number(channel).toString(16).padStart(2, "0");

function compactStyle(style: string) {
  return style
    .replace(
      /rgb\((\d+), (\d+), (\d+)\)/g,
      (_, red, green, blue) => `#${hex(red)}${hex(green)}${hex(blue)}`,
    )
    .split(";")
    .map((declaration) => declaration.trim().replace(/\s*:\s*/, ":"))
    .filter(Boolean)
    .join(";");
}

export function withStyle(style: string | null, property: string, value: string | null) {
  const kept = (style ?? "")
    .split(";")
    .map((declaration) => declaration.trim())
    .filter((declaration) => declaration && declaration.split(":")[0].trim() !== property);
  if (value) kept.push(`${property}:${value}`);
  return kept.length > 0 ? kept.join(";") : null;
}

export function styleValue(style: string | null | undefined, property: string) {
  for (const declaration of (style ?? "").split(";")) {
    const [name, ...value] = declaration.split(":");
    if (name.trim() === property) return value.join(":").trim();
  }
  return "";
}
