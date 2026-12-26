import {
  Delete02Icon,
  Image01Icon,
  LayoutTwoColumnIcon,
  LeftToRightListBulletIcon,
  LeftToRightListNumberIcon,
  Link01Icon,
  QuoteUpIcon,
  Redo02Icon,
  SolidLine01Icon,
  SquareIcon,
  TextAlignCenterIcon,
  TextAlignLeftIcon,
  TextAlignRightIcon,
  TextBoldIcon,
  TextItalicIcon,
  TextStrikethroughIcon,
  TextUnderlineIcon,
  TouchInteraction01Icon,
  Undo02Icon,
} from "@hugeicons/core-free-icons";
import { HugeiconsIcon, type IconSvgElement } from "@hugeicons/react";
import { EditorContent, useEditor, useEditorState, type Editor } from "@tiptap/react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { emailImageData } from "../api/email";
import { emailExtensions, styleValue, toEmailHtml, withStyle } from "../features/emailSchema";
import type { EmailImage } from "../types";

const PARAGRAPH_STYLES = [
  ["p", "Normale"],
  ["1", "Titolo"],
  ["2", "Sottotitolo"],
  ["3", "Intestazione"],
] as const;
const SIZES = ["14px", "16px", "18px", "20px", "24px", "28px", "32px", "40px"];
const COLORS = [
  ["#111827", "Nero"],
  ["#6b7280", "Grigio"],
  ["#b91c1c", "Rosso"],
  ["#c2410c", "Arancio"],
  ["#15803d", "Verde"],
  ["#1d4ed8", "Blu"],
  ["#7e22ce", "Viola"],
] as const;
const WIDTHS = ["25%", "50%", "75%", "100%"];
const BOX_STYLE = "background-color:#f3f4f6;padding:24px;border-radius:12px";

type Address = { kind: "link" | "button"; value: string };

function completeAddress(value: string) {
  const address = value.trim();
  if (!address || /^(https?:|mailto:|tel:)/i.test(address)) return address;
  return address.includes("@") && !address.includes("/")
    ? `mailto:${address}`
    : `https://${address}`;
}

function setBlockAttribute(
  editor: Editor,
  change: (attributes: Record<string, string | null>) => Record<string, string | null>,
) {
  editor
    .chain()
    .focus()
    .command(({ tr, state }) => {
      const { from, to } = state.selection;
      state.doc.nodesBetween(from, to, (node, position) => {
        if (!node.isTextblock && node.type.name !== "image") return;
        tr.setNodeMarkup(position, undefined, { ...node.attrs, ...change(node.attrs) });
      });
      return true;
    })
    .run();
}

function toolbarState(editor: Editor) {
  const selected = ["image", "button", "heading"].find((type) => editor.isActive(type));
  const block = editor.getAttributes(selected ?? "paragraph") as Record<string, string | null>;
  const active = (name: string) => editor.isActive(name);
  return {
    align: block.align,
    style: block.style,
    width: block.width,
    pictureLink: block.href,
    linkHref: editor.getAttributes("link").href as string | undefined,
    buttonHref: editor.getAttributes("button").href as string | undefined,
    level: ["1", "2", "3"].find((level) => editor.isActive("heading", { level: Number(level) })),
    canUndo: editor.can().undo(),
    canRedo: editor.can().redo(),
    picture: active("image"),
    button: active("button"),
    bold: active("bold"),
    italic: active("italic"),
    underline: active("underline"),
    strike: active("strike"),
    link: active("link"),
    bulletList: active("bulletList"),
    orderedList: active("orderedList"),
    blockquote: active("blockquote"),
    section: active("section"),
    column: active("column"),
  };
}

function Tool({
  label,
  icon,
  active,
  disabled,
  onClick,
  children,
}: {
  label: string;
  icon?: IconSvgElement;
  active?: boolean;
  disabled?: boolean;
  onClick: () => void;
  children?: ReactNode;
}) {
  return (
    <button
      type="button"
      className="email-word-tool"
      aria-label={label}
      aria-pressed={active}
      title={label}
      disabled={disabled}
      onMouseDown={(event) => event.preventDefault()}
      onClick={onClick}
    >
      {icon && <HugeiconsIcon icon={icon} size={16} strokeWidth={1.8} />}
      {children}
    </button>
  );
}

