import {
  AUDIENCE_KEYS,
  emptyAudience,
  emptyGroup,
  hasAnyFilter,
  isAudience,
  parseAudience,
} from "../../src/features/emailSession.ts";
import type { AudienceGroup, CampaignAudience, EmailSelection } from "../../src/types.ts";

type Key = "category" | "subcategory" | "contactKind" | "macroarea" | "regione";
type Side = "include" | "exclude";
type Flag = "includeUnknownArea" | "excludeUnknownArea";

let audience: CampaignAudience = emptyAudience();

const cloneSelection = (selection: EmailSelection): EmailSelection => ({
  include: [...selection.include],
  exclude: [...selection.exclude],
});

const cloneGroup = (group: AudienceGroup): AudienceGroup => ({
  category: cloneSelection(group.category),
  subcategory: cloneSelection(group.subcategory),
  contactKind: cloneSelection(group.contactKind),
  macroarea: cloneSelection(group.macroarea),
  regione: cloneSelection(group.regione),
  includeUnknownArea: group.includeUnknownArea,
  excludeUnknownArea: group.excludeUnknownArea,
});

const toggled = (items: string[], value: string): string[] => {
  const next: string[] = [];
  let found = false;
  for (let i = 0; i < items.length; i++) {
    if (items[i] === value) found = true;
    else next.push(items[i]);
  }
  if (!found) next.push(value);
  return next;
};

const toggleSelection = (selection: EmailSelection, side: Side, value: string): EmailSelection => ({
  include: side === "include" ? toggled(selection.include, value) : [...selection.include],
  exclude: side === "exclude" ? toggled(selection.exclude, value) : [...selection.exclude],
});

const setSelection = (
  group: AudienceGroup,
  key: Key,
  selection: EmailSelection,
): AudienceGroup => ({
  category: key === "category" ? selection : cloneSelection(group.category),
  subcategory: key === "subcategory" ? selection : cloneSelection(group.subcategory),
  contactKind: key === "contactKind" ? selection : cloneSelection(group.contactKind),
  macroarea: key === "macroarea" ? selection : cloneSelection(group.macroarea),
  regione: key === "regione" ? selection : cloneSelection(group.regione),
  includeUnknownArea: group.includeUnknownArea,
  excludeUnknownArea: group.excludeUnknownArea,
});

export const toggleFilter = (key: Key, side: Side) => {
  const group = audience.groups[0];
  const next = setSelection(group, key, toggleSelection(group[key], side, "Nord"));
  const groups: AudienceGroup[] = [next];
  for (let i = 1; i < audience.groups.length; i++) {
    groups.push(cloneGroup(audience.groups[i]));
  }
  audience = { groups };
};

export const setUnknownFlag = (flag: Flag, value: boolean) => {
  const group = audience.groups[0];
  const next: AudienceGroup = {
    category: cloneSelection(group.category),
    subcategory: cloneSelection(group.subcategory),
    contactKind: cloneSelection(group.contactKind),
    macroarea: cloneSelection(group.macroarea),
    regione: cloneSelection(group.regione),
    includeUnknownArea: flag === "includeUnknownArea" ? value : group.includeUnknownArea,
    excludeUnknownArea: flag === "excludeUnknownArea" ? value : group.excludeUnknownArea,
  };
  const groups: AudienceGroup[] = [next];
  for (let i = 1; i < audience.groups.length; i++) {
    groups.push(cloneGroup(audience.groups[i]));
  }
  audience = { groups };
};

const sameStrings = (left: string[], right: string[]) => {
  if (left.length !== right.length) return false;
  for (let i = 0; i < left.length; i++) {
    if (left[i] !== right[i]) return false;
  }
  return true;
};

const sameSelection = (left: EmailSelection, right: EmailSelection) =>
  sameStrings(left.include, right.include) && sameStrings(left.exclude, right.exclude);

const sameGroup = (left: AudienceGroup, right: AudienceGroup) =>
  sameSelection(left.category, right.category) &&
  sameSelection(left.subcategory, right.subcategory) &&
  sameSelection(left.contactKind, right.contactKind) &&
  sameSelection(left.macroarea, right.macroarea) &&
  sameSelection(left.regione, right.regione) &&
  left.includeUnknownArea === right.includeUnknownArea &&
  left.excludeUnknownArea === right.excludeUnknownArea;

const selectionHasValues = (selection: EmailSelection) =>
  selection.include.length > 0 || selection.exclude.length > 0;

const groupHasFilterSpec = (group: AudienceGroup) => {
  if (selectionHasValues(group.category)) return true;
  if (selectionHasValues(group.subcategory)) return true;
  if (selectionHasValues(group.contactKind)) return true;
  if (selectionHasValues(group.macroarea)) return true;
  if (selectionHasValues(group.regione)) return true;
  return group.excludeUnknownArea;
};

const audienceHasFilterSpec = (value: CampaignAudience) => {
  for (let i = 0; i < value.groups.length; i++) {
    if (groupHasFilterSpec(value.groups[i])) return true;
  }
  return false;
};

export const audienceKeyOrderUnchanged = () =>
  AUDIENCE_KEYS.length === 5 &&
  AUDIENCE_KEYS[0] === "category" &&
  AUDIENCE_KEYS[1] === "subcategory" &&
  AUDIENCE_KEYS[2] === "contactKind" &&
  AUDIENCE_KEYS[3] === "macroarea" &&
  AUDIENCE_KEYS[4] === "regione";

export const audienceRoundTrips = () => {
  const parsed = parseAudience(audience);
  return (
    parsed !== null &&
    isAudience(audience) &&
    sameGroup(parsed.groups[0], audience.groups[0]) &&
    parsed.groups.length === 1
  );
};

export const duplicateGroupsRoundTrip = () => {
  const copy = cloneGroup(audience.groups[0]);
  const parsed = parseAudience({ groups: [cloneGroup(copy), cloneGroup(copy)] });
  return (
    parsed !== null &&
    parsed.groups.length === 2 &&
    sameGroup(parsed.groups[0], copy) &&
    sameGroup(parsed.groups[1], copy)
  );
};

export const emptyAudienceParsesToEmpty = () => {
  const parsed = parseAudience(emptyAudience());
  return parsed !== null && parsed.groups.length === 1 && sameGroup(parsed.groups[0], emptyGroup());
};

export const filterPresenceMatchesSpec = () =>
  hasAnyFilter(audience) === audienceHasFilterSpec(audience);
