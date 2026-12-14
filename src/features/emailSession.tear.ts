import { assert, choice, expect, host, test, type Choice } from "@anomaly/tear/mbt";
import type { CampaignAudience } from "../types";
import {
  emptyAudience,
  forgetAudience,
  loadSession,
  recallAudience,
  rememberAudience,
  saveSession,
  type EmailSession,
  type SavedAudience,
} from "./emailSession";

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

const IDS = ["d1", "d2", "d3"] as const;
const REGIONS = ["Lombardia", "Veneto", "Lazio"];
const GARBAGE = ["{not json", "[]", '{"d1":{"audience":5,"summary":"x"}}', "null"];

type Id = (typeof IDS)[number];

type Act =
  | { op: "remember"; id: Id; region: string }
  | { op: "forget"; id: Id }
  | { op: "corrupt"; key: "email.audiences.v1" | "email.session.v1"; raw: string }
  | { op: "save-session"; draftId: Id | null }
  | { op: "clear-session" };

type Snap = { recalled: Record<Id, SavedAudience | null>; session: string | null };

type State = { remembered: Record<string, SavedAudience>; session: string | null };

function audienceFor(region: string): CampaignAudience {
  const audience = emptyAudience();
  audience.groups[0].category = { include: ["Parrocchie"], exclude: [] };
  audience.groups[0].regione = { include: [region], exclude: [] };
  return audience;
}

function sessionFor(draftId: string | null): EmailSession {
  const content = {
    name: "Prova",
    subject: "Oggetto",
    previewText: "",
    html: "<p>Ciao</p>",
    attachments: [],
  };
  return {
    plan: { ...content, audience: audienceFor("Lazio"), summary: "" },
    content,
    images: [],
    draftId,
  };
}

function useStorage(storage: MemoryStorage) {
  (globalThis as { window?: unknown }).window = { localStorage: storage };
}

function observe(storage: MemoryStorage): Snap {
  useStorage(storage);
  const session = loadSession();
  return {
    recalled: Object.fromEntries(IDS.map((id) => [id, recallAudience(id)])) as Snap["recalled"],
    session: session ? session.draftId : "none",
  };
}

const store = host<MemoryStorage, Act, Snap, Snap>({
  open: () => new MemoryStorage(),
  act: (storage, action) => {
    useStorage(storage);
    if (action.op === "remember") {
      rememberAudience(action.id, {
        audience: audienceFor(action.region),
        summary: action.region,
      });
    } else if (action.op === "forget") {
      forgetAudience(action.id);
    } else if (action.op === "corrupt") {
      storage.setItem(action.key, action.raw);
    } else if (action.op === "save-session") {
      saveSession(sessionFor(action.draftId));
    } else {
      saveSession(null);
    }
    return observe(storage);
  },
  observe,
});

export default test<Act, State, { store: typeof store }>({
  id: "email-session",
  maxSteps: 14,
  hosts: { store },
  state: () => ({ remembered: {}, session: "none" }),
  choices(w): Choice<Act>[] {
    const id = IDS[w.step % IDS.length];
    const region = REGIONS[w.step % REGIONS.length];
    const raw = GARBAGE[w.step % GARBAGE.length];
    return [
      choice<Act>({ op: "remember", id, region }, 3),
      choice<Act>({ op: "forget", id }, 2),
      choice<Act>({ op: "corrupt", key: "email.audiences.v1", raw }),
      choice<Act>({ op: "corrupt", key: "email.session.v1", raw }),
      choice<Act>({ op: "save-session", draftId: w.step % 2 ? id : null }, 2),
      choice<Act>({ op: "clear-session" }),
    ];
  },
  act(w, action) {
    if (action.op === "remember") {
      w.state.remembered[action.id] = {
        audience: audienceFor(action.region),
        summary: action.region,
      };
    } else if (action.op === "forget") {
      delete w.state.remembered[action.id];
    } else if (action.op === "corrupt") {
      if (action.key === "email.audiences.v1") w.state.remembered = {};
      else w.state.session = "none";
    } else if (action.op === "save-session") {
      w.state.session = action.draftId;
    } else {
      w.state.session = "none";
    }
    w.hosts.store.send(action);
  },
  check(w) {
    const snapshot = w.snapshots.store;
    for (const id of IDS) {
      const expected = w.state.remembered[id] ?? null;
      if (expected) {
        expect(snapshot.recalled[id], "remembered-audience-round-trips").toEqual(
          expected as unknown as SavedAudience,
        );
      } else {
        assert(snapshot.recalled[id] === null, "forgotten-audience-stays-gone", id);
      }
    }
    expect(snapshot.session, "session-round-trips").toEqual(w.state.session);
  },
});
