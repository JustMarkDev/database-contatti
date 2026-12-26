import { emptyAudience, emptyGroup, parseAudience } from "../../src/features/emailSession.ts";
import { sameGroup } from "./audienceEquality.ts";

type RawKind =
  | "valid"
  | "validTwoGroups"
  | "groupWithoutContactKind"
  | "groupWrongContactKind"
  | "emptyGroups"
  | "emptyGroup"
  | "emptyAudience"
  | "legacyFalse"
  | "legacyTrue"
  | "legacyMissingFlag"
  | "legacyWrongFlag"
  | "legacyMissingRegione"
  | "legacyNonStringItem"
  | "groupMissingRegione"
  | "groupMissingIncludeUnknown"
  | "groupMissingExcludeUnknown"
  | "groupWrongFlagType"
  | "groupNonStringExclude"
  | "groupNonObject"
  | "badSecondGroup"
  | "selectionWrongShape"
  | "selectionMissingExclude"
  | "selectionNull"
  | "groupsWrongType"
  | "emptyObject"
  | "nullValue"
  | "numberValue"
  | "stringValue"
  | "arrayValue";

let kind: RawKind = "emptyGroups";

const selection = (include: string[], exclude: string[]): EmailSelection => ({ include, exclude });

const sampleGroup = (): AudienceGroup => ({
  category: selection(["Parrocchie"], []),
  subcategory: selection([], ["Salesiani"]),
  contactKind: selection(["personale"], []),
  macroarea: selection(["Nord"], []),
  regione: selection([], ["Lazio"]),
  includeUnknownArea: true,
  excludeUnknownArea: false,
});

const expectedLegacy = (includeUnknownArea: boolean): AudienceGroup => ({
  category: selection(["Parrocchie"], []),
  subcategory: selection([], ["Salesiani"]),
  contactKind: selection([], []),
  macroarea: selection(["Nord"], []),
  regione: selection([], ["Lazio"]),
  includeUnknownArea,
  excludeUnknownArea: false,
});

const buildRaw = (value: RawKind): unknown => {
  if (value === "valid") return { groups: [sampleGroup()] };
  if (value === "validTwoGroups") return { groups: [sampleGroup(), emptyGroup()] };
  if (value === "groupWithoutContactKind" || value === "groupWrongContactKind") {
    const older = {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      regione: selection([], ["Lazio"]),
      includeUnknownArea: true,
      excludeUnknownArea: false,
    };
    return {
      groups: [value === "groupWrongContactKind" ? { ...older, contactKind: "personale" } : older],
    };
  }
  if (value === "emptyGroups") return { groups: [] };
  if (value === "emptyGroup") return { groups: [emptyGroup()] };
  if (value === "emptyAudience") return emptyAudience();
  if (value === "legacyFalse") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      regione: selection([], ["Lazio"]),
      includeUnknownArea: false,
    };
  }
  if (value === "legacyTrue") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      regione: selection([], ["Lazio"]),
      includeUnknownArea: true,
    };
  }
  if (value === "legacyMissingFlag") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      regione: selection([], ["Lazio"]),
    };
  }
  if (value === "legacyWrongFlag") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      regione: selection([], ["Lazio"]),
      includeUnknownArea: "yes",
    };
  }
  if (value === "legacyMissingRegione") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: selection(["Nord"], []),
      includeUnknownArea: true,
    };
  }
  if (value === "legacyNonStringItem") {
    return {
      category: selection(["Parrocchie"], []),
      subcategory: selection([], ["Salesiani"]),
      macroarea: { include: [1], exclude: [] },
      regione: selection([], ["Lazio"]),
      includeUnknownArea: true,
    };
  }
  if (value === "groupMissingRegione") {
    return {
      groups: [
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          includeUnknownArea: true,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "groupMissingIncludeUnknown") {
    return {
      groups: [
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "groupMissingExcludeUnknown") {
    return {
      groups: [
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          includeUnknownArea: true,
        },
      ],
    };
  }
  if (value === "groupWrongFlagType") {
    return {
      groups: [
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          includeUnknownArea: 1,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "groupNonStringExclude") {
    return {
      groups: [
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: { include: [], exclude: [null] },
          includeUnknownArea: true,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "groupNonObject") return { groups: [null] };
  if (value === "badSecondGroup") {
    return {
      groups: [
        sampleGroup(),
        {
          category: selection(["Parrocchie"], []),
          subcategory: selection([], ["Salesiani"]),
        },
      ],
    };
  }
  if (value === "selectionWrongShape") {
    return {
      groups: [
        {
          category: { include: "Parrocchie", exclude: [] },
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          includeUnknownArea: true,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "selectionMissingExclude") {
    return {
      groups: [
        {
          category: { include: ["Parrocchie"] },
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          includeUnknownArea: true,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "selectionNull") {
    return {
      groups: [
        {
          category: null,
          subcategory: selection([], ["Salesiani"]),
          macroarea: selection(["Nord"], []),
          regione: selection([], ["Lazio"]),
          includeUnknownArea: true,
          excludeUnknownArea: false,
        },
      ],
    };
  }
  if (value === "groupsWrongType") return { groups: "none" };
  if (value === "emptyObject") return {};
  if (value === "nullValue") return null;
  if (value === "numberValue") return 7;
  if (value === "stringValue") return "x";
  return [];
};

export const probe = (nextKind: RawKind) => {
  kind = nextKind;
};

export const parseAudienceMatchesSpec = () => {
  const raw = buildRaw(kind);
  const parsed = parseAudience(raw);
  if (kind === "valid") {
    return (
      parsed !== null && parsed.groups.length === 1 && sameGroup(parsed.groups[0], sampleGroup())
    );
  }
  if (kind === "validTwoGroups") {
    return (
      parsed !== null &&
      parsed.groups.length === 2 &&
      sameGroup(parsed.groups[0], sampleGroup()) &&
      sameGroup(parsed.groups[1], emptyGroup())
    );
  }
  if (kind === "emptyGroups" || kind === "emptyGroup" || kind === "emptyAudience") {
    return (
      parsed !== null && parsed.groups.length === 1 && sameGroup(parsed.groups[0], emptyGroup())
    );
  }
  if (kind === "groupWithoutContactKind") {
    return (
      parsed !== null &&
      parsed.groups.length === 1 &&
      sameGroup(parsed.groups[0], expectedLegacy(true))
    );
  }
  if (kind === "legacyFalse" || kind === "legacyTrue") {
    const expected = expectedLegacy(kind === "legacyTrue");
    return parsed !== null && parsed.groups.length === 1 && sameGroup(parsed.groups[0], expected);
  }
  return parsed === null;
};
