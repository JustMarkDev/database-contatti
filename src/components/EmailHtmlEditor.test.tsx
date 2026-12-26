import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { EmailHtmlEditor } from "./EmailHtmlEditor";

vi.mock("../api/email", () => ({
  formatEmailHtml: vi.fn((html: string) => Promise.resolve(html)),
}));

vi.mock("react-simple-code-editor", () => {
  const Editor = ({ value, preClassName }: { value: string; preClassName?: string }) => (
    <pre className={preClassName}>{value}</pre>
  );
  return { default: { default: Editor } };
});

describe("EmailHtmlEditor", () => {
  afterEach(cleanup);

  it("renders the editor when the module exposes a nested default", async () => {
    render(<EmailHtmlEditor html="<p>Ciao</p>" onChange={() => undefined} />);
    expect(await screen.findByText("<p>Ciao</p>")).toBeVisible();
    expect(await screen.findByRole("button", { name: "Formatta" })).toBeVisible();
  });
});
