import { afterEach, describe, expect, it } from "vite-plus/test";
import { userEvent } from "vite-plus/test/browser";
import { cleanup, render } from "vitest-browser-react";
import { MultiFilter } from "./MultiFilter";

const trigger = async (include: string[], exclude: string[]) => {
  const screen = await render(
    <MultiFilter label="Regione" value={{ include, exclude }} onChange={() => {}} />,
  );
  return screen.getByRole("button");
};

describe("MultiFilter chip", () => {
  afterEach(cleanup);

  it("shows only the label when nothing is selected", async () => {
    const button = await trigger([], []);
    await expect.element(button).toHaveTextContent("Regione");
    await expect.element(button).not.toHaveTextContent("inclus");
    await expect.element(button).not.toHaveTextContent("esclus");
  });

  it("summarises only the non-empty include/exclude counts", async () => {
    const button = await trigger(["Lombardia", "Piemonte"], []);
    await expect.element(button).toHaveTextContent("Regione2 inclusi");
  });

  it("lists both counts when both are set", async () => {
    const button = await trigger(["Lombardia"], ["Lazio"]);
    await expect.element(button).toHaveTextContent("Regione1 incluso, 1 escluso");
  });
});

describe("MultiFilter draft", () => {
  afterEach(cleanup);

  it("commits once on close, not on every toggle", async () => {
    const calls: unknown[] = [];
    const screen = await render(
      <MultiFilter
        label="Regione"
        options={[
          { value: "Lazio", count: 1 },
          { value: "Lombardia", count: 2 },
        ]}
        onChange={(next) => calls.push(next)}
      />,
    );
    await screen.getByRole("button", { name: /Regione/ }).click();
    await screen.getByText("Lazio").click();
    await screen.getByText("Lombardia").click();
    await screen.getByText("Lombardia").click();
    expect(calls).toHaveLength(0);
    await userEvent.keyboard("{Escape}");
    await expect.poll(() => calls).toEqual([{ include: ["Lazio"], exclude: ["Lombardia"] }]);
  });
});
