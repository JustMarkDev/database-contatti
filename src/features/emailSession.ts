import type {
  AudienceGroup,
  CampaignAudience,
  CampaignPlan,
  EmailContent,
  EmailImage,
  EmailSelection,
  RecipientList,
} from "../types";
import { owns } from "./contactFormat";

const SESSION_KEY = "email.session.v1";
const AUDIENCES_KEY = "email.audiences.v1";
const PASTED_MESSAGE_CHARS = 280;

export const AUDIENCE_KEYS = [
  "category",
  "subcategory",
  "contactKind",
  "macroarea",
  "regione",
] as const;
type AudienceKey = (typeof AUDIENCE_KEYS)[number];

export const emptyGroup = (): AudienceGroup => ({
  category: { include: [], exclude: [] },
  subcategory: { include: [], exclude: [] },
  contactKind: { include: [], exclude: [] },
  macroarea: { include: [], exclude: [] },
  regione: { include: [], exclude: [] },
  includeUnknownArea: false,
  excludeUnknownArea: false,
});

export const emptyAudience = (): CampaignAudience => ({ groups: [emptyGroup()] });

export function hasAnyFilter(audience: CampaignAudience) {
  return (
    audience.list !== undefined ||
    audience.groups.some(
      (group) =>
        group.excludeUnknownArea ||
        AUDIENCE_KEYS.some((key) => group[key].include.length > 0 || group[key].exclude.length > 0),
    )
  );
}

export function usesDatabase(audience: CampaignAudience) {
  return audience.list === undefined || audience.combine === true;
}

export function withRecipientList(
  audience: CampaignAudience,
  list: RecipientList | null,
): CampaignAudience {
  const choices = {
    ...(audience.includePec && { includePec: true }),
    ...(audience.includeRecent && { includeRecent: true }),
  };
  if (!list) return { groups: audience.groups, ...choices };
  if (audience.list?.id === list.id) return { ...audience, list };
  return {
    groups: usesDatabase(audience) ? audience.groups : [emptyGroup()],
    list,
    combine: true,
    ...choices,
  };
}

export function skippingRecent(audience: CampaignAudience, skipRecent: boolean): CampaignAudience {
  const { includeRecent: _, list, ...rest } = audience;
  return {
    ...rest,
    ...(list && { list: { ...list, skipRecent } }),
    ...(!skipRecent && { includeRecent: true }),
  };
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

function storedSelection(value: Record<string, unknown>, key: AudienceKey): unknown {
  if (key === "contactKind" && value[key] === undefined) return { include: [], exclude: [] };
  return value[key];
}

function parseGroup(value: unknown, legacy: boolean): AudienceGroup | null {
  if (!isObject(value)) return null;
  if (typeof value.includeUnknownArea !== "boolean") return null;
  if (!legacy && typeof value.excludeUnknownArea !== "boolean") return null;
  if (!AUDIENCE_KEYS.every((key) => isSelection(storedSelection(value, key)))) return null;
  const selection = (key: AudienceKey) => storedSelection(value, key) as EmailSelection;
  return {
    category: selection("category"),
    subcategory: selection("subcategory"),
    contactKind: selection("contactKind"),
    macroarea: selection("macroarea"),
    regione: selection("regione"),
    includeUnknownArea: value.includeUnknownArea,
    excludeUnknownArea: !legacy && value.excludeUnknownArea === true,
  };
}

function isRecipientList(value: unknown): value is RecipientList {
  return (
    isObject(value) &&
    typeof value.id === "string" &&
    typeof value.name === "string" &&
    typeof value.skipRecent === "boolean"
  );
}

export function parseAudience(value: unknown): CampaignAudience | null {
  if (!isObject(value)) return null;
  if (Array.isArray(value.groups)) {
    const groups: AudienceGroup[] = [];
    for (const stored of value.groups) {
      const group = parseGroup(stored, false);
      if (group === null) return null;
      groups.push(group);
    }
    const audience: CampaignAudience = {
      groups: groups.length > 0 ? groups : [emptyGroup()],
      ...(value.includePec === true && { includePec: true }),
      ...(value.includeRecent === true && { includeRecent: true }),
    };
    if (value.list === undefined || value.list === null) return audience;
    if (!isRecipientList(value.list)) return null;
    return { ...audience, list: value.list, ...(value.combine === true && { combine: true }) };
  }
  const group = parseGroup(value, true);
  return group ? { groups: [group] } : null;
}

export function isAudience(value: unknown): value is CampaignAudience {
  return parseAudience(value) !== null;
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
  if (!isSession(value)) return null;
  const audience = parseAudience(value.plan.audience);
  return audience ? { ...value, plan: { ...value.plan, audience } } : null;
}

export function saveSession(session: EmailSession | null) {
  writeJson(SESSION_KEY, session);
}

function audiences(): Record<string, SavedAudience> {
  const value = readJson(AUDIENCES_KEY);
  if (!isObject(value)) return {};
  const entries: [string, SavedAudience][] = [];
  for (const [id, saved] of Object.entries(value)) {
    if (!isObject(saved) || typeof saved.summary !== "string") continue;
    const audience = parseAudience(saved.audience);
    if (audience) entries.push([id, { audience, summary: saved.summary }]);
  }
  return Object.fromEntries(entries);
}

export function rememberAudience(id: string, saved: SavedAudience) {
  writeJson(AUDIENCES_KEY, { ...audiences(), [id]: saved });
}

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