function Toolbar({
  editor,
  onAddress,
  onPickImage,
}: {
  editor: Editor;
  onAddress: (address: Address) => void;
  onPickImage: () => void;
}) {
  const state = useEditorState({ editor, selector: ({ editor }) => toolbarState(editor) });
  const { picture, level } = state;
  const nested = state.column || state.section;
  const link = () =>
    onAddress({ kind: "link", value: (picture ? state.pictureLink : state.linkHref) ?? "" });
  const align = (value: string) =>
    setBlockAttribute(editor, () => ({ align: value === "left" ? null : value }));
  const paint = (property: string, value: string) =>
    setBlockAttribute(editor, ({ style }) => ({
      style: withStyle(style, property, value || null),
    }));

  return (
    <div className="email-word-bar" role="toolbar" aria-label="Formattazione">
      <div className="email-word-group">
        <Tool
          label="Annulla"
          icon={Undo02Icon}
          disabled={!state.canUndo}
          onClick={() => editor.chain().focus().undo().run()}
        />
        <Tool
          label="Ripeti"
          icon={Redo02Icon}
          disabled={!state.canRedo}
          onClick={() => editor.chain().focus().redo().run()}
        />
      </div>
      <div className="email-word-group">
        <select
          aria-label="Stile del paragrafo"
          value={level ?? "p"}
          disabled={picture}
          onChange={(event) => {
            const value = event.target.value;
            const chain = editor.chain().focus();
            if (value === "p") chain.setParagraph().run();
            else chain.setHeading({ level: Number(value) as 1 | 2 | 3 }).run();
          }}
        >
          {PARAGRAPH_STYLES.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </select>
        <select
          aria-label="Dimensione del testo"
          value={styleValue(state.style, "font-size")}
          disabled={picture}
          onChange={(event) => paint("font-size", event.target.value)}
        >
          <option value="">Auto</option>
          {SIZES.map((size) => (
            <option key={size} value={size}>
              {size.replace("px", "")}
            </option>
          ))}
        </select>
      </div>
      <div className="email-word-group">
        <Tool
          label="Grassetto"
          icon={TextBoldIcon}
          active={state.bold}
          onClick={() => editor.chain().focus().toggleBold().run()}
        />
        <Tool
          label="Corsivo"
          icon={TextItalicIcon}
          active={state.italic}
          onClick={() => editor.chain().focus().toggleItalic().run()}
        />
        <Tool
          label="Sottolineato"
          icon={TextUnderlineIcon}
          active={state.underline}
          onClick={() => editor.chain().focus().toggleUnderline().run()}
        />
        <Tool
          label="Barrato"
          icon={TextStrikethroughIcon}
          active={state.strike}
          onClick={() => editor.chain().focus().toggleStrike().run()}
        />
      </div>
      <div className="email-word-group" role="group" aria-label="Colore del paragrafo">
        {COLORS.map(([color, name]) => (
          <Tool key={color} label={`Colore ${name}`} onClick={() => paint("color", color)}>
            <span className="email-word-swatch" style={{ background: color }} />
          </Tool>
        ))}
        <input
          type="color"
          aria-label="Altro colore"
          title="Altro colore"
          value={styleValue(state.style, "color") || "#111827"}
          onChange={(event) => paint("color", event.target.value)}
        />
      </div>
      <div className="email-word-group">
        <Tool
          label="Allinea a sinistra"
          icon={TextAlignLeftIcon}
          active={!state.align || state.align === "left"}
          onClick={() => align("left")}
        />
        <Tool
          label="Centra"
          icon={TextAlignCenterIcon}
          active={state.align === "center"}
          onClick={() => align("center")}
        />
        <Tool
          label="Allinea a destra"
          icon={TextAlignRightIcon}
          active={state.align === "right"}
          onClick={() => align("right")}
        />
      </div>
      <div className="email-word-group">
        <Tool
          label="Elenco puntato"
          icon={LeftToRightListBulletIcon}
          active={state.bulletList}
          onClick={() => editor.chain().focus().toggleBulletList().run()}
        />
        <Tool
          label="Elenco numerato"
          icon={LeftToRightListNumberIcon}
          active={state.orderedList}
          onClick={() => editor.chain().focus().toggleOrderedList().run()}
        />
        <Tool
          label="Citazione"
          icon={QuoteUpIcon}
          active={state.blockquote}
          onClick={() => editor.chain().focus().toggleBlockquote().run()}
        />
      </div>
      <div className="email-word-group">
        <Tool label="Link" icon={Link01Icon} active={state.link} onClick={link} />
        <Tool label="Inserisci immagine" icon={Image01Icon} onClick={onPickImage} />
        <Tool
          label="Pulsante"
          icon={TouchInteraction01Icon}
          active={state.button}
          onClick={() => onAddress({ kind: "button", value: state.buttonHref ?? "" })}
        />
        <Tool
          label="Linea di separazione"
          icon={SolidLine01Icon}
          onClick={() => editor.chain().focus().setHorizontalRule().run()}
        />
        <Tool
          label="Due colonne"
          icon={LayoutTwoColumnIcon}
          disabled={nested}
          onClick={() =>
            editor
              .chain()
              .focus()
              .insertContent({
                type: "columns",
                content: [1, 2].map(() => ({ type: "column", content: [{ type: "paragraph" }] })),
              })
              .run()
          }
        />
        <Tool
          label="Riquadro colorato"
          icon={SquareIcon}
          active={state.section}
          disabled={state.column}
          onClick={() => {
            const chain = editor.chain().focus();
            if (editor.isActive("section")) chain.lift("section").run();
            else chain.wrapIn("section", { style: BOX_STYLE }).run();
          }}
        />
      </div>
      {picture && (
        <div className="email-word-group" role="group" aria-label="Immagine">
          {WIDTHS.map((width) => (
            <Tool
              key={width}
              label={`Larghezza ${width}`}
              active={state.width === width}
              onClick={() => setBlockAttribute(editor, () => ({ width }))}
            >
              {width}
            </Tool>
          ))}
          <Tool
            label="Elimina immagine"
            icon={Delete02Icon}
            onClick={() => editor.chain().focus().deleteSelection().run()}
          />
        </div>
      )}
    </div>
  );
}

function applyAddress(editor: Editor, { kind, value }: Address) {
  const href = completeAddress(value);
  const chain = editor.chain().focus();
  if (kind === "button") {
    if (editor.isActive("button")) chain.updateAttributes("button", { href }).run();
    else if (href) {
      chain
        .insertContent({
          type: "button",
          attrs: { href, align: "center" },
          content: [{ type: "text", text: "Scopri di più" }],
        })
        .run();
    }
  } else if (editor.isActive("image")) {
    setBlockAttribute(editor, () => ({ href: href || null }));
  } else if (!href) {
    chain.extendMarkRange("link").unsetLink().run();
  } else if (editor.state.selection.empty && !editor.isActive("link")) {
    chain
      .insertContent({
        type: "text",
        text: value.trim(),
        marks: [{ type: "link", attrs: { href } }],
      })
      .run();
  } else {
    chain.extendMarkRange("link").setLink({ href }).run();
  }
}

export function EmailVisualEditor({
  html,
  attachments,
  onChange,
  onAddImage,
}: {
  html: string;
  attachments: string[];
  onChange: (html: string) => void;
  onAddImage: () => Promise<EmailImage | null>;
}) {
  const change = useRef(onChange);
  change.current = onChange;
  const written = useRef(html);
  const pictures = useRef<Record<string, string>>({});
  const [address, setAddress] = useState<Address | null>(null);
  const [extensions] = useState(() =>
    emailExtensions({
      resolve: (source) => (source.startsWith("cid:") ? (pictures.current[source] ?? "") : source),
    }),
  );
  const editor = useEditor({
    extensions,
    content: html,
    editorProps: {
      attributes: {
        class: "email-word-page",
        role: "textbox",
        "aria-label": "Testo dell'email",
        "aria-multiline": "true",
      },
      handleDOMEvents: {
        click: (_view, event) => {
          if ((event.target as Element).closest("a")) event.preventDefault();
          return false;
        },
      },
    },
    onUpdate: ({ editor }) => {
      written.current = toEmailHtml(editor.getHTML());
      change.current(written.current);
    },
  });

  useEffect(() => {
    if (!editor || html === written.current) return;
    written.current = html;
    editor.commands.setContent(html, { emitUpdate: false });
  }, [editor, html]);

  const attached = attachments.join(",");
  useEffect(() => {
    if (!editor || !attached) return;
    let current = true;
    emailImageData(attached.split(",")).then(
      (data) => {
        if (!current) return;
        pictures.current = data;
        for (const image of editor.view.dom.querySelectorAll("img[data-source]")) {
          const source = data[image.getAttribute("data-source") ?? ""];
          if (source) image.setAttribute("src", source);
        }
      },
      () => undefined,
    );
    return () => {
      current = false;
    };
  }, [editor, attached]);

  if (!editor) return null;

  async function pickImage() {
    const image = await onAddImage();
    if (!image || !editor) return;
    editor
      .chain()
      .focus()
      .insertContent({
        type: "image",
        attrs: { src: image.src, alt: image.name.replace(/\.[^.]+$/, ""), width: "100%" },
      })
      .run();
  }

  return (
    <div className="email-word">
      <Toolbar editor={editor} onAddress={setAddress} onPickImage={() => void pickImage()} />
      {address && (
        <form
          className="email-word-address"
          onSubmit={(event) => {
            event.preventDefault();
            applyAddress(editor, address);
            setAddress(null);
          }}
        >
          <input
            aria-label={address.kind === "button" ? "Indirizzo del pulsante" : "Indirizzo del link"}
            placeholder="https://www.esempio.it oppure nome@esempio.it"
            autoFocus
            value={address.value}
            onChange={(event) => setAddress({ ...address, value: event.target.value })}
          />
          <button type="submit">Conferma</button>
          <button type="button" onClick={() => setAddress(null)}>
            Chiudi
          </button>
        </form>
      )}
      <div className="email-word-desk">
        <EditorContent editor={editor} />
      </div>
    </div>
  );
}
