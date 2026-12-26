import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Editor } from "@tiptap/react";
import { afterEach, beforeAll, describe, expect, it, vi } from "vite-plus/test";
import { EmailVisualEditor } from "./EmailVisualEditor";

vi.mock("../api/email", () => ({
  emailImageData: vi.fn(() => Promise.resolve({ "cid:a": "data:image/png;base64,AA==" })),
}));

const HTML = [
  '<h1 align="center" style="color:#c00000">Titolo</h1>',
  '<img src="cid:a" alt="Foto" width="100%">',
  "<p>Primo <strong>paragrafo</strong><br>a capo</p>",
  '<ul><li>Uno</li><li><a href="https://example.com">Due</a></li></ul>',
  '<div data-columns="2"><div data-column=""><p>Sinistra</p></div><div data-column=""><p>Destra</p></div></div>',
  '<section style="background-color:#f3f4f6;padding:24px"><p>Riquadro</p></section>',
  '<a data-button="" href="https://example.com" align="center">Prenota</a>',
].join("");

function show(html: string, onAddImage = () => Promise.resolve(null)) {
  const onChange = vi.fn<(next: string) => void>();
  render(
    <EmailVisualEditor
      html={html}
      attachments={["1"]}
      onChange={onChange}
      onAddImage={onAddImage}
    />,
  );
  const page = screen.getByRole("textbox", { name: "Testo dell'email" });
  const editor = (page as HTMLElement & { editor: Editor }).editor;
  return { editor, page, onChange };
}

const lastHtml = (onChange: ReturnType<typeof show>["onChange"]) => onChange.mock.lastCall?.[0];

describe("EmailVisualEditor", () => {
  beforeAll(() => {
    const rects = () => [] as unknown as DOMRectList;
    Object.assign(Range.prototype, {
      getClientRects: rects,
      getBoundingClientRect: () => new DOMRect(),
    });
    Object.assign(Text.prototype, { getClientRects: rects });
  });
  afterEach(cleanup);

  it("changes only what was edited and keeps the email structure", () => {
    const { editor, onChange } = show(HTML);
    expect(onChange).not.toHaveBeenCalled();
    editor.commands.insertContentAt({ from: 1, to: 7 }, "Nuovo");
    expect(lastHtml(onChange)).toBe(HTML.replace("Titolo", "Nuovo"));
  });

  it("formats the selected words from the toolbar", () => {
    const { editor, onChange } = show("<p>Ciao mondo</p>");
    editor.commands.setTextSelection({ from: 1, to: 5 });
    fireEvent.click(screen.getByRole("button", { name: "Corsivo" }));
    expect(lastHtml(onChange)).toBe("<p><em>Ciao</em> mondo</p>");
  });

  it("styles the whole paragraph with colour, size and alignment", () => {
    const { onChange } = show("<p>Ciao</p>");
    fireEvent.click(screen.getByRole("button", { name: "Centra" }));
    fireEvent.click(screen.getByRole("button", { name: "Colore Blu" }));
    fireEvent.change(screen.getByLabelText("Dimensione del testo"), { target: { value: "24px" } });
    expect(lastHtml(onChange)).toBe(
      '<p align="center" style="color:#1d4ed8;font-size:24px">Ciao</p>',
    );
  });

  it("adds a button with a completed address", () => {
    const { onChange } = show("<p>Ciao</p>");
    fireEvent.click(screen.getByRole("button", { name: "Pulsante" }));
    fireEvent.change(screen.getByLabelText("Indirizzo del pulsante"), {
      target: { value: "esempio.it" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Conferma" }));
    expect(lastHtml(onChange)).toContain(
      '<a data-button="" href="https://esempio.it" align="center">Scopri di più</a>',
    );
  });

  it("shows uploaded pictures without writing their data into the email", async () => {
    const { editor, page, onChange } = show('<img src="cid:a"><p>Ciao</p>');
    await vi.waitFor(() =>
      expect(page.querySelector("img[data-source]")?.getAttribute("src")).toMatch(/^data:/),
    );
    editor.commands.setNodeSelection(0);
    fireEvent.click(await screen.findByRole("button", { name: "Larghezza 50%" }));
    expect(lastHtml(onChange)).toBe('<img src="cid:a" width="50%"><p>Ciao</p>');
  });

  it("inserts a picture chosen from the computer", async () => {
    const image = { attachmentId: "2", src: "cid:b", name: "duomo.jpg" };
    const { onChange } = show("<p>Ciao</p>", () => Promise.resolve(image as never));
    fireEvent.click(screen.getByRole("button", { name: "Inserisci immagine" }));
    await vi.waitFor(() =>
      expect(lastHtml(onChange)).toContain('<img src="cid:b" alt="duomo" width="100%">'),
    );
  });

  it("drops what the email cannot contain", () => {
    const { editor, page, onChange } = show(
      '<div><span style="x:y">Ciao</span></div><script>x()</script><p onclick="x()">Due</p>',
    );
    expect(page.querySelector("script")).toBeNull();
    editor.commands.insertContentAt(1, "!");
    expect(lastHtml(onChange)).toBe("<p>!Ciao</p><p>Due</p>");
  });
});
