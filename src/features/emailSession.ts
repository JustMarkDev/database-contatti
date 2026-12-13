import type { CampaignAudience, CampaignPlan, EmailContent, EmailImage } from "../types";

const SESSION_KEY = "email.session.v1";
const AUDIENCES_KEY = "email.audiences.v1";
const PASTED_MESSAGE_CHARS = 280;

export const AUDIENCE_KEYS = ["category", "subcategory", "macroarea", "regione"] as const;

export const emptyAudience = (): CampaignAudience => ({
  category: { include: [], exclude: [] },
  subcategory: { include: [], exclude: [] },
  macroarea: { include: [], exclude: [] },
  regione: { include: [], exclude: [] },
  includeUnknownArea: false,
});

export function hasAnyFilter(audience: CampaignAudience) {
  return AUDIENCE_KEYS.some(
    (key) => audience[key].include.length > 0 || audience[key].exclude.length > 0,
  );
}

export function looksPasted(message: string) {
  const text = message.trim();
  return text.length > PASTED_MESSAGE_CHARS || /<[a-z][\s\S]*>/i.test(text);
}

export function planRequest(who: string, what: string) {
  const audience = who.trim();
  const message = what.trim();
  if (looksPasted(message)) return { request: audience, message };
  return { request: `${message}\nDestinatari: ${audience}`, message: null };
}

export type EmailSession = {
  plan: CampaignPlan;
  content: EmailContent;
  images: EmailImage[];
  draftId: string | null;
};

export type SavedAudience = { audience: CampaignAudience; summary: string };

function readJson(key: string): unknown {
  try {
    const raw = window.localStorage.getItem(key);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

function writeJson(key: string, value: unknown) {
  try {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, JSON.stringify(value));
  } catch {
    return;
  }
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

function isSelection(value: unknown) {
  return (
    isObject(value) &&
    Array.isArray(value.include) &&
    Array.isArray(value.exclude) &&
    [...value.include, ...value.exclude].every((item) => typeof item === "string")
  );
}

export function isAudience(value: unknown): value is CampaignAudience {
  return (
    isObject(value) &&
    typeof value.includeUnknownArea === "boolean" &&
    AUDIENCE_KEYS.every((key) => isSelection(value[key]))
  );
}

function isContent(value: unknown): value is EmailContent {
  return (
    isObject(value) &&
    ["name", "subject", "previewText", "html"].every((key) => typeof value[key] === "string") &&
    Array.isArray(value.attachments)
  );
}

function isSession(value: unknown): value is EmailSession {
  return (
    isObject(value) &&
    isObject(value.plan) &&
    isAudience(value.plan.audience) &&
    isContent(value.content) &&
    Array.isArray(value.images) &&
    (value.draftId === null || typeof value.draftId === "string")
  );
}

export function loadSession(): EmailSession | null {
  const value = readJson(SESSION_KEY);
  return isSession(value) ? value : null;
}

export function saveSession(session: EmailSession | null) {
  writeJson(SESSION_KEY, session);
}

function audiences(): Record<string, SavedAudience> {
  const value = readJson(AUDIENCES_KEY);
  if (!isObject(value)) return {};
  return Object.fromEntries(
    Object.entries(value).filter(
      ([, saved]) =>
        isObject(saved) && isAudience(saved.audience) && typeof saved.summary === "string",
    ),
  ) as Record<string, SavedAudience>;
}

export function rememberAudience(id: string, saved: SavedAudience) {
  writeJson(AUDIENCES_KEY, { ...audiences(), [id]: saved });
}

const owns = (record: object, key: string) => Object.prototype.hasOwnProperty.call(record, key);

export function recallAudience(id: string): SavedAudience | null {
  const all = audiences();
  return owns(all, id) ? all[id] : null;
}

export function forgetAudience(id: string) {
  const all = audiences();
  if (!owns(all, id)) return;
  delete all[id];
  writeJson(AUDIENCES_KEY, all);
}
