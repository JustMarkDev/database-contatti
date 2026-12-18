import { gen, property } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/vitest";
import { expect, it } from "vite-plus/test";
import {
  formatClassification,
  formatClassificationMethod,
  formatContactKind,
  isUntrustedClassification,
} from "./contactFormat";

const method = gen.constantFrom("ai", "AI", "rule", "column", "legacy", "sconosciuto", "");
const state = gen.constantFrom("ok", "conflicting", "taxonomy_gap", "insufficient_evidence", "");

propTest(
  "formatClassification starts with the method and warns only for untrusted states",
  property(method, state, (m, s) => {
    const label = formatClassification(m, s);
    const base = formatClassificationMethod(m);
    if (isUntrustedClassification(s)) {
      expect(label.startsWith(`${base} · `)).toBe(true);
      expect(label.length).toBeGreaterThan(base.length);
    } else {
      expect(label).toBe(base);
    }
  }),
);

propTest(
  "unknown methods and kinds are shown as they are",
  property(
    gen.constantFrom(
      "Scuola",
      "x_y",
      "",
      "sconosciuto",
      "Comune",
      "constructor",
      "__proto__",
      "toString",
      "valueOf",
      "hasOwnProperty",
    ),
    (value: string) => {
      expect(formatClassificationMethod(value)).toBe(value);
      expect(formatContactKind(value)).toBe(value);
    },
  ),
);

it("never treats object prototype keys as untrusted classification states", () => {
  for (const value of ["constructor", "__proto__", "toString", "valueOf", "hasOwnProperty"]) {
    expect(isUntrustedClassification(value)).toBe(false);
    expect(formatClassification("ai", value)).toBe("IA");
  }
});
