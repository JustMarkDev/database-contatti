import { useEffect, useMemo, useState } from "react";
import { previewEmailClient } from "../api/email";
import type { ClientPreview, ContentCheck, DraftReview } from "../types";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

export function gradeTone(grade: string | null | undefined) {
  if (!grade) return "pending";
  if (grade.startsWith("A")) return "good";
  if (grade === "B") return "fair";
  if (grade === "C") return "warn";
  return "bad";
}

const CATEGORY_NOTES: Record<string, string> = {
  authentication: "Dipende dai record DNS del dominio, non dal testo.",
  content: "Dipende da parole, link e immagini dell'email.",
  headers: "Dipende da disiscrizione e indirizzo postale.",
  size: "Dipende dal peso del messaggio.",
  rendering: "Dipende da quanto i programmi di posta supportano gli stili usati.",
  reputation: "Dipende dallo storico degli invii: sale con pochi errori e segnalazioni.",
};

const TEXT_CATEGORIES = ["content", "size", "rendering"];

const points = (value: number) => value.toLocaleString("it-IT", { maximumFractionDigits: 1 });

export function scoreReasons(check: ContentCheck) {
  const total = check.categories.reduce((sum, category) => sum + category.weight, 0) || 1;
  const rows = check.categories
    .map((category) => ({
      ...category,
      lost: (category.weight * (100 - category.score)) / total,
      reasons: check.findings
        .filter((finding) => finding.category === category.id && finding.severity !== "info")
        .map(({ title, fix }) => ({ title, fix })),
    }))
    .sort((a, b) => b.lost - a.lost);
  const sum = (inText: boolean) =>
    rows
      .filter((row) => TEXT_CATEGORIES.includes(row.id) === inText)
      .reduce((lost, row) => lost + row.lost, 0);
  return { rows, fromText: sum(true), elsewhere: sum(false) };
}

function ScoreReasons({ check }: { check: ContentCheck }) {
  const { rows, fromText, elsewhere } = scoreReasons(check);
  const losing = rows.filter((row) => row.lost >= 0.05);
  const full = rows.filter((row) => row.lost < 0.05);
  return (
    <div className="email-score">
      <strong>
        {check.score >= 100 ? "Voto pieno" : `${check.score} su 100: ecco cosa toglie punti`}
      </strong>
      {losing.length > 0 && (
        <ul>
          {losing.map((row) => (
            <li key={row.id}>
              <span className="email-score-row">
                <span>{row.label}</span>
                <span>
                  {row.score}/100 · <strong>−{points(row.lost)}</strong>
                </span>
              </span>
              {row.reasons.length > 0 ? (
                row.reasons.slice(0, 3).map((reason) => (
                  <span key={reason.title} className="email-score-note">
                    {reason.title}. {reason.fix}
                  </span>
                ))
              ) : (
                <span className="email-score-note">{CATEGORY_NOTES[row.id]}</span>
              )}
            </li>
          ))}
        </ul>
      )}
      {full.length > 0 && (
        <span className="email-score-note">
          A posto: {full.map((row) => row.label.toLowerCase()).join(", ")}.
        </span>
      )}
      {losing.length > 0 && (
        <span className="email-score-foot">
          Cambiando l'email puoi recuperare circa {points(fromText)} punti; altri{" "}
          {points(elsewhere)} dipendono da dominio, impostazioni e storico degli invii.
        </span>
      )}
    </div>
  );
}

function Stamp({
  check,
  busy,
  failed,
  error,
}: {
  check: ContentCheck | null;
  busy: boolean;
  failed: boolean;
  error: string | null;
}) {
  const broken = failed && !busy;
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button
            type="button"
            className="email-stamp"
            data-tone={broken ? "bad" : gradeTone(check?.grade)}
            data-busy={busy || (!check && !broken)}
            aria-label={
              broken
                ? "Voto non disponibile"
                : check
                  ? `Voto Nightmail ${check.grade}, ${check.score} su 100`
                  : "Voto in arrivo"
            }
          >
            <span className="email-stamp-grade">{broken ? "!" : (check?.grade ?? "…")}</span>
            <span className="email-stamp-score">
              {broken ? "senza voto" : check ? `${check.score}/100` : "voto"}
            </span>
          </button>
        }
      />
      <TooltipContent side="left" align="start" className="email-score-popup">
        {broken ? (
          (error ?? "Voto non disponibile")
        ) : check ? (
          <ScoreReasons check={check} />
        ) : (
          "Nightmail sta controllando l'email."
        )}
      </TooltipContent>
    </Tooltip>
  );
}

type Device = "desktop" | "mobile";
type Theme = "light" | "dark";

type PreviewDevice = { id: Device; label: string; client: string; themes: Theme[] };
type PreviewFamily = {
  id: string;
  label: string;
  devices: PreviewDevice[];
};

