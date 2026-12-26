import type { AudienceGroup, EmailSelection } from "../../src/types.ts";

const sameStrings = (left: string[], right: string[]) => {
  if (left.length !== right.length) return false;
  for (let i = 0; i < left.length; i++) {
    if (left[i] !== right[i]) return false;
  }
  return true;
};

export const sameSelection = (left: EmailSelection, right: EmailSelection) =>
  sameStrings(left.include, right.include) && sameStrings(left.exclude, right.exclude);

export const sameGroup = (left: AudienceGroup, right: AudienceGroup) =>
  sameSelection(left.category, right.category) &&
  sameSelection(left.subcategory, right.subcategory) &&
  sameSelection(left.contactKind, right.contactKind) &&
  sameSelection(left.macroarea, right.macroarea) &&
  sameSelection(left.regione, right.regione) &&
  left.includeUnknownArea === right.includeUnknownArea &&
  left.excludeUnknownArea === right.excludeUnknownArea;
