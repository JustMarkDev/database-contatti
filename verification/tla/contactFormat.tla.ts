import {
  formatClassification,
  formatClassificationMethod,
  formatContactKind,
  isUntrustedClassification,
} from "../../src/features/contactFormat.ts";

type Method =
  | "ai"
  | "AI"
  | "deterministic"
  | "rule"
  | "column"
  | "legacy"
  | "revalidated"
  | "taxonomy_default"
  | "constructor"
  | "__proto__"
  | "toString"
  | "valueOf"
  | "Scuola"
  | "";

type State =
  | "ok"
  | "conflicting"
  | "taxonomy_gap"
  | "insufficient_evidence"
  | "CONFLICTING"
  | "constructor"
  | "__proto__"
  | "toString"
  | "hasOwnProperty"
  | "";

type Kind =
  | "istituzionale"
  | "Istituzionale"
  | "personale"
  | "non_determinato"
  | "constructor"
  | "__proto__"
  | "toString"
  | "Associazione"
  | "";

let method: Method = "ai";
let state: State = "ok";
let kind: Kind = "istituzionale";

export const pickMethod = (next: Method) => {
  method = next;
};

export const pickState = (next: State) => {
  state = next;
};

export const pickKind = (next: Kind) => {
  kind = next;
};

const expectedBase = (value: Method) => {
  if (value === "ai" || value === "AI") return "IA";
  if (value === "deterministic") return "Deterministico";
  if (value === "rule") return "Regola";
  if (value === "column") return "Colonna";
  if (value === "legacy") return "Importazione";
  if (value === "revalidated") return "Rivalidazione DNS";
  if (value === "taxonomy_default") return "Sottocategoria generica";
  return value;
};

const expectedWarning = (value: State) => {
  if (value === "insufficient_evidence") return "evidenze insufficienti";
  if (value === "conflicting") return "in conflitto";
  if (value === "taxonomy_gap") return "lacuna tassonomica";
  return "";
};

const expectedKind = (value: Kind) => {
  if (value === "istituzionale" || value === "Istituzionale") return "Istituzionale";
  if (value === "personale") return "Personale";
  if (value === "non_determinato") return "Non determinato";
  return value;
};

export const formatterOutputsAreStrings = () =>
  typeof formatClassificationMethod(method) === "string" &&
  typeof formatContactKind(kind) === "string" &&
  typeof formatClassification(method, state) === "string";

export const untrustedMatchesKnownStates = () =>
  isUntrustedClassification(state) === (expectedWarning(state) !== "");

export const methodLabelMatchesSpec = () =>
  formatClassificationMethod(method) === expectedBase(method);

export const kindLabelMatchesSpec = () => formatContactKind(kind) === expectedKind(kind);

export const combinedLabelMatchesSpec = () => {
  const base = expectedBase(method);
  const warning = expectedWarning(state);
  const expected = warning === "" ? base : base + " · " + warning;
  return formatClassification(method, state) === expected;
};
