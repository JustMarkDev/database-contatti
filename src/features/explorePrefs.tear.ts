import { assert, choice, expect, host, test, type Choice } from "@anomaly/tear/mbt";
import {
  PAGES_PER_SITE_OPTIONS,
  PDFS_PER_SITE_OPTIONS,
  loadExplorePrefs,
  saveExplorePrefs,
  type ExplorePrefs,
} from "./explorePrefs";
import { MemoryStorage } from "../test/memoryStorage";

type Act = { op: "save"; pagesPerSite: number; pdfsPerSite: number } | { op: "clear" };

const prefs = host<MemoryStorage, Act, ExplorePrefs, ExplorePrefs>({
  open: () => {
    const storage = new MemoryStorage();
    globalThis.localStorage = storage as unknown as Storage;
    return storage;
  },
  act: (storage, action) => {
    globalThis.localStorage = storage as unknown as Storage;
    if (action.op === "save") {
      saveExplorePrefs({ pagesPerSite: action.pagesPerSite, pdfsPerSite: action.pdfsPerSite });
    } else {
      storage.clear();
    }
    return loadExplorePrefs();
  },
  observe: (storage) => {
    globalThis.localStorage = storage as unknown as Storage;
    return loadExplorePrefs();
  },
});

export default test<Act, { saved: ExplorePrefs }, { prefs: typeof prefs }>({
  id: "explore-prefs",
  maxSteps: 10,
  hosts: { prefs },
  state: () => ({ saved: { pagesPerSite: 6, pdfsPerSite: 0 } }),
  choices(w): Choice<Act>[] {
    const pages = PAGES_PER_SITE_OPTIONS[w.step % PAGES_PER_SITE_OPTIONS.length];
    const pdfs = PDFS_PER_SITE_OPTIONS[w.step % PDFS_PER_SITE_OPTIONS.length];
    return [
      choice<Act>({ op: "save", pagesPerSite: pages, pdfsPerSite: pdfs }, 2),
      choice<Act>({ op: "save", pagesPerSite: 7, pdfsPerSite: pdfs }),
      choice<Act>({ op: "save", pagesPerSite: pages, pdfsPerSite: 3 }),
      choice<Act>({ op: "clear" }),
    ];
  },
  act(w, action) {
    if (action.op === "save") {
      w.state.saved = {
        pagesPerSite: PAGES_PER_SITE_OPTIONS.includes(action.pagesPerSite)
          ? action.pagesPerSite
          : 6,
        pdfsPerSite: PDFS_PER_SITE_OPTIONS.includes(action.pdfsPerSite) ? action.pdfsPerSite : 0,
      };
    } else {
      w.state.saved = { pagesPerSite: 6, pdfsPerSite: 0 };
    }
    w.hosts.prefs.send(action);
  },
  check(w) {
    const snapshot = w.snapshots.prefs;
    assert(PAGES_PER_SITE_OPTIONS.includes(snapshot.pagesPerSite), "pages-allowed");
    assert(PDFS_PER_SITE_OPTIONS.includes(snapshot.pdfsPerSite), "pdfs-allowed");
    expect(snapshot, "saved-prefs-round-trip").toEqual(w.state.saved);
  },
});
