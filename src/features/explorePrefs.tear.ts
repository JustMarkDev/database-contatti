import { assert, choice, expect, host, test, type Choice } from "@anomaly/tear/mbt";
import {
  PAGES_PER_SITE_OPTIONS,
  PDFS_PER_SITE_OPTIONS,
  loadExplorePrefs,
  saveExplorePrefs,
  type ExplorePrefs,
} from "./explorePrefs";

class MemoryStorage {
  private data = new Map<string, string>();

  get length() {
    return this.data.size;
  }

  clear() {
    this.data.clear();
  }

  getItem(key: string) {
    return this.data.get(key) ?? null;
  }

  key(index: number) {
    return [...this.data.keys()][index] ?? null;
  }

  removeItem(key: string) {
    this.data.delete(key);
  }

  setItem(key: string, value: string) {
    this.data.set(key, String(value));
  }
}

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

export default test<Act, { saved: ExplorePrefs | null }, { prefs: typeof prefs }>({
  id: "explore-prefs",
  maxSteps: 10,
  hosts: { prefs },
  state: () => ({ saved: null }),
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
      const valid =
        PAGES_PER_SITE_OPTIONS.includes(action.pagesPerSite) &&
        PDFS_PER_SITE_OPTIONS.includes(action.pdfsPerSite);
      w.state.saved = valid
        ? { pagesPerSite: action.pagesPerSite, pdfsPerSite: action.pdfsPerSite }
        : null;
    } else {
      w.state.saved = null;
    }
    w.hosts.prefs.send(action);
  },
  check(w) {
    const snapshot = w.snapshots.prefs;
    assert(PAGES_PER_SITE_OPTIONS.includes(snapshot.pagesPerSite), "pages-allowed");
    assert(PDFS_PER_SITE_OPTIONS.includes(snapshot.pdfsPerSite), "pdfs-allowed");
    if (w.state.saved) {
      expect(snapshot, "saved-prefs-round-trip").toEqual(w.state.saved);
    }
  },
});
