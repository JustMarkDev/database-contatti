const METHOD_LABELS: Record<string, string> = {
  ai: "IA",
  deterministic: "Deterministico",
  rule: "Regola",
  column: "Colonna",
  legacy: "Importazione",
  revalidated: "Rivalidazione DNS",
  taxonomy_default: "Sottocategoria generica",
};

const KIND_LABELS: Record<string, string> = {
  istituzionale: "Istituzionale",
  personale: "Personale",
  non_determinato: "Non determinato",
};

const UNTRUSTED_STATES: Record<string, string> = {
  insufficient_evidence: "evidenze insufficienti",
  conflicting: "in conflitto",
  taxonomy_gap: "lacuna tassonomica",
};

export const owns = (record: object, key: string) =>
  Object.prototype.hasOwnProperty.call(record, key);
export const yesNo = (value: boolean) => (value ? "Sì" : "No");

export function formatClassificationMethod(value: string): string {
  const key = value.toLocaleLowerCase("en");
  return owns(METHOD_LABELS, key) ? METHOD_LABELS[key] : value;
}

export function formatContactKind(value: string): string {
  const key = value.toLocaleLowerCase("it");
  return owns(KIND_LABELS, key) ? KIND_LABELS[key] : value;
}

export function isUntrustedClassification(state: string): boolean {
  return owns(UNTRUSTED_STATES, state);
}

export function formatClassification(method: string, state: string): string {
  const base = formatClassificationMethod(method);
  const warning = owns(UNTRUSTED_STATES, state) ? UNTRUSTED_STATES[state] : "";
  return warning ? `${base} · ${warning}` : base;
}
