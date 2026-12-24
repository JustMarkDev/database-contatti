import { describe, expect, it, vi } from "vite-plus/test";
import { mailPicture, mailPictures, proposalPage } from "./proposalImages";

const PNG = "data:image/png;base64,iVBORw0KGgo=";

function reader(files: Record<string, string>) {
  return {
    file: vi.fn(async (reference: string) => {
      const content = files[reference];
      if (content === undefined) return null;
      return {
        kind: content.startsWith("data:") ? ("image" as const) : ("style" as const),
        content,
      };
    }),
    download: vi.fn(async (_url: string): Promise<string> => {
      throw new Error("offline");
    }),
  };
}

describe("proposalPage", () => {
  it("reads references the way a browser does", async () => {
    const files = reader({ "img/a.png": PNG, "città d'arte.png": PNG, "b.png": PNG });
    const { page, missing } = await proposalPage(
      `<img src=img/a.png><img alt="prima > dopo" src="citt&agrave; d&#39;arte.png">
       <img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" data-src="b.png">`,
      files,
    );
    expect(missing).toEqual([]);
    expect(page.querySelectorAll(`img[src="${PNG}"]`)).toHaveLength(3);
  });

  it("resolves CSS pictures from the folder of their stylesheet", async () => {
    const files = reader({
      "css/stile.css":
        ".hero{background:url(../img/a.png)} .x{background:url('https://a.test/b.png')}",
      "css/../img/a.png": PNG,
    });
    const { page, missing } = await proposalPage(
      '<link rel="stylesheet" media="screen" href="css/stile.css?v=2"><link rel="stylesheet" href="css/stile.css"><p>Ciao</p>',
      files,
    );
    expect(page.querySelector("style")?.textContent).toContain(`url("${PNG}")`);
    expect(missing).toEqual(["b.png"]);
  });

  it("names what it could not find and never leaves a broken picture", async () => {
    const { page, missing } = await proposalPage(
      '<img src="foto/la%20classe.jpg?v=1"><img src="https://a.test/logo.png"><style>@font-face{src:url(a.woff2)}</style>',
      reader({}),
    );
    expect(missing).toEqual(["la classe.jpg", "logo.png"]);
    expect(page.querySelector("img")).toBeNull();
  });
});

describe("mailPicture", () => {
  it("leaves light pictures alone", async () => {
    expect(await mailPicture(PNG)).toBe(PNG);
    expect(await mailPictures(`<p>a</p><img src="${PNG}">`)).toBe(`<p>a</p><img src="${PNG}">`);
  });
});
