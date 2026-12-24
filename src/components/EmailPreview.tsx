import { useEffect, useMemo, useState } from "react";
import { previewEmailClient } from "../api/email";
import type { ClientPreview, ContentCheck, DraftReview } from "../types";
import { Icon } from "./Icon";
import { Button } from "./ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "./ui/popover";

export function gradeTone(grade: string | null | undefined) {
  if (!grade) return "pending";
  if (grade.startsWith("A")) return "good";
  if (grade === "B") return "fair";
  if (grade === "C") return "warn";
  return "bad";
}

const TEXT_CATEGORIES = ["content", "size", "rendering"];

const points = (value: number) => value.toLocaleString("it-IT", { maximumFractionDigits: 1 });

export function scoreReasons(check: ContentCheck) {
  const total = check.categories.reduce((sum, category) => sum + category.weight, 0) || 1;
  return check.categories
    .map((category) => {
      const improvable = TEXT_CATEGORIES.includes(category.id);
      const findings = check.findings.filter((finding) => finding.category === category.id);
      const reasons = findings
        .filter((finding) => finding.severity !== "info")
        .map(({ title, fixable, hint }) => ({
          title,
          problems: improvable && fixable ? [hint] : [],
        }));
      const fixable = findings.filter((finding) => finding.fixable).map((finding) => finding.hint);
      const covered = reasons.some((reason) => reason.problems.length > 0);
      const general = findings.length > 0 ? fixable : [`${category.label}: ${category.score}/100`];
      return {
        id: category.id,
        label: category.label,
        lost: (category.weight * (100 - category.score)) / total,
        reasons,
        problems: improvable && !covered ? general : [],
      };
    })
    .filter((row) => row.lost >= 0.05)
    .sort((a, b) => b.lost - a.lost);
}

type Improve = (problems: string[]) => void;

function ImproveButton({
  title,
  problems,
  disabled,
  onImprove,
}: {
  title: string;
  problems: string[];
  disabled: boolean;
  onImprove: Improve;
}) {
  if (problems.length === 0) return null;
  return (
    <Button
      type="button"
      variant="ghost"
      size="icon-sm"
      aria-label={`Migliora con l'IA: ${title}`}
      disabled={disabled}
      onClick={() => onImprove(problems)}
    >
      <Icon name="sparkle" size={14} className="size-3.5" />
    </Button>
  );
}

function ScoreReasons({
  check,
  busy,
  onImprove,
}: {
  check: ContentCheck;
  busy: boolean;
  onImprove: Improve;
}) {
  const rows = scoreReasons(check);
  return (
    <div className="email-score">
      <strong>{rows.length === 0 ? "Voto pieno" : `${check.score}/100`}</strong>
      {rows.length > 0 && (
        <ul>
          {rows.map((row) => (
            <li key={row.id}>
              <span className="email-score-row">
                <span className="email-score-reason">
                  {row.label}
                  <ImproveButton
                    title={row.label}
                    problems={row.problems}
                    disabled={busy}
                    onImprove={onImprove}
                  />
                </span>
                <strong>−{points(row.lost)}</strong>
              </span>
              {row.reasons.map((reason) => (
                <span key={reason.title} className="email-score-reason email-score-note">
                  {reason.title}
                  <ImproveButton
                    title={reason.title}
                    problems={reason.problems}
                    disabled={busy}
                    onImprove={onImprove}
                  />
                </span>
              ))}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Stamp({
  check,
  busy,
  failed,
  error,
  onImprove,
}: {
  check: ContentCheck | null;
  busy: boolean;
  failed: boolean;
  error: string | null;
  onImprove: Improve;
}) {
  const broken = failed && !busy;
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        openOnHover
        delay={150}
        closeDelay={150}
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
      <PopoverContent side="left" align="start" className="email-score-popup">
        {broken ? (
          (error ?? "Voto non disponibile")
        ) : check ? (
          <ScoreReasons
            check={check}
            busy={busy}
            onImprove={(problems) => {
              setOpen(false);
              onImprove(problems);
            }}
          />
        ) : (
          "Controllo in corso…"
        )}
      </PopoverContent>
    </Popover>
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
  onImprove,
}: {
  draftId: string | null;
  review: DraftReview | null;
  busy: boolean;
  error: string | null;
  overlay?: string | null;
  onImprove: Improve;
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
        <Stamp
          check={review?.check ?? null}
          busy={busy}
          failed={Boolean(error)}
          error={error}
          onImprove={onImprove}
        />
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
