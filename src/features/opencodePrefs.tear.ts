import { assert, choice, expect, host, test, type Choice } from "@anomaly/tear/mbt";
import type { AiStartRequest } from "../types";
import { aiChoice, saveOpenCodePrefs, withOpenCodePrefs } from "./opencodePrefs";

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

const MODELS = ["opencode-go/muse-spark", "", null];
const EFFORTS = ["high", "", null, "max"];
const GARBAGE = ["{oops", "[]", '{"model":0,"effort":false}', '"text"'];
const REQUEST: AiStartRequest = { mode: "fill", provider: "cascade", model: "base", force: true };

type Act =
  | { op: "save"; model: string | null; effort: string | null }
  | { op: "corrupt"; raw: string }
  | { op: "clear" };

type Snap = {
  choice: { aiModel?: string; aiEffort?: string };
  request: AiStartRequest;
};

function useStorage(storage: MemoryStorage) {
  globalThis.localStorage = storage as unknown as Storage;
}

function observe(storage: MemoryStorage): Snap {
  useStorage(storage);
  return { choice: aiChoice(), request: withOpenCodePrefs(REQUEST) };
}

const prefs = host<MemoryStorage, Act, Snap, Snap>({
  open: () => new MemoryStorage(),
  act: (storage, action) => {
    useStorage(storage);
    if (action.op === "save") saveOpenCodePrefs({ model: action.model, effort: action.effort });
    else if (action.op === "corrupt") storage.setItem("opencode_prefs", action.raw);
    else storage.clear();
    return observe(storage);
  },
  observe,
});

export default test<Act, { model: string | null; effort: string | null }, { prefs: typeof prefs }>({
  id: "opencode-prefs",
  maxSteps: 10,
  hosts: { prefs },
  state: () => ({ model: null, effort: null }),
  choices(w): Choice<Act>[] {
    return [
      choice<Act>(
        {
          op: "save",
          model: MODELS[w.step % MODELS.length],
          effort: EFFORTS[w.step % EFFORTS.length],
        },
        3,
      ),
      choice<Act>({ op: "corrupt", raw: GARBAGE[w.step % GARBAGE.length] }),
      choice<Act>({ op: "clear" }),
    ];
  },
  act(w, action) {
    if (action.op === "save") {
      w.state.model = action.model || null;
      w.state.effort = action.effort || null;
    } else {
      w.state.model = null;
      w.state.effort = null;
    }
    w.hosts.prefs.send(action);
  },
  check(w) {
    const { choice: picked, request } = w.snapshots.prefs;
    for (const value of Object.values(picked)) {
      assert(typeof value === "string" && value.length > 0, "choice-has-no-empty-values");
    }
    expect(picked.aiModel ?? null, "choice-model-matches-saved").toEqual(w.state.model);
    expect(picked.aiEffort ?? null, "choice-effort-matches-saved").toEqual(w.state.effort);
    const kept: AiStartRequest = {
      mode: request.mode,
      provider: request.provider,
      model: request.model,
      force: request.force,
    };
    expect(kept, "request-keeps-its-fields").toEqual(REQUEST);
    expect(request.escalationModel ?? null, "request-escalation-model").toEqual(w.state.model);
    expect(request.escalationEffort ?? null, "request-escalation-effort").toEqual(w.state.effort);
  },
});
