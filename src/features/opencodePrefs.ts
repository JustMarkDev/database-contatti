import type { AiStartRequest } from "../types";

const KEY = "opencode_prefs";
export const EFFORT_LEVELS = ["low", "medium", "high", "xhigh", "max"];

export type OpenCodePrefs = { model: string | null; effort: string | null };

const textOrNull = (value: unknown) =>
  typeof value === "string" && value.length > 0 ? value : null;

export function loadOpenCodePrefs(): OpenCodePrefs {
  try {
    const parsed = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    return { model: textOrNull(parsed.model), effort: textOrNull(parsed.effort) };
  } catch {
    return { model: null, effort: null };
  }
}

export function saveOpenCodePrefs(prefs: OpenCodePrefs) {
  localStorage.setItem(KEY, JSON.stringify(prefs));
}

export function restoreOpenCodePrefs(stored: OpenCodePrefs) {
  const { model, effort } = loadOpenCodePrefs();
  if (model || effort || (!stored.model && !stored.effort)) return;
  saveOpenCodePrefs({ model: textOrNull(stored.model), effort: textOrNull(stored.effort) });
}

export function aiChoice(): { aiModel?: string; aiEffort?: string } {
  const { model, effort } = loadOpenCodePrefs();
  return { ...(model && { aiModel: model }), ...(effort && { aiEffort: effort }) };
}

export function withOpenCodePrefs(request: AiStartRequest): AiStartRequest {
  const { model, effort } = loadOpenCodePrefs();
  return {
    ...request,
    ...(model && { escalationModel: model }),
    ...(effort && { escalationEffort: effort }),
  };
}
