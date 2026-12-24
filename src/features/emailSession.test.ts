import { gen, property } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/vitest";
import { expect, it } from "vite-plus/test";
import {
  AUDIENCE_KEYS,
  emptyAudience,
  hasAnyFilter,
  isAudience,
  joinRequests,
  looksPasted,
  parseAudience,
  planRequest,
} from "./emailSession";

const words = gen.constantFrom(
  "Ciao",
  "spettacolo",
  "parrocchie",
  " ",
  "\n",
  "<p>",
  "</p>",
  "Nord",
);
const text = gen.array(words, { maxLength: 120 }).map((parts) => parts.join(""));
const who = gen.constantFrom("parrocchie del Nord", "  scuole  ", "Pro Loco, tranne Sud");

propTest(
  "planRequest always keeps the audience and never loses a pasted message",
  property(who, text, (audience, message, cx) => {
    const pasted = looksPasted(message);
    cx.collect(pasted ? "pasted" : "brief");
    const plan = planRequest(audience, message);
    expect(plan.request).toContain(audience.trim());
    if (pasted) {
      expect(plan.message).toBe(message.trim());
      expect(plan.request).toBe(audience.trim());
    } else {
      expect(plan.message).toBeNull();
      expect(plan.request).toContain(message.trim());
    }
  }),
);

propTest(
  "looksPasted flags long text and any HTML tag",
  property(text, (message) => {
    const trimmed = message.trim();
    expect(looksPasted(message)).toBe(trimmed.length > 280 || /<[a-z]/i.test(trimmed));
  }),
);

propTest(
  "hasAnyFilter is true exactly when some selection is not empty",
  property(
    gen.constantFrom<(typeof AUDIENCE_KEYS)[number]>(...AUDIENCE_KEYS),
    gen.constantFrom<"include" | "exclude">("include", "exclude"),
    gen.bool(),
    (key: (typeof AUDIENCE_KEYS)[number], side: "include" | "exclude", filled: boolean) => {
      const audience = emptyAudience();
      if (filled) audience.groups[0][key][side] = ["Lazio"];
      expect(isAudience(audience)).toBe(true);
      expect(hasAnyFilter(audience)).toBe(filled);
    },
  ),
);

it("migrates a saved flat audience into one group", () => {
  const legacy = {
    category: { include: ["Parrocchie"], exclude: [] },
    subcategory: { include: [], exclude: [] },
    macroarea: { include: [], exclude: ["Isole"] },
    regione: { include: [], exclude: [] },
    includeUnknownArea: false,
  };
  expect(parseAudience(legacy)).toEqual({
    groups: [{ ...legacy, contactKind: { include: [], exclude: [] }, excludeUnknownArea: false }],
  });
});

it("opens audiences saved before the contact kind existed", () => {
  const { contactKind, ...older } = emptyAudience().groups[0];
  expect(parseAudience({ groups: [older] })).toEqual({ groups: [{ ...older, contactKind }] });
  expect(parseAudience({ groups: [{ ...older, contactKind: "personale" }] })).toBeNull();
});

it("joins the added recipients with the text still being typed", () => {
  expect(joinRequests([], "  ")).toBe("");
  expect(joinRequests(["contatti personali"], " parrocchie ")).toBe(
    "contatti personali; parrocchie",
  );
});
