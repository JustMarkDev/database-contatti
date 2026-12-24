const KEY = "explore_prefs";
export const PAGES_PER_SITE_OPTIONS = [1, 2, 3, 4, 5, 6];
export const PDFS_PER_SITE_OPTIONS = [0, 1, 2, 3, 5, 10];

export type ExplorePrefs = { pagesPerSite: number; pdfsPerSite: number };

const DEFAULTS: ExplorePrefs = {
  pagesPerSite: PAGES_PER_SITE_OPTIONS[PAGES_PER_SITE_OPTIONS.length - 1],
  pdfsPerSite: 0,
};

export function loadExplorePrefs(): ExplorePrefs {
  try {
    const parsed = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    const pdfs = parsed.pdfsPerSite ?? parsed.schoolPdfs;
    return {
      pagesPerSite: PAGES_PER_SITE_OPTIONS.includes(parsed.pagesPerSite)
        ? parsed.pagesPerSite
        : DEFAULTS.pagesPerSite,
      pdfsPerSite: PDFS_PER_SITE_OPTIONS.includes(pdfs) ? pdfs : DEFAULTS.pdfsPerSite,
    };
  } catch {
    return DEFAULTS;
  }
}

export function saveExplorePrefs(prefs: ExplorePrefs) {
  localStorage.setItem(KEY, JSON.stringify(prefs));
}

export function restoreExplorePrefs(stored: {
  pagesPerSite: number | null;
  pdfsPerSite: number | null;
}) {
  if (localStorage.getItem(KEY) !== null) return;
  if (stored.pagesPerSite === null && stored.pdfsPerSite === null) return;
  saveExplorePrefs({
    pagesPerSite: stored.pagesPerSite ?? DEFAULTS.pagesPerSite,
    pdfsPerSite: stored.pdfsPerSite ?? DEFAULTS.pdfsPerSite,
  });
}
