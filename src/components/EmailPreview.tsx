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

function Stamp({ check, busy }: { check: ContentCheck | null; busy: boolean }) {
  return (
    <div
      className="email-stamp"
      data-tone={gradeTone(check?.grade)}
      data-busy={busy}
      role="img"
      aria-label={check ? `Voto Nightmail ${check.grade}, ${check.score} su 100` : "Voto in arrivo"}
    >
      <span className="email-stamp-grade">{check?.grade ?? "…"}</span>
      <span className="email-stamp-score">{check ? `${check.score}/100` : "Nightmail"}</span>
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

function FixButton({
  hints,
  onFix,
}: {
  hints: string[];
  onFix: ((hints: string[]) => void) | null;
}) {
  if (!onFix || hints.length === 0) return null;
  return (
    <button type="button" className="email-compat-fix" onClick={() => onFix(hints)}>
      Sistema con l'IA
    </button>
  );
}

function CompatLine({
  previews,
  failed,
  selected,
  onFix,
}: {
  previews: ClientPreview[] | null;
  failed: boolean;
  selected: ClientPreview | null;
  onFix: ((hints: string[]) => void) | null;
}) {
  if (selected) {
    return selected.notes.length ? (
      <div className="email-compat" data-severity={selected.severity ?? "ok"}>
        <strong>Con {selected.label}:</strong>
        <ul>
          {selected.notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
        <FixButton hints={selected.hints} onFix={onFix} />
      </div>
    ) : (
      <p className="email-compat" data-severity="ok">
        Con {selected.label} si vede come nell'anteprima.
      </p>
    );
  }
  if (failed) return null;
  if (!previews) {
    return <p className="email-compat">Controllo come appare nei programmi di posta…</p>;
  }
  const changed = previews.filter((preview) => preview.notes.length > 0);
  if (!changed.length) {
    return (
      <p className="email-compat" data-severity="ok">
        Si vede bene in tutti gli {previews.length} programmi di posta provati.
      </p>
    );
  }
  return (
    <div
      className="email-compat"
      data-severity={changed.some((preview) => preview.severity === "error") ? "error" : "warning"}
    >
      <p>
        Si vede bene in {previews.length - changed.length} programmi su {previews.length}. Qualche
        dettaglio cambia con {changed.map((preview) => preview.label).join(", ")}: sceglilo in Vista
        per vedere cosa.
      </p>
      <FixButton hints={changed.flatMap((preview) => preview.hints)} onFix={onFix} />
    </div>
  );
}

export function EmailPreview({
  draftId,
  senderName,
  subject,
  previewText,
  review,
  busy,
  error,
  onFixClients,
}: {
  onFixClients: ((hints: string[]) => void) | null;
  draftId: string | null;
  senderName: string;
  subject: string;
  previewText: string;
  review: DraftReview | null;
  busy: boolean;
  error: string | null;
}) {
  const [phone, setPhone] = useState(false);
  const [view, setView] = useState("");
  const [dark, setDark] = useState(false);
  const light = useClientPreviews(draftId, review, false, true);
  const night = useClientPreviews(draftId, review, true, Boolean(view) && dark);
  const clients = view && dark ? night : light;
  const selected = view
    ? (clients.previews?.find((preview) => preview.client === view) ?? null)
    : null;
  const html = view ? (selected?.html ?? "") : (review?.html ?? "");
  const mobile = view ? Boolean(selected?.mobile) : phone;
  const initial = (senderName.trim()[0] ?? "?").toUpperCase();
  const options = light.previews ?? [];
  let empty = error ?? (busy ? "Preparo l'anteprima…" : "L'anteprima compare qui.");
  if (view && !selected)
    empty = clients.failed ? "Anteprima non disponibile." : "Preparo l'anteprima…";
  if (view && selected && !selected.html) {
    empty = `${selected.label} non si può mostrare qui: sotto trovi cosa cambia.`;
  }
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
      <div className="email-desk" data-mobile={mobile}>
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
        <Stamp check={review?.check ?? null} busy={busy} />
      </div>
      <div className="email-view-bar">
        <label className="email-view-pick">
          <span>Vista</span>
          <select value={view} onChange={(event) => setView(event.target.value)}>
            <option value="">Anteprima</option>
            {options.map((preview) => (
              <option key={preview.client} value={preview.client}>
                {preview.notes.length ? `${preview.label} (cambia qualcosa)` : preview.label}
              </option>
            ))}
          </select>
        </label>
        {view ? (
          <div className="email-segment" role="radiogroup" aria-label="Tema">
            <button type="button" role="radio" aria-checked={!dark} onClick={() => setDark(false)}>
              Chiaro
            </button>
            <button type="button" role="radio" aria-checked={dark} onClick={() => setDark(true)}>
              Scuro
            </button>
          </div>
        ) : (
          <div className="email-segment" role="radiogroup" aria-label="Schermo">
            <button
              type="button"
              role="radio"
              aria-checked={!phone}
              onClick={() => setPhone(false)}
            >
              Computer
            </button>
            <button type="button" role="radio" aria-checked={phone} onClick={() => setPhone(true)}>
              Telefono
            </button>
          </div>
        )}
      </div>
      <CompatLine
        previews={light.previews}
        failed={light.failed}
        selected={selected}
        onFix={onFixClients}
      />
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
