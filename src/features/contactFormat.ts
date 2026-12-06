export function formatClassificationMethod(value: string): string {
  return (
    {
      ai: "IA",
      deterministic: "Deterministico",
      rule: "Regola",
      column: "Colonna",
      legacy: "Importazione",
      revalidated: "Rivalidazione DNS",
      taxonomy_default: "Sottocategoria generica",
    }[value.toLocaleLowerCase("en")] ?? value
  );
}

export function formatContactKind(value: string): string {
  return (
    {
      istituzionale: "Istituzionale",
      personale: "Personale",
      non_determinato: "Non determinato",
    }[value.toLocaleLowerCase("it")] ?? value
  );
}

const UNTRUSTED_STATES: Record<string, string> = {
  insufficient_evidence: "evidenze insufficienti",
  conflicting: "in conflitto",
  taxonomy_gap: "lacuna tassonomica",
};

export function isUntrustedClassification(state: string): boolean {
  return state in UNTRUSTED_STATES;
}

export function formatClassification(method: string, state: string): string {
  const base = formatClassificationMethod(method);
  const warning = UNTRUSTED_STATES[state];
  return warning ? `${base} · ${warning}` : base;
}
