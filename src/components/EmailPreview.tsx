import { useEffect, useState } from "react";
import { previewEmailClients } from "../api/email";
import type { ClientPreview, ContentCheck, DraftReview } from "../types";

export function gradeTone(grade: string | null | undefined) {
  if (!grade) return "pending";
  if (grade.startsWith("A")) return "good";
  if (grade === "B") return "fair";
  if (grade === "C") return "warn";
  return "bad";
}

function Stamp({
  check,
  busy,
  failed,
}: {
  check: ContentCheck | null;
  busy: boolean;
  failed: boolean;
}) {
  const broken = failed && !busy;
  return (
    <div
      className="email-stamp"
      data-tone={broken ? "bad" : gradeTone(check?.grade)}
      data-busy={busy || (!check && !broken)}
      role="img"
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
    </div>
  );
}

function useClientPreviews(
  draftId: string | null,
  review: DraftReview | null,
  dark: boolean,
  enabled: boolean,
) {
  const [state, setState] = useState<{
    key: string;
    previews: ClientPreview[] | null;
    failed: boolean;
  }>({ key: "", previews: null, failed: false });
  const key =
    enabled && draftId && review ? `${draftId}:${dark}:${review.html.length}:${review.text}` : "";
  useEffect(() => {
    if (!draftId || !key) return;
    let current = true;
    previewEmailClients(draftId, dark).then(
      (previews) => current && setState({ key, previews, failed: false }),
      () => current && setState({ key, previews: null, failed: true }),
    );
    return () => {
      current = false;
    };
  }, [draftId, dark, key]);
  return state.key === key ? state : { key, previews: null, failed: false };
}

const DARK_CLIENT = { computer: "apple-mail-macos", phone: "gmail-android" };

export function EmailPreview({
  draftId,
  senderName,
  subject,
  previewText,
  review,
  busy,
  error,
  onClientHints,
}: {
  draftId: string | null;
  senderName: string;
  subject: string;
  previewText: string;
  review: DraftReview | null;
  busy: boolean;
  error: string | null;
  onClientHints: (hints: string[]) => void;
}) {
  const [phone, setPhone] = useState(false);
  const [dark, setDark] = useState(false);
  const light = useClientPreviews(draftId, review, false, true);
  const night = useClientPreviews(draftId, review, true, dark);
  const lightPreviews = light.previews;
  useEffect(() => {
    onClientHints(lightPreviews ? lightPreviews.flatMap((preview) => preview.hints) : []);
  }, [lightPreviews, onClientHints]);
  const darkView = dark
    ? (night.previews?.find(
        (preview) => preview.client === (phone ? DARK_CLIENT.phone : DARK_CLIENT.computer),
      ) ?? null)
    : null;
  const html = dark ? (darkView?.html ?? "") : (review?.html ?? "");
  const initial = (senderName.trim()[0] ?? "?").toUpperCase();
  const empty =
    dark && night.failed
      ? "Anteprima scura non disponibile."
      : busy || dark
        ? "Preparo l'anteprima…"
        : (error ?? "Preparo l'anteprima…");
  return (
    <div className="email-preview">
      <div className="email-inbox-row" aria-label="Come appare nella casella">
        <span className="email-inbox-avatar" aria-hidden>
          {initial}
        </span>
        <div className="email-inbox-text">
          <div className="email-inbox-top">
            <strong>{senderName || "Mittente da scegliere"}</strong>
            <span>adesso</span>
          </div>
          <span className="email-inbox-subject">{subject || "Senza oggetto"}</span>
          <span className="email-inbox-snippet">{previewText}</span>
        </div>
      </div>
      <div className="email-desk" data-mobile={phone} data-dark={dark}>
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
        <Stamp check={review?.check ?? null} busy={busy} failed={Boolean(error)} />
      </div>
      <div className="email-view-bar">
        <div className="email-segment" role="radiogroup" aria-label="Schermo">
          <button type="button" role="radio" aria-checked={!phone} onClick={() => setPhone(false)}>
            Computer
          </button>
          <button type="button" role="radio" aria-checked={phone} onClick={() => setPhone(true)}>
            Telefono
          </button>
        </div>
        <div className="email-segment" role="radiogroup" aria-label="Tema">
          <button type="button" role="radio" aria-checked={!dark} onClick={() => setDark(false)}>
            Chiaro
          </button>
          <button type="button" role="radio" aria-checked={dark} onClick={() => setDark(true)}>
            Scuro
          </button>
        </div>
      </div>
    </div>
  );
}

export function CheckDetails({ check }: { check: ContentCheck }) {
  return (
    <details className="email-notes">
      <summary>Perché questo voto</summary>
      <ul className="email-bars">
        {check.categories.map((category) => (
          <li key={category.id}>
            <span>{category.label}</span>
            <span className="email-bar" aria-hidden>
              <span
                style={{ width: `${category.score}%` }}
                data-tone={category.score >= 85 ? "good" : category.score >= 60 ? "warn" : "bad"}
              />
            </span>
            <strong>{category.score}</strong>
          </li>
        ))}
      </ul>
      <ul className="email-findings">
        {check.findings.map((finding) => (
          <li key={finding.ruleId} data-severity={finding.severity}>
            <span className="email-finding-head">
              <strong>{finding.title}</strong>
              <span className="email-finding-tag">{finding.area}</span>
            </span>
            <span>{finding.fix}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}
