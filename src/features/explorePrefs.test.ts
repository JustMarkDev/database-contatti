import { afterEach, describe, expect, it } from "vite-plus/test";
import { PAGES_PER_SITE_OPTIONS, loadExplorePrefs, saveExplorePrefs } from "./explorePrefs";

afterEach(() => localStorage.clear());

describe("explorePrefs", () => {
  it("reads as many pages per site as allowed by default", () => {
    expect(loadExplorePrefs()).toEqual({
      pagesPerSite: Math.max(...PAGES_PER_SITE_OPTIONS),
      pdfsPerSite: 0,
    });
  });

  it("keeps the PDF choice saved before it stopped being school-only", () => {
    localStorage.setItem("explore_prefs", JSON.stringify({ pagesPerSite: 4, schoolPdfs: 2 }));
    expect(loadExplorePrefs()).toEqual({ pagesPerSite: 4, pdfsPerSite: 2 });
  });

  it("round-trips saved values and ignores unknown ones", () => {
    saveExplorePrefs({ pagesPerSite: 2, pdfsPerSite: 1 });
    expect(loadExplorePrefs()).toEqual({ pagesPerSite: 2, pdfsPerSite: 1 });
    localStorage.setItem("explore_prefs", JSON.stringify({ pagesPerSite: 99, pdfsPerSite: 9 }));
    expect(loadExplorePrefs()).toEqual({
      pagesPerSite: Math.max(...PAGES_PER_SITE_OPTIONS),
      pdfsPerSite: 0,
    });
  });
});