const PREVIEW_FAMILIES: PreviewFamily[] = [
  {
    id: "gmail",
    label: "Gmail",
    devices: [
      { id: "desktop", label: "Computer", client: "gmail-web", themes: ["light"] },
      { id: "mobile", label: "Telefono", client: "gmail-android", themes: ["light", "dark"] },
    ],
  },
  {
    id: "apple",
    label: "Apple Mail",
    devices: [
      { id: "desktop", label: "Computer", client: "apple-mail-macos", themes: ["light", "dark"] },
      { id: "mobile", label: "Telefono", client: "apple-mail-ios", themes: ["light", "dark"] },
    ],
  },
  {
    id: "outlook",
    label: "Outlook",
    devices: [
      { id: "desktop", label: "Computer", client: "outlook-web", themes: ["light", "dark"] },
      { id: "mobile", label: "Telefono", client: "outlook-web", themes: ["light", "dark"] },
    ],
  },
  {
    id: "yahoo",
    label: "Yahoo",
    devices: [
      { id: "desktop", label: "Computer", client: "yahoo-web", themes: ["light", "dark"] },
      { id: "mobile", label: "Telefono", client: "yahoo-web", themes: ["light", "dark"] },
    ],
  },
  {
    id: "samsung",
    label: "Samsung",
    devices: [
      { id: "mobile", label: "Telefono", client: "samsung-email", themes: ["light", "dark"] },
    ],
  },
];

function useClientPreview(
  draftId: string | null,
  review: DraftReview | null,
  client: string,
  device: Device,
  theme: Theme,
) {
  const key = draftId && review ? `${draftId}:${client}:${device}:${theme}:${review.html}` : "";
  const [state, setState] = useState<{
    key: string;
    preview: ClientPreview | null;
    failed: boolean;
  }>({ key: "", preview: null, failed: false });
  useEffect(() => {
    if (!draftId || !key) return;
    let current = true;
    previewEmailClient(draftId, client, device, theme).then(
      (preview) => current && setState({ key, preview, failed: false }),
      () => current && setState({ key, preview: null, failed: true }),
    );
    return () => {
      current = false;
    };
  }, [draftId, client, device, theme, key]);
  return state.key === key ? state : { key, preview: null, failed: false };
}

export function EmailPreview({
  draftId,
  review,
  busy,
  error,
  overlay,
}: {
  draftId: string | null;
  review: DraftReview | null;
  busy: boolean;
  error: string | null;
  overlay?: string | null;
}) {
  const [familyId, setFamilyId] = useState("gmail");
  const [device, setDevice] = useState<Device>("desktop");
  const [theme, setTheme] = useState<Theme>("light");
  const family =
    PREVIEW_FAMILIES.find((candidate) => candidate.id === familyId) ?? PREVIEW_FAMILIES[0];
  const availableDevice = useMemo(
    () => family.devices.find((candidate) => candidate.id === device) ?? family.devices[0],
    [family, device],
  );
  const activeTheme = availableDevice.themes.includes(theme) ? theme : "light";
  useEffect(() => {
    if (!family.devices.some((candidate) => candidate.id === device)) {
      setDevice(family.devices[0].id);
    }
    if (!availableDevice.themes.includes(theme)) setTheme("light");
  }, [family, device, theme, availableDevice]);
  const shown = useClientPreview(
    draftId,
    review,
    availableDevice.client,
    availableDevice.id,
    activeTheme,
  );
  const html = shown.preview?.html ?? "";
  const empty = shown.failed
    ? "Anteprima non disponibile per questo programma."
    : shown.preview && !shown.preview.html
      ? "Questo programma non ha un'anteprima grafica."
      : busy || !shown.preview
        ? "Preparo l'anteprima…"
        : (error ?? "Preparo l'anteprima…");
  return (
    <div className="email-preview">
      <div className="email-preview-controls" role="group" aria-label="Anteprima per programma">
        <div className="email-segment" role="radiogroup" aria-label="Programma">
          {PREVIEW_FAMILIES.map((candidate) => (
            <button
              key={candidate.id}
              type="button"
              role="radio"
              aria-checked={candidate.id === family.id}
              title={candidate.label}
              onClick={() => setFamilyId(candidate.id)}
            >
              {candidate.label}
            </button>
          ))}
        </div>
        <div className="email-segment" role="radiogroup" aria-label="Schermo">
          {family.devices.map((candidate) => (
            <button
              key={candidate.id}
              type="button"
              role="radio"
              aria-checked={candidate.id === availableDevice.id}
              onClick={() => setDevice(candidate.id)}
            >
              {candidate.label}
            </button>
          ))}
        </div>
        {availableDevice.themes.length > 1 && (
          <div className="email-segment" role="radiogroup" aria-label="Tema">
            <button
              type="button"
              role="radio"
              aria-checked={activeTheme === "light"}
              onClick={() => setTheme("light")}
            >
              Chiaro
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={activeTheme === "dark"}
              onClick={() => setTheme("dark")}
            >
              Scuro
            </button>
          </div>
        )}
      </div>
      <div
        className="email-desk"
        data-mobile={availableDevice.id === "mobile"}
        data-dark={activeTheme === "dark"}
        aria-busy={Boolean(overlay)}
      >
        <div className="email-sheet">
          {html ? (
            <iframe
              title="Anteprima dell'email"
              sandbox=""
              srcDoc={html}
              className="email-sheet-frame"
            />
          ) : (
            <p className="email-sheet-empty">{empty}</p>
          )}
        </div>
        <Stamp check={review?.check ?? null} busy={busy} failed={Boolean(error)} error={error} />
        {overlay && (
          <div className="email-busy-overlay" role="status" aria-live="polite">
            <span className="email-spinner" aria-hidden />
            <strong>{overlay}</strong>
          </div>
        )}
      </div>
    </div>
  );
}
