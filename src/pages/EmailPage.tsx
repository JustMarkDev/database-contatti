import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent as ReactClipboardEvent,
} from "react";
import {
  attachEmailAudience,
  changeEmailAudience,
  controlEmailCampaign,
  discardEmailDraft,
  extractEmailDocument,
  readProposalFile,
  fetchEmailImage,
  getEmailSetup,
  importEmailImages,
  getSenderStatus,
  launchEmailCampaign,
  listEmailCampaigns,
  loadEmailDraft,
  loadEmailRecipients,
  planEmailCampaign,
  previewCampaignAudience,
  reviewEmailDraft,
  reviseEmailCampaign,
  saveEmailDraft,
  saveEmailProfile,
  sendEmailCampaignTest,
  warmEmailAi,
  setEmailCampaignPacing,
  syncEmailSuppressions,
  uploadEmailImage,
} from "../api/email";
import {
  AUDIENCE_KEYS,
  emptyAudience,
  emptyGroup,
  forgetAudience,
  hasAnyFilter,
  loadSession,
  planRequest,
  recallAudience,
  rememberAudience,
  saveSession,
  usesDatabase,
  withRecipientList,
} from "../features/emailSession";
import { formatContactKind } from "../features/contactFormat";
import { describeLayout, documentHtml, readHtmlLayout } from "../features/htmlLayout";
import { mailPictures, proposalPage } from "../features/proposalImages";
import {
  cleanDocumentHtml,
  cleanPastedHtml,
  needsRichMessage,
  plainTextToHtml,
} from "../features/pasteHtml";
import { CampaignSheet } from "../components/CampaignSheet";
import { EmailPreview, gradeTone } from "../components/EmailPreview";
import { EmailHtmlEditor } from "../components/EmailHtmlEditor";
import { EmailVisualEditor } from "../components/EmailVisualEditor";
import { Icon, type IconName } from "../components/Icon";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card, CardContent, CardHeader } from "../components/ui/card";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import { toast } from "../components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "../components/ui/tooltip";
import { platform } from "../platform";
import type {
  AudienceGroup,
  AudiencePreview,
  CampaignAudience,
  CampaignPlan,
  CampaignSummary,
  DraftReview,
  EmailContent,
  EmailDocument,
  EmailImage,
  EmailPacing,
  EmailSelection,
  EmailSetup,
  RecipientList,
  SenderStatus,
} from "../types";

const REFRESH_MS = 30_000;
const STATE_LABELS: Record<string, string> = {
  draft: "Bozza",
  preparing: "In preparazione",
  scheduled: "Programmata",
  sending: "In invio",
  paused: "In pausa",
  done: "Inviata",
  failed: "Non riuscita",
  canceled: "Annullata",
};

const contactKindLabel = (kind: string) => `Contatto ${formatContactKind(kind).toLowerCase()}`;

const RECIPIENT_EXTENSIONS = [
  "txt",
  "csv",
  "tsv",
  "xlsx",
  "xlsm",
  "xlsb",
  "ods",
  "odt",
  "docx",
  "pdf",
];

const RECIPIENT_NOTE = "Inviando confermi di poter scrivere a questi contatti.";

async function pickRecipients(base: RecipientList | null): Promise<RecipientList | null> {
  const selected = await platform.openFiles({
    multiple: true,
    filters: [{ name: "Elenco destinatari", extensions: RECIPIENT_EXTENSIONS }],
  });
  const paths = Array.isArray(selected) ? selected : selected ? [selected] : [];
  if (paths.length === 0) return null;
  return loadEmailRecipients(paths, base);
}

const number = (value: number) => value.toLocaleString("it-IT");

function durationLabel(hours: number | null) {
  if (hours === null || !Number.isFinite(hours) || hours <= 0) return null;
  if (hours < 1) {
    const minutes = Math.max(1, Math.round(hours * 60));
    return `≈ ${minutes} min`;
  }
  if (hours < 24) {
    const value = Math.max(1, Math.ceil(hours));
    return `≈ ${value} ${value === 1 ? "ora" : "ore"}`;
  }
  const days = Math.max(1, Math.ceil(hours / 24));
  return `≈ ${days} ${days === 1 ? "giorno" : "giorni"}`;
}

function daysLabel(days: number | null) {
  if (days === null || !Number.isFinite(days) || days <= 0) return null;
  const value = Math.max(1, Math.ceil(days));
  return `≈ ${value} ${value === 1 ? "giorno" : "giorni"}`;
}

function errorText(error: unknown) {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

function SelectionChips({
  selection,
  format = (value) => value,
  disabled,
  onChange,
}: {
  selection: EmailSelection;
  format?: (value: string) => string;
  disabled?: boolean;
  onChange: (selection: EmailSelection) => void;
}) {
  const chips = [
    ...selection.include.map((value) => ({ value, excluded: false })),
    ...selection.exclude.map((value) => ({ value, excluded: true })),
  ];
  return (
    <>
      {chips.map(({ value, excluded }) => (
        <span key={`${excluded}-${value}`} className="email-chip" data-excluded={excluded}>
          {excluded && <span className="text-faint">tranne</span>}
          <strong>{format(value)}</strong>
          <button
            type="button"
            disabled={disabled}
            aria-label={`Togli ${format(value)}`}
            onClick={() =>
              onChange(
                excluded
                  ? { ...selection, exclude: selection.exclude.filter((item) => item !== value) }
                  : { ...selection, include: selection.include.filter((item) => item !== value) },
              )
            }
          >
            ×
          </button>
        </span>
      ))}
    </>
  );
}

function AudienceGroups({
  audience,
  disabled,
  hidden,
  onChange,
}: {
  audience: CampaignAudience;
  disabled?: boolean;
  hidden?: boolean;
  onChange: (audience: CampaignAudience) => void;
}) {
  const updateGroup = (index: number, patch: Partial<AudienceGroup>) =>
    onChange({
      ...audience,
      groups: audience.groups.map((group, position) =>
        position === index ? { ...group, ...patch } : group,
      ),
    });
  const removeGroup = (index: number) =>
    onChange({
      ...audience,
      groups: audience.groups.filter((_, position) => position !== index),
    });
  return (
    <div className="email-audience-groups" hidden={hidden}>
      {audience.groups.map((group, index) => (
        <div className="email-audience-group" key={index}>
          {audience.groups.length > 1 && (
            <div className="email-audience-group-head">
              <span className="settings-note">Gruppo {index + 1}</span>
              <button
                type="button"
                className="email-link"
                disabled={disabled}
                onClick={() => removeGroup(index)}
              >
                Rimuovi
              </button>
            </div>
          )}
          <div className="email-chips">
            {AUDIENCE_KEYS.map((key) => (
              <SelectionChips
                key={key}
                selection={group[key]}
                format={key === "contactKind" ? contactKindLabel : undefined}
                disabled={disabled}
                onChange={(selection) => updateGroup(index, { [key]: selection })}
              />
            ))}
            {group.includeUnknownArea && (
              <span className="email-chip">
                <strong>Anche senza zona</strong>
                <button
                  type="button"
                  disabled={disabled}
                  aria-label="Togli anche senza zona"
                  onClick={() => updateGroup(index, { includeUnknownArea: false })}
                >
                  &times;
                </button>
              </span>
            )}
            {group.excludeUnknownArea && (
              <span className="email-chip" data-excluded="true">
                <span className="text-faint">tranne</span>
                <strong>Senza zona</strong>
                <button
                  type="button"
                  disabled={disabled}
                  aria-label="Togli senza zona"
                  onClick={() => updateGroup(index, { excludeUnknownArea: false })}
                >
                  &times;
                </button>
              </span>
            )}
          </div>
        </div>
      ))}
    </div>
  );
}

function SenderStrip({ status }: { status: SenderStatus }) {
  const tone = status.standing
    ? "bad"
    : status.warmingUp
      ? "pending"
      : gradeTone(status.grade ?? undefined);
  const progress = status.needed > 0 ? Math.min(100, (status.sent / status.needed) * 100) : 100;
  const limit = status.unlimited ? null : `max ${number(status.dailyLimit ?? 0)} al giorno`;
  return (
    <div className="email-sender-strip" data-tone={tone}>
      <span className="email-sender-text">
        <strong>
          {status.standing
            ? "Nightmail ha limitato gli invii"
            : status.warmingUp
              ? "Mittente in rodaggio"
              : `Reputazione ${status.grade ?? "in calcolo"}`}
        </strong>
        <span>
          {status.warmingUp
            ? `${number(status.sent)}/${number(status.needed)} invii · voto a fine rodaggio`
            : (limit ?? "nessun limite giornaliero")}
          {status.warmingUp && limit ? ` · ${limit}` : ""}
        </span>
      </span>
      {status.warmingUp && (
        <span className="email-sender-progress" aria-hidden>
          <span style={{ width: `${progress}%` }} />
        </span>
      )}
      {status.factors.length > 0 && (
        <details className="email-sender-factors">
          <summary>Come si calcola</summary>
          <ul>
            {status.factors.map((factor) => (
              <li key={factor.key}>
                <span>{factor.label}</span>
                <strong>
                  {factor.score === null
                    ? "non ancora misurato"
                    : `${factor.score.toLocaleString("it-IT", { maximumFractionDigits: 0 })}/100`}
                </strong>
                <span className="text-faint">peso {factor.weight}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

const SUGGESTIONS = ["Più breve", "Più formale", "Più caloroso", "Testo più semplice"];

const CONTENT_KEYS = ["name", "subject", "previewText", "html"] as const;

function sameContent(a: EmailContent, b: EmailContent) {
  return CONTENT_KEYS.every((key) => a[key] === b[key]);
}

function usedAttachments(content: EmailContent, images: EmailImage[]) {
  const used = images
    .filter((image) => content.html.includes(image.src))
    .map((image) => image.attachmentId);
  return [...new Set([...content.attachments, ...used])];
}

function useNightmailDraft(
  content: EmailContent | null,
  enabled: boolean,
  initialId: string | null,
) {
  const [draftId, setDraftId] = useState<string | null>(initialId);
  const [review, setReview] = useState<DraftReview | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [contentError, setContentError] = useState<string | null>(null);
  const idRef = useRef<string | null>(initialId);
  const queue = useRef<Promise<unknown>>(Promise.resolve());
  const generation = useRef(0);

  useEffect(() => {
    if (!content || !enabled) return;
    const current = ++generation.current;
    setSaving(true);
    const timer = window.setTimeout(
      () => {
        queue.current = queue.current
          .catch(() => undefined)
          .then(async () => {
            if (current !== generation.current) return;
            try {
              const saved = await saveEmailDraft({ id: idRef.current, ...content });
              if (current !== generation.current) return;
              setContentError(saved.contentError);
              if (saved.contentError || !saved.id) return;
              idRef.current = saved.id;
              setDraftId(saved.id);
              const next = await reviewEmailDraft(saved.id);
              if (current === generation.current) {
                setReview(next);
                setError(null);
              }
            } catch (failure) {
              if (current === generation.current) setError(errorText(failure));
            } finally {
              if (current === generation.current) setSaving(false);
            }
          });
      },
      idRef.current ? 700 : 0,
    );
    return () => window.clearTimeout(timer);
  }, [content, enabled]);

  const adopt = useCallback((id: string | null) => {
    generation.current += 1;
    const previous = idRef.current;
    idRef.current = id;
    setDraftId(id);
    setReview(null);
    setError(null);
    setContentError(null);
    setSaving(false);
    return previous;
  }, []);

  const recheck = useCallback(() => {
    const id = idRef.current;
    if (!id) return;
    const current = generation.current;
    setSaving(true);
    reviewEmailDraft(id)
      .then(
        (next) => {
          if (current === generation.current) setReview(next);
        },
        (failure) => {
          if (current === generation.current) setError(errorText(failure));
        },
      )
      .finally(() => {
        if (current === generation.current) setSaving(false);
      });
  }, []);

  return { draftId, review, saving, error, contentError, adopt, recheck };
}

function readDataUrl(file: File) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () =>
      typeof reader.result === "string" ? resolve(reader.result) : reject(reader.error);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

function insertHtml(editor: HTMLElement, html: string) {
  editor.focus();
  const inserted =
    typeof document.execCommand === "function" && document.execCommand("insertHTML", false, html);
  if (!inserted) editor.insertAdjacentHTML("beforeend", html);
}

function MessageEditor({
  onChange,
  onLoading,
  loaded,
  page,
}: {
  onChange: (message: { text: string; html: string }) => void;
  onLoading: (count: number) => void;
  loaded?: { html: string; nonce: number } | null;
  page?: boolean;
}) {
  const editor = useRef<HTMLDivElement>(null);
  const loading = useRef(0);
  const [empty, setEmpty] = useState(true);

  const sync = useCallback(() => {
    const node = editor.current;
    if (!node) return;
    const text = node.textContent ?? "";
    const hasImage = node.querySelector("img") !== null;
    setEmpty(!text.trim() && !hasImage);
    onChange({ text, html: node.innerHTML });
  }, [onChange]);

  const track = useCallback(
    (delta: number) => {
      loading.current += delta;
      onLoading(loading.current);
    },
    [onLoading],
  );

  const resolveRemote = useCallback(() => {
    const node = editor.current;
    if (!node) return;
    const remote = Array.from(node.querySelectorAll<HTMLImageElement>("img")).filter((image) =>
      /^https?:\/\//i.test(image.getAttribute("src") ?? ""),
    );
    let failed = 0;
    let left = remote.length;
    for (const image of remote) {
      const url = image.getAttribute("src") ?? "";
      image.removeAttribute("src");
      image.dataset.loading = "true";
      track(1);
      fetchEmailImage(url)
        .then((data) => {
          image.src = data;
          delete image.dataset.loading;
        })
        .catch(() => {
          image.remove();
          failed += 1;
        })
        .finally(() => {
          track(-1);
          left -= 1;
          sync();
          if (left === 0 && failed > 0) {
            toast.error(
              failed === 1
                ? "Un'immagine non si è potuta copiare: aggiungila dopo con «Immagine»."
                : `${failed} immagini non si sono potute copiare: aggiungile dopo con «Immagine».`,
            );
          }
        });
    }
  }, [sync, track]);

  useEffect(() => {
    const node = editor.current;
    if (!loaded || !node) return;
    node.innerHTML = loaded.html;
    sync();
    resolveRemote();
    node.focus();
  }, [loaded, resolveRemote, sync]);

  function paste(event: ReactClipboardEvent<HTMLDivElement>) {
    const node = editor.current;
    if (!node) return;
    const html = event.clipboardData.getData("text/html");
    const files = Array.from(event.clipboardData.files).filter((file) =>
      file.type.startsWith("image/"),
    );
    if (html.trim()) {
      event.preventDefault();
      insertHtml(node, cleanPastedHtml(html));
      resolveRemote();
      sync();
      return;
    }
    if (files.length) {
      event.preventDefault();
      track(files.length);
      for (const file of files) {
        readDataUrl(file)
          .then((data) => insertHtml(node, `<img src="${data}" alt="">`))
          .catch(() => toast.error("Immagine non leggibile."))
          .finally(() => {
            track(-1);
            sync();
          });
      }
      return;
    }
    const text = event.clipboardData.getData("text/plain");
    if (text) {
      event.preventDefault();
      if (
        typeof document.execCommand !== "function" ||
        !document.execCommand("insertText", false, text)
      ) {
        node.append(text);
      }
      sync();
    }
  }

  return (
    <div
      ref={editor}
      role="textbox"
      aria-multiline="true"
      aria-label="Cosa vuoi dire"
      tabIndex={0}
      contentEditable
      suppressContentEditableWarning
      className="native-textarea email-start-message"
      data-empty={empty}
      data-page={page || undefined}
      data-placeholder="Scrivi l'idea o incolla l'email pronta"
      onInput={sync}
      onPaste={paste}
    />
  );
}

type Outline = { name: string; subject: string; previewText: string };

type PrepareInput = {
  audience: CampaignAudience;
  summary: string;
  message: string;
  outline: Outline | null;
};

type Proposal = {
  path: string;
  document: EmailDocument;
  missing: string[];
  page: string;
  html: string;
  outline: Outline;
};

async function readProposal(path: string, document: EmailDocument, folder: string | null) {
  const { page, missing } = await proposalPage(document.content, {
    file: (reference) => readProposalFile(path, folder, reference),
    download: fetchEmailImage,
  });
  const layout = await readHtmlLayout(documentHtml(page));
  if (!layout.html.trim()) throw new Error("La proposta non contiene testo leggibile.");
  const outline = describeLayout(layout.html, layout.title, document.name);
  const proposal: Proposal = {
    path,
    document,
    missing,
    page: layout.page,
    html: layout.html,
    outline: { ...outline, previewText: layout.previewText || outline.previewText },
  };
  return proposal;
}

function MissingPictures({
  names,
  disabled,
  onChoose,
}: {
  names: string[];
  disabled: boolean;
  onChoose: () => void;
}) {
  const shown = names.slice(0, 4).join(", ");
  const others = names.length > 4 ? ` e altre ${names.length - 4}` : "";
  return (
    <div className="email-missing" role="status">
      <span>
        {names.length === 1 ? "Manca 1 immagine" : `Mancano ${names.length} immagini`}: {shown}
        {others}. {names.length === 1 ? "Non è" : "Non sono"} accanto al file HTML.
      </span>
      <Button type="button" variant="outline" size="sm" disabled={disabled} onClick={onChoose}>
        Scegli la cartella
      </Button>
    </div>
  );
}

function StartForm({
  busy,
  onPrepare,
}: {
  busy: boolean;
  onPrepare: (input: PrepareInput) => void;
}) {
  const [proposal, setProposal] = useState<Proposal | null>(null);
  const [audience, setAudience] = useState<CampaignAudience>(emptyAudience);
  const [summary, setSummary] = useState("");
  const [recipientsLoading, setRecipientsLoading] = useState(false);
  const [resolving, setResolving] = useState(false);
  const [keepLayout, setKeepLayout] = useState(false);
  const [who, setWho] = useState("");
  const [message, setMessage] = useState({ text: "", html: "" });
  const [loading, setLoading] = useState(0);
  const [documentName, setDocumentName] = useState<string | null>(null);
  const [documentLoading, setDocumentLoading] = useState(false);
  const [loadedDocument, setLoadedDocument] = useState<{ html: string; nonce: number } | null>(
    null,
  );
  const recipients = audience.list ?? null;
  const working = busy || resolving;
  const rich = needsRichMessage(message.text, message.html);
  const images = (message.html.match(/<img\b/gi) ?? []).length;
  const databaseFiltered = usesDatabase(audience) && hasAnyFilter({ groups: audience.groups });
  const ready = proposal !== null || Boolean(message.text.trim()) || images > 0;
  const note = documentLoading
    ? "Leggo la proposta…"
    : loading
      ? "Copio le immagini…"
      : documentName && !proposal
        ? documentName
        : images
          ? images === 1
            ? "1 immagine"
            : `${images} immagini`
          : "";

  async function applyAudience(
    instruction: string,
    current: CampaignAudience,
    currentSummary: string,
  ) {
    const request = instruction.trim();
    if (!request) return null;
    setResolving(true);
    try {
      const next = await changeEmailAudience({
        audience: current,
        summary: currentSummary,
        instruction: request,
      });
      setAudience(next.audience);
      setSummary(next.summary);
      return next;
    } catch (error) {
      toast.error(errorText(error));
      return null;
    } finally {
      setResolving(false);
    }
  }

  async function addTyped() {
    if (!who.trim() || working) return;
    const next = await applyAudience(who, audience, summary);
    if (next) setWho("");
  }

  async function loadRecipients() {
    setRecipientsLoading(true);
    try {
      const list = await pickRecipients(recipients);
      if (list) {
        setAudience((current) => withRecipientList(current, list));
        setSummary(`Elenco caricato: ${list.name}`);
      }
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setRecipientsLoading(false);
    }
  }

  function removeRecipients() {
    setAudience((current) => withRecipientList(current, null));
    setSummary("");
  }

  async function loadDocument() {
    const selected = await platform.openFiles({
      multiple: false,
      filters: [
        {
          name: "Proposta",
          extensions: ["pdf", "docx", "html", "htm", "txt", "md"],
        },
      ],
    });
    const path = Array.isArray(selected) ? selected[0] : selected;
    if (!path) return;
    setDocumentLoading(true);
    try {
      const document = await extractEmailDocument(path);
      if (document.kind === "html") {
        setProposal(await readProposal(path, document, null));
        toast.success("Proposta caricata", { description: document.name });
        return;
      }
      const html =
        document.kind === "layout"
          ? cleanDocumentHtml(document.content)
          : plainTextToHtml(document.content);
      if (!html.trim()) throw new Error("La proposta non contiene testo leggibile.");
      setProposal(null);
      setLoadedDocument({ html, nonce: Date.now() });
      setDocumentName(document.name);
      setKeepLayout(document.kind === "layout");
      toast.success("Proposta caricata", { description: document.name });
      const skipped = document.skipped ?? 0;
      if (skipped > 0) {
        toast.error(
          skipped === 1
            ? "Un'immagine del documento ha un formato non leggibile."
            : `${skipped} immagini del documento hanno un formato non leggibile.`,
        );
      }
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setDocumentLoading(false);
    }
  }

  async function choosePictures(current: Proposal) {
    const folder = await platform.openFiles({ directory: true, multiple: false });
    if (typeof folder !== "string") return;
    setDocumentLoading(true);
    try {
      setProposal(await readProposal(current.path, current.document, folder));
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setDocumentLoading(false);
    }
  }

  return (
    <Card className="island-section">
      <CardHeader className="section-heading">
        <h2>Nuova email</h2>
      </CardHeader>
      <CardContent>
        <form
          className="email-start"
          onSubmit={async (event) => {
            event.preventDefault();
            if (working) return;
            let chosen = audience;
            let described = summary;
            if (who.trim()) {
              const next = await applyAudience(who, audience, summary);
              if (!next) return;
              chosen = next.audience;
              described = next.summary;
              setWho("");
            }
            if (!hasAnyFilter(chosen)) return;
            const asHtml = rich || Boolean(documentName);
            const body = keepLayout
              ? cleanDocumentHtml(message.html)
              : asHtml
                ? cleanPastedHtml(message.html)
                : message.text.trim();
            onPrepare({
              audience: chosen,
              summary: described,
              message: proposal?.html ?? body,
              outline:
                proposal?.outline ??
                (keepLayout ? describeLayout(body, "", documentName ?? "") : null),
            });
          }}
        >
          <div className="email-source">
            <div className="email-source-head">
              <span className="email-field-label">A chi?</span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void loadRecipients()}
                disabled={recipientsLoading || working}
              >
                <Icon name="upload" size={16} className="size-4 text-faint" />
                {recipientsLoading ? "Leggo…" : recipients ? "Aggiungi elenco" : "Carica elenco"}
              </Button>
            </div>
            {recipients && (
              <div className="email-chips">
                <RecipientChip list={recipients} disabled={working} onRemove={removeRecipients} />
              </div>
            )}
            <AudienceGroups
              audience={audience}
              disabled={working}
              hidden={!databaseFiltered}
              onChange={(next) => setAudience(next)}
            />
            <div className="email-inline-ask">
              <Input
                aria-label="A chi la mandi"
                value={who}
                disabled={working}
                onChange={(event) => setWho(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
                  event.preventDefault();
                  void addTyped();
                }}
                placeholder={
                  databaseFiltered
                    ? "Es. solo Lombardia"
                    : recipients
                      ? "Es. contatti personali"
                      : "Es. parrocchie del Nord"
                }
              />
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={!who.trim() || working}
                onClick={() => void addTyped()}
              >
                {resolving ? "Aggiorno…" : "Aggiungi"}
              </Button>
            </div>
          </div>
          <div className="email-source">
            <div className="email-source-head">
              <span className="email-field-label">Cosa vuoi dire?</span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void loadDocument()}
                disabled={documentLoading || working || loading > 0}
              >
                <Icon name="upload" size={16} className="size-4 text-faint" />
                {documentLoading ? "Leggo…" : "Carica proposta"}
              </Button>
            </div>
            {proposal ? (
              <div className="email-proposal">
                <div className="email-chips">
                  <span className="email-chip">
                    <strong>{proposal.document.name}</strong>
                    <button
                      type="button"
                      disabled={working}
                      aria-label="Togli proposta"
                      onClick={() => setProposal(null)}
                    >
                      &times;
                    </button>
                  </span>
                </div>
                {proposal.missing.length > 0 && (
                  <MissingPictures
                    names={proposal.missing}
                    disabled={working || documentLoading}
                    onChoose={() => void choosePictures(proposal)}
                  />
                )}
                <iframe
                  title="Anteprima della proposta"
                  sandbox=""
                  srcDoc={proposal.page}
                  className="email-proposal-frame"
                />
              </div>
            ) : (
              <MessageEditor
                onChange={setMessage}
                onLoading={setLoading}
                loaded={loadedDocument}
                page={keepLayout}
              />
            )}
          </div>
          <div className="email-start-foot">
            <span className="settings-note" aria-live="polite">
              {note}
            </span>
            <Button
              type="submit"
              disabled={
                (!hasAnyFilter(audience) && !who.trim()) || !ready || working || loading > 0
              }
            >
              <Icon name="sparkle" size={16} className="size-4" />
              {busy ? "Preparo l'email…" : "Prepara l'email"}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

function RecipientChip({
  list,
  disabled,
  onRemove,
}: {
  list: RecipientList;
  disabled?: boolean;
  onRemove: () => void;
}) {
  return (
    <span className="email-chip">
      <strong>{list.name}</strong>
      <button type="button" disabled={disabled} aria-label="Togli elenco" onClick={onRemove}>
        &times;
      </button>
    </span>
  );
}

function RailButton({
  icon,
  label,
  disabled,
  onClick,
}: {
  icon: IconName;
  label: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <button type="button" aria-label={label} disabled={disabled} onClick={onClick}>
            <Icon name={icon} size={16} className="size-4" />
          </button>
        }
      />
      <TooltipContent side="right">{label}</TooltipContent>
    </Tooltip>
  );
}

type ResumeRequest = { id: string; nonce: number; copy: boolean };

function Composer({
  setup,
  senderStatus,
  active,
  resume,
  onCampaignsChanged,
  onSetupChange,
  onDraftChange,
  onResumed,
}: {
  setup: EmailSetup;
  senderStatus: SenderStatus | null;
  active: boolean;
  resume: ResumeRequest | null;
  onResumed: () => void;
  onCampaignsChanged: () => void;
  onSetupChange: (setup: EmailSetup) => void;
  onDraftChange: (id: string | null) => void;
}) {
  const [initial] = useState(() => loadSession());
  const [plan, setPlan] = useState<CampaignPlan | null>(initial?.plan ?? null);
  const [content, setContent] = useState<EmailContent | null>(initial?.content ?? null);
  const [images, setImages] = useState<EmailImage[]>(initial?.images ?? []);
  const [preview, setPreview] = useState<AudiencePreview | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [ai, setAi] = useState<{
    changes: string[];
    before: EmailContent;
    scoreBefore: number | null;
  } | null>(null);
  const [aiBusy, setAiBusy] = useState<string | null>(null);
  const [completing, setCompleting] = useState(false);
  const completion = useRef(0);
  const revisionRun = useRef(0);
  const [ask, setAsk] = useState("");
  const [audienceAsk, setAudienceAsk] = useState("");
  const [ready, setReady] = useState<CampaignSummary | null>(null);
  const [pacingMode, setPacingMode] = useState<EmailPacing["mode"]>("recommended");
  const [perDay, setPerDay] = useState("1000");
  const [speedShare, setSpeedShare] = useState("0.5");
  const [studioTab, setStudioTab] = useState<"write" | "send">("write");
  const [view, setView] = useState<"preview" | "text" | "html">("preview");
  const [postalAddress, setPostalAddress] = useState(setup.postalAddress ?? "");
  const [savingProfile, setSavingProfile] = useState(false);
  const previewGeneration = useRef(0);

  const saved = useMemo(
    () => content && { ...content, attachments: usedAttachments(content, images) },
    [content, images],
  );
  const nightmail = useNightmailDraft(saved, active, initial?.draftId ?? null);

  useEffect(() => {
    saveSession(plan && content ? { plan, content, images, draftId: nightmail.draftId } : null);
  }, [plan, content, images, nightmail.draftId]);

  useEffect(() => {
    if (plan && nightmail.draftId && hasAnyFilter(plan.audience)) {
      rememberAudience(nightmail.draftId, { audience: plan.audience, summary: plan.summary });
    }
  }, [plan, nightmail.draftId]);

  useEffect(() => {
    onDraftChange(nightmail.draftId);
  }, [nightmail.draftId, onDraftChange]);

  const audience = plan?.audience;
  useEffect(() => {
    if (!audience || !active) return;
    if (!hasAnyFilter(audience)) {
      setPreview(null);
      return;
    }
    const current = ++previewGeneration.current;
    const timer = window.setTimeout(() => {
      previewCampaignAudience(audience).then(
        (result) => {
          if (current === previewGeneration.current) setPreview(result);
        },
        (error) => {
          if (current === previewGeneration.current) toast.error(errorText(error));
        },
      );
    }, 150);
    return () => window.clearTimeout(timer);
  }, [audience, active]);

  const drafting = content !== null;
  useEffect(() => {
    if (drafting && active) warmEmailAi().catch(() => undefined);
  }, [drafting, active]);

  const currentScore = nightmail.review?.check?.score ?? null;
  const revise = useCallback(
    async (instruction: string, label: string, problems: string[] = []) => {
      if (!content) return false;
      const session = completion.current;
      const runId = ++revisionRun.current;
      setAiBusy(label);
      try {
        const revision = await reviseEmailCampaign({
          campaignId: nightmail.draftId,
          subject: content.subject,
          previewText: content.previewText,
          html: content.html,
          images: images.map(({ src, name }) => ({ src, name })),
          instruction,
          problems,
          audience: plan?.summary ?? "",
        });
        if (session !== completion.current || runId !== revisionRun.current) return false;
        const next = {
          ...content,
          subject: revision.subject,
          previewText: revision.previewText,
          html: revision.html,
        };
        const found = revision.images ?? [];
        if (found.length > 0) setImages((current) => [...current, ...found]);
        if (!sameContent(next, content)) {
          setAi((current) => ({
            changes: revision.changes,
            before: content,
            scoreBefore: current?.scoreBefore ?? currentScore,
          }));
          setContent((current) =>
            current
              ? {
                  ...current,
                  html: next.html,
                  subject: next.subject === content.subject ? current.subject : next.subject,
                  previewText:
                    next.previewText === content.previewText
                      ? current.previewText
                      : next.previewText,
                }
              : current,
          );
        }
        return true;
      } catch (error) {
        if (session === completion.current && runId === revisionRun.current) {
          toast.error(errorText(error));
        }
        return false;
      } finally {
        if (runId === revisionRun.current) setAiBusy(null);
      }
    },
    [content, images, currentScore, nightmail.draftId],
  );

  const stopCompleting = useCallback(() => {
    completion.current += 1;
    setCompleting(false);
  }, []);

  const clear = useCallback(() => {
    stopCompleting();
    setPlan(null);
    setContent(null);
    setImages([]);
    setPreview(null);
    setReady(null);
    setAi(null);
    setAsk("");
    setAudienceAsk("");
  }, [stopCompleting]);

  const resumeId = resume?.id;
  const resumeNonce = resume?.nonce;
  const resumeCopy = resume?.copy ?? false;
  useEffect(() => {
    if (!resumeId || resumeNonce === undefined) return;
    let current = true;
    setBusy("resume");
    loadEmailDraft(resumeId)
      .then((loaded) => {
        if (!current) return;
        const remembered = recallAudience(resumeId);
        clear();
        nightmail.adopt(resumeCopy ? null : resumeId);
        setPlan({
          audience: remembered?.audience ?? emptyAudience(),
          summary: remembered?.summary ?? "",
          name: loaded.name,
          subject: loaded.subject,
          previewText: loaded.previewText,
          html: loaded.html,
        });
        setContent({
          name: loaded.name,
          subject: loaded.subject,
          previewText: loaded.previewText,
          html: loaded.html,
          attachments: loaded.attachments,
        });
      })
      .catch((error) => current && toast.error(errorText(error)))
      .finally(() => {
        if (!current) return;
        setBusy(null);
        onResumed();
      });
    return () => {
      current = false;
    };
  }, [resumeId, resumeNonce, resumeCopy, clear, nightmail.adopt, onResumed]);

  function open(next: CampaignPlan, pasted: EmailImage[]) {
    stopCompleting();
    nightmail.adopt(null);
    setPreview(null);
    setReady(null);
    setAi(null);
    setImages(pasted);
    setPlan(next);
    setContent({
      name: next.name,
      subject: next.subject,
      previewText: next.previewText,
      html: next.html,
      attachments: [],
    });
  }

  async function complete(opened: CampaignPlan, request: Parameters<typeof planEmailCampaign>[0]) {
    const current = completion.current;
    setCompleting(true);
    try {
      const next = await planEmailCampaign(request);
      if (current !== completion.current) return;
      setPlan((plan) =>
        plan?.audience === opened.audience ? { ...plan, summary: next.summary } : plan,
      );
      const pick = (key: keyof Outline, value: string) =>
        value === opened[key] && next[key].trim() ? next[key] : value;
      setContent(
        (content) =>
          content && {
            ...content,
            name: pick("name", content.name),
            subject: pick("subject", content.subject),
            previewText: pick("previewText", content.previewText),
          },
      );
    } catch (error) {
      if (current === completion.current) toast.error(errorText(error));
    } finally {
      if (current === completion.current) setCompleting(false);
    }
  }

  async function prepare({ audience, summary, message: what, outline }: PrepareInput) {
    setBusy("plan");
    try {
      let body = what;
      let pasted: EmailImage[] = [];
      if (/<img\b/i.test(what)) {
        const imported = await importEmailImages(await mailPictures(what));
        body = imported.html;
        pasted = imported.images;
        if (imported.dropped > 0) {
          toast.error(
            imported.dropped === 1
              ? "Un'immagine non si è potuta caricare."
              : `${imported.dropped} immagini non si sono potute caricare.`,
          );
        }
      }
      const recipients = audience.list ?? null;
      const target = summary || (recipients ? `elenco caricato «${recipients.name}»` : "");
      const input = {
        ...(outline ? { request: target, message: body } : planRequest(target, body)),
        keepLayout: outline !== null,
        recipients,
        combine: audience.combine ?? false,
        audience,
      };
      if (outline) {
        const opened: CampaignPlan = {
          ...outline,
          html: body,
          audience,
          summary: target,
        };
        open(opened, pasted);
        void complete(opened, input);
        return;
      }
      open(await planEmailCampaign(input), pasted);
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  async function changeAudience(request: string) {
    if (!plan || !request.trim()) return;
    setBusy("audience");
    try {
      const next = await changeEmailAudience({
        audience: usesDatabase(plan.audience)
          ? plan.audience
          : { ...plan.audience, groups: [emptyGroup()] },
        summary: plan.summary,
        instruction: request,
      });
      setReady(null);
      setPlan((current) =>
        current ? { ...current, audience: next.audience, summary: next.summary } : current,
      );
      setAudienceAsk("");
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  function editByHand(patch: Partial<EmailContent>) {
    setAi(null);
    setContent((current) => current && { ...current, ...patch });
  }

  async function askAi(instruction: string) {
    if (!instruction.trim()) return;
    setView("preview");
    if (await revise(instruction, "Applico la modifica…")) setAsk("");
  }

  async function pickImage() {
    try {
      const picked = await platform.openFiles({
        multiple: false,
        filters: [{ name: "Immagini", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
      });
      const path = Array.isArray(picked) ? picked[0] : picked;
      if (!path) return null;
      const image = await uploadEmailImage(path);
      setImages((current) => [...current, image]);
      return image;
    } catch (error) {
      toast.error(errorText(error));
      return null;
    }
  }

  async function addImage() {
    const picked = await platform.openFiles({
      multiple: false,
      filters: [{ name: "Immagini", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
    });
    const path = Array.isArray(picked) ? picked[0] : picked;
    if (!path) return;
    setView("preview");
    setAiBusy("Carico l'immagine…");
    try {
      const image = await uploadEmailImage(path);
      setImages((current) => [...current, image]);
      if (!content) return;
      setAiBusy("Inserisco l'immagine…");
      const direction = ask.trim();
      const revision = await reviseEmailCampaign({
        campaignId: nightmail.draftId,
        subject: content.subject,
        previewText: content.previewText,
        html: content.html,
        images: [...images, image].map(({ src, name }) => ({ src, name })),
        instruction: direction
          ? `${direction}. Usa l'immagine «${image.name}» (src="${image.src}") nel punto più adatto, a tutta larghezza, con un testo alternativo descrittivo.`
          : `Inserisci l'immagine «${image.name}» (src="${image.src}") nel punto più adatto, a tutta larghezza, con un testo alternativo descrittivo.`,
        problems: [],
        audience: plan?.summary ?? "",
      });
      const found = revision.images ?? [];
      if (found.length > 0) setImages((current) => [...current, ...found]);
      setAi({ changes: revision.changes, before: content, scoreBefore: currentScore });
      setContent({
        ...content,
        subject: revision.subject,
        previewText: revision.previewText,
        html: revision.html,
      });
      if (direction) setAsk("");
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setAiBusy(null);
    }
  }

  async function saveProfile() {
    const sender = setup.sender;
    if (savingProfile || !sender || postalAddress.trim() === (setup.postalAddress ?? "").trim()) {
      return;
    }
    setSavingProfile(true);
    try {
      const next = await saveEmailProfile({
        senderEmail: sender.email,
        senderName: sender.name,
        postalAddress: postalAddress.trim() || undefined,
      });
      onSetupChange(next);
      setPostalAddress(next.postalAddress ?? "");
      if (content) {
        await saveEmailDraft({
          id: nightmail.draftId,
          ...content,
          attachments: usedAttachments(content, images),
        });
        nightmail.recheck();
      }
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSavingProfile(false);
    }
  }

  async function sendTest() {
    const to = setup.sender?.email;
    if (!nightmail.draftId || !to) return;
    setBusy("test");
    try {
      await sendEmailCampaignTest(nightmail.draftId, to);
      toast.success("Prova inviata", { description: to });
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  async function send() {
    if (!plan || !nightmail.draftId) return;
    stopCompleting();
    let target = ready;
    if (!target) {
      setBusy("attach");
      try {
        target = await attachEmailAudience(nightmail.draftId, plan.audience);
        setReady(target);
        if (target.verdict === "ramp_required") setPacingMode("recommended");
        onCampaignsChanged();
      } catch (error) {
        toast.error(errorText(error));
        return;
      } finally {
        setBusy(null);
      }
    }
    const desiredPerDay = Number(perDay);
    const desiredShare = Number(speedShare);
    const rateShare = Number.isFinite(desiredShare) ? desiredShare : 0.5;
    const validPerDay = Number.isFinite(desiredPerDay) && desiredPerDay >= 100;
    const rampRequired = target.verdict === "ramp_required" && pacingMode !== "recommended";
    const effectiveMode = rampRequired ? "recommended" : pacingMode;
    const pacing: EmailPacing = {
      mode: effectiveMode,
      perDay: effectiveMode === "perDay" && validPerDay ? desiredPerDay : null,
      rateShare,
    };
    const pacingDays =
      effectiveMode === "perDay" && validPerDay
        ? Math.max(1, Math.ceil((target.eligible ?? 0) / desiredPerDay))
        : null;
    const eligible = target.eligible ?? 0;
    const hourly = senderStatus?.perHour ?? null;
    const fullEstimate = durationLabel(
      hourly && eligible > 0 ? eligible / (hourly * (rateShare / 0.5)) : null,
    );
    const notes = [
      target.skipped
        ? `${number(target.skipped)} indirizzi saltati perché disiscritti o a rischio.`
        : "",
      senderStatus?.warmingUp && eligible > senderStatus.needed - senderStatus.sent
        ? "Mittente in rodaggio: dopo il voto l'invio prosegue da solo."
        : "",
      effectiveMode === "recommended"
        ? target.planDays
          ? `Spedizione graduale consigliata in ${target.planDays} giorni.`
          : "Spedizione graduale consigliata: Nightmail divide l'invio in lotti giornalieri."
        : effectiveMode === "perDay"
          ? `Massimo ${number(pacing.perDay ?? 0)} messaggi al giorno (circa ${
              pacingDays === 1 ? "1 giorno" : `${pacingDays} giorni`
            }).`
          : `Nessun limite giornaliero: ${fullEstimate ?? "più veloce possibile"}.`,
      rateShare < 0.5 ? "Velocità ridotta per non fare raffiche." : "",
    ].filter(Boolean);
    const ok = await confirmDialog({
      title: `Inviare a ${number(eligible)} contatti?`,
      description: notes.join(" ") || "Puoi mettere in pausa quando vuoi.",
      actionLabel: "Invia",
    });
    if (!ok) return;
    setBusy("launch");
    try {
      await launchEmailCampaign(target.id, pacing);
      toast.success(
        rampRequired ? "Invio avviato con il ritmo graduale consigliato" : "Invio avviato",
      );
      nightmail.adopt(null);
      clear();
      onCampaignsChanged();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  async function restart() {
    const ok = await confirmDialog({
      title: "Eliminare la bozza?",
      description: content?.name || "La bozza aperta",
      actionLabel: "Elimina",
      variant: "destructive",
    });
    if (!ok) return;
    const id = nightmail.adopt(null);
    clear();
    if (id) {
      forgetAudience(id);
      await discardEmailDraft(id).catch((error) => toast.error(errorText(error)));
      onCampaignsChanged();
    }
  }

  const setRecipients = (list: RecipientList | null) => {
    setReady(null);
    setPreview(null);
    setPlan((current) =>
      current
        ? {
            ...current,
            summary: list ? `Elenco caricato: ${list.name}` : "",
            audience: withRecipientList(current.audience, list),
          }
        : current,
    );
  };

  async function addRecipients() {
    setBusy("audience");
    try {
      const list = await pickRecipients(plan?.audience.list ?? null);
      if (list) setRecipients(list);
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  if (!plan || !content) {
    return (
      <StartForm
        busy={busy === "plan" || busy === "resume"}
        onPrepare={(input) => void prepare(input)}
      />
    );
  }

  const review = nightmail.review;
  const check = review?.check ?? null;
  const working = aiBusy !== null || nightmail.saving;
  const problem =
    nightmail.error ?? nightmail.contentError ?? (review && !check ? review.checkError : null);
  const scoreChange =
    ai && ai.scoreBefore !== null && check && !working && check.score !== ai.scoreBefore
      ? { from: ai.scoreBefore, to: check.score }
      : null;
  const locked = busy === "attach" || busy === "launch";
  const filtered = hasAnyFilter(plan.audience);
  const recipientList = plan.audience.list;
  const fromDatabase = usesDatabase(plan.audience);
  const databaseFiltered = fromDatabase && hasAnyFilter({ groups: plan.audience.groups });
  const total = ready?.eligible ?? preview?.total ?? 0;
  const perDayValue = Number(perDay);
  const validPerDay = Number.isInteger(perDayValue) && perDayValue >= 100;
  const pacingDays = validPerDay && total > 0 ? Math.max(1, Math.ceil(total / perDayValue)) : null;
  const speedValue = Number(speedShare);
  const effectiveShare = Number.isFinite(speedValue) && speedValue > 0 ? speedValue : 0.5;
  const speedFactor = effectiveShare / 0.5;
  const hourlyRate = senderStatus?.perHour ?? null;
  const hourlyThroughput = hourlyRate ? hourlyRate * speedFactor : null;
  const fullEstimate =
    total > 0 && hourlyThroughput ? durationLabel(total / hourlyThroughput) : null;
  const gradualLimit = senderStatus?.dailyLimit ?? null;
  const gradualDays =
    ready?.planDays ??
    (gradualLimit && total > 0 ? Math.max(1, Math.ceil(total / gradualLimit)) : null);
  const gradualEstimate = daysLabel(gradualDays);
  const rampRequired = ready?.verdict === "ramp_required";
  const pacingBlock =
    rampRequired && pacingMode !== "recommended"
      ? "Richiesto il ritmo graduale."
      : pacingMode === "perDay" && !validPerDay
        ? "Minimo 100 al giorno."
        : null;
  const sendBlock = !setup.ready
    ? (setup.problem ?? "Scegli il mittente.")
    : completing
      ? "L'IA sta preparando l'email."
      : !filtered
        ? "Scegli i destinatari."
        : pacingBlock;
  const aiChanges = ai ? (
    <div className="email-ai-changes">
      <span>
        {scoreChange ? `Voto da ${scoreChange.from} a ${scoreChange.to}.` : "Email modificata."}
      </span>
      <button
        type="button"
        className="email-link"
        disabled={working}
        onClick={() => {
          setContent(ai.before);
          setAi(null);
        }}
      >
        Annulla
      </button>
      {ai.changes.length > 0 && (
        <details>
          <summary>Cosa è cambiato</summary>
          <ul>
            {ai.changes.map((change) => (
              <li key={change}>{change}</li>
            ))}
          </ul>
        </details>
      )}
    </div>
  ) : null;

  return (
    <Card className="island-section email-studio">
      <CardHeader className="email-studio-header">
        <span className="email-title-field" data-value={content.name || "Nuova email"}>
          <input
            className="email-title-input"
            aria-label="Nome campagna"
            value={content.name}
            size={1}
            maxLength={120}
            placeholder="Nuova email"
            disabled={locked}
            onChange={(event) => editByHand({ name: event.target.value })}
            onBlur={() => {
              if (!content.name.trim()) editByHand({ name: "Nuova email" });
            }}
          />
        </span>
        <span className="email-studio-eyebrow">Bozza</span>
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                variant="ghost"
                size="icon-sm"
                className="email-studio-delete"
                aria-label="Elimina bozza"
                disabled={busy !== null}
                onClick={() => void restart()}
              >
                <Icon name="delete" size={16} className="size-4" />
              </Button>
            }
          />
          <TooltipContent>Elimina bozza</TooltipContent>
        </Tooltip>
      </CardHeader>
      <CardContent className="email-studio-content">
        <div className="email-studio-tabs" role="tablist" aria-label="Passaggi dell'email">
          {(
            [
              ["write", "1", "Scrivi"],
              ["send", "2", "Invia"],
            ] as const
          ).map(([tab, step, label]) => (
            <button
              key={tab}
              type="button"
              role="tab"
              aria-selected={studioTab === tab}
              onClick={() => setStudioTab(tab)}
            >
              <span className="email-tab-step">{step}</span>
              {label}
            </button>
          ))}
        </div>

        {studioTab === "write" && (
          <>
            <div className="email-meta">
              <div className="email-meta-field">
                <span>Da</span>
                <div className="email-meta-from">
                  <strong>{setup.sender?.name ?? "Mittente da scegliere"}</strong>
                  <span className="text-faint">{setup.sender?.email ?? ""}</span>
                </div>
              </div>
              <label className="email-meta-field">
                <span>Oggetto</span>
                <input
                  className="email-meta-input"
                  aria-label="Oggetto"
                  value={content.subject}
                  maxLength={200}
                  onChange={(event) => editByHand({ subject: event.target.value })}
                />
              </label>
              <label className="email-meta-field">
                <span>Anteprima</span>
                <input
                  className="email-meta-input"
                  aria-label="Frase di anteprima"
                  value={content.previewText}
                  maxLength={150}
                  onChange={(event) => editByHand({ previewText: event.target.value })}
                />
              </label>
              <label className="email-meta-field">
                <span>Indirizzo postale (facoltativo)</span>
                <input
                  className="email-meta-input"
                  aria-label="Indirizzo postale"
                  placeholder="Via, numero civico, CAP, città"
                  value={postalAddress}
                  disabled={savingProfile}
                  onChange={(event) => setPostalAddress(event.target.value)}
                  onBlur={() => void saveProfile()}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") {
                      event.preventDefault();
                      void saveProfile();
                    }
                  }}
                />
              </label>
            </div>

            {completing && (
              <p className="email-completing" role="status">
                <span className="email-spinner" aria-hidden />
                L'IA sta scrivendo l'oggetto…
              </p>
            )}

            <div className="email-studio-stage">
              <nav className="email-toolrail" aria-label="Strumenti di modifica">
                <RailButton
                  icon={view === "text" ? "view" : "edit"}
                  label={view === "text" ? "Anteprima" : "Editor"}
                  disabled={aiBusy !== null}
                  onClick={() => setView(view === "text" ? "preview" : "text")}
                />
                <RailButton
                  icon="file"
                  label={view === "html" ? "Anteprima" : "HTML"}
                  onClick={() => setView(view === "html" ? "preview" : "html")}
                />
                <RailButton icon="play" label="Invia" onClick={() => setStudioTab("send")} />
                {ai && (
                  <RailButton
                    icon="stop"
                    label="Annulla IA"
                    disabled={working}
                    onClick={() => {
                      setContent(ai.before);
                      setAi(null);
                    }}
                  />
                )}
              </nav>
              <div className="email-stage-canvas">
                {view === "html" ? (
                  <EmailHtmlEditor html={content.html} onChange={(html) => editByHand({ html })} />
                ) : view === "text" ? (
                  <EmailVisualEditor
                    html={content.html}
                    attachments={saved?.attachments ?? []}
                    onChange={(html) => editByHand({ html })}
                    onAddImage={pickImage}
                  />
                ) : (
                  <EmailPreview
                    draftId={nightmail.draftId}
                    review={review}
                    busy={working}
                    error={problem}
                    overlay={aiBusy}
                    onImprove={(problems) => void revise("", "Ritocco l'email…", problems)}
                  />
                )}
              </div>
            </div>

            {problem && <p className="email-inline-error">{problem}</p>}

            <form
              className="email-ai-bar"
              onSubmit={(event) => {
                event.preventDefault();
                void askAi(ask);
              }}
            >
              <div className="email-ai-bar-title">
                <Icon name="sparkle" size={16} className="size-4" />
                <strong>Modifica con l'IA</strong>
              </div>
              <textarea
                aria-label="Modifica da chiedere all'IA"
                className="native-textarea"
                rows={2}
                value={ask}
                onChange={(event) => setAsk(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.shiftKey) {
                    event.preventDefault();
                    void askAi(ask);
                  }
                }}
                placeholder="Cosa vuoi cambiare? Es. metti la foto del duomo dalla cartella Gita"
              />
              <div className="email-ask-row">
                <div className="email-suggestions">
                  {SUGGESTIONS.map((suggestion) => (
                    <button
                      key={suggestion}
                      type="button"
                      disabled={working}
                      onClick={() => void askAi(suggestion)}
                    >
                      {suggestion}
                    </button>
                  ))}
                </div>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={working}
                  onClick={() => void addImage()}
                >
                  <Icon name="plus" size={14} className="size-3.5" />
                  Allega
                </Button>
                <Button type="submit" size="sm" variant="outline" disabled={!ask.trim() || working}>
                  <Icon name="sparkle" size={14} className="size-3.5" />
                  Applica
                </Button>
              </div>
            </form>

            {aiChanges}
          </>
        )}

        {studioTab === "send" && (
          <div className="email-studio-panel">
            <section className="email-block" aria-label="Destinatari">
              <div className="email-source-head">
                <h3 className="email-block-title">Destinatari</h3>
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={busy !== null}
                  onClick={() => void addRecipients()}
                >
                  <Icon name="upload" size={14} className="size-3.5" />
                  {filtered ? "Aggiungi elenco" : "Carica elenco"}
                </Button>
              </div>
              {filtered ? (
                <>
                  <p className="email-count">
                    <strong>{preview ? number(preview.total) : "…"}</strong>
                    <span>contatti</span>
                    {preview && preview.byArea.length > 0 && (
                      <span className="email-areas">
                        {preview.byArea.map((area) => (
                          <span key={area.name}>
                            {area.name} <strong>{number(area.count)}</strong>
                          </span>
                        ))}
                      </span>
                    )}
                  </p>
                  {recipientList && (
                    <>
                      <div className="email-chips">
                        <RecipientChip
                          list={recipientList}
                          disabled={busy !== null}
                          onRemove={() => setRecipients(null)}
                        />
                      </div>
                      {preview?.list && (
                        <p className="settings-note">
                          {[
                            `${number(preview.list.uploaded)} indirizzi nell'elenco`,
                            `${number(preview.list.inDatabase)} già nel database`,
                            preview.list.blacklisted
                              ? `${number(preview.list.blacklisted)} esclusi perché in blacklist`
                              : "",
                          ]
                            .filter(Boolean)
                            .join(" · ")}
                        </p>
                      )}
                      {preview?.list && preview.list.recent > 0 && (
                        <label className="email-list-recent">
                          <input
                            type="checkbox"
                            checked={recipientList.skipRecent}
                            disabled={busy !== null}
                            onChange={(event) =>
                              setRecipients({ ...recipientList, skipRecent: event.target.checked })
                            }
                          />
                          Salta {number(preview.list.recent)} già contattati negli ultimi 30 giorni
                        </label>
                      )}
                    </>
                  )}
                  {Boolean(preview?.pec) && (
                    <label className="email-list-recent">
                      <input
                        type="checkbox"
                        checked={plan.audience.includePec ?? false}
                        disabled={busy !== null || locked}
                        onChange={(event) => {
                          setReady(null);
                          setPreview(null);
                          setPlan((current) =>
                            current
                              ? {
                                  ...current,
                                  audience: {
                                    ...current.audience,
                                    includePec: event.target.checked,
                                  },
                                }
                              : current,
                          );
                        }}
                      />
                      {`Includi ${number(preview?.pec ?? 0)} PEC (molte caselle PEC rifiutano le email normali)`}
                    </label>
                  )}
                  {(recipientList || Boolean(preview?.personal)) && (
                    <p className="settings-note">{RECIPIENT_NOTE}</p>
                  )}
                  <AudienceGroups
                    audience={plan.audience}
                    disabled={locked}
                    hidden={!databaseFiltered}
                    onChange={(next) => {
                      setReady(null);
                      setPlan((current) => (current ? { ...current, audience: next } : current));
                    }}
                  />
                </>
              ) : (
                <p className="settings-note">
                  {completing ? "L'IA sta preparando l'email." : "Nessun destinatario scelto."}
                </p>
              )}
              <form
                className="email-inline-ask"
                onSubmit={(event) => {
                  event.preventDefault();
                  void changeAudience(audienceAsk);
                }}
              >
                <Input
                  aria-label="Cambia destinatari"
                  value={audienceAsk}
                  disabled={busy !== null || completing}
                  onChange={(event) => setAudienceAsk(event.target.value)}
                  placeholder={
                    databaseFiltered
                      ? "Es. solo Lombardia"
                      : recipientList
                        ? "Es. contatti personali"
                        : "Es. parrocchie del Nord"
                  }
                />
                <Button
                  type="submit"
                  variant="outline"
                  size="sm"
                  disabled={!audienceAsk.trim() || busy !== null}
                >
                  {busy === "audience"
                    ? "Aggiorno…"
                    : databaseFiltered
                      ? "Cambia"
                      : recipientList
                        ? "Aggiungi"
                        : "Scegli"}
                </Button>
              </form>
            </section>

            <section className="email-block email-pacing" aria-label="Ritmo di invio">
              <h3 className="email-block-title">Ritmo</h3>
              <div className="email-pacing-options" role="radiogroup" aria-label="Ritmo di invio">
                <button
                  type="button"
                  role="radio"
                  aria-checked={pacingMode === "recommended"}
                  className="email-pacing-option"
                  data-tone="recommended"
                  disabled={working || locked}
                  onClick={() => setPacingMode("recommended")}
                >
                  <span className="email-pacing-option-head">
                    <strong>Graduale</strong>
                    <span className="email-pacing-tag" data-tone="recommended">
                      Consigliato
                    </span>
                  </span>
                  <span className="email-pacing-option-detail">
                    {gradualLimit ? `${number(gradualLimit)} email al giorno` : "Lotti giornalieri"}
                  </span>
                  {gradualEstimate && (
                    <span className="email-pacing-option-detail text-faint">{gradualEstimate}</span>
                  )}
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={pacingMode === "perDay"}
                  className="email-pacing-option"
                  disabled={rampRequired || working || locked}
                  onClick={() => setPacingMode("perDay")}
                >
                  <span className="email-pacing-option-head">
                    <strong>Personalizzato</strong>
                  </span>
                  <span className="email-pacing-option-detail">Scegli tu quanti al giorno</span>
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={pacingMode === "full"}
                  className="email-pacing-option"
                  data-tone="danger"
                  disabled={rampRequired || working || locked}
                  onClick={() => setPacingMode("full")}
                >
                  <span className="email-pacing-option-head">
                    <strong>Senza limiti</strong>
                    <span className="email-pacing-tag" data-tone="danger">
                      Sconsigliato
                    </span>
                  </span>
                  <span className="email-pacing-option-detail">Nessun tetto giornaliero</span>
                  {fullEstimate && (
                    <span className="email-pacing-option-detail text-faint">{fullEstimate}</span>
                  )}
                </button>
              </div>
              {pacingMode === "perDay" && (
                <div className="email-pacing-row">
                  <label htmlFor="email-per-day">Al giorno</label>
                  <input
                    id="email-per-day"
                    className="native-number"
                    type="number"
                    min={100}
                    step={100}
                    value={perDay}
                    disabled={working || locked}
                    onChange={(event) => setPerDay(event.target.value)}
                  />
                  <span className="settings-note">{daysLabel(pacingDays) ?? "min 100"}</span>
                </div>
              )}
              <div className="email-pacing-speed">
                <span className="email-pacing-speed-label">Velocità</span>
                <div className="email-segment" role="radiogroup" aria-label="Velocità di invio">
                  {[
                    ["0.5", "Normale"],
                    ["0.25", "Lenta"],
                    ["0.1", "Molto lenta"],
                  ].map(([value, label]) => (
                    <button
                      key={value}
                      type="button"
                      role="radio"
                      aria-checked={speedShare === value}
                      disabled={working || locked}
                      onClick={() => setSpeedShare(value)}
                    >
                      {label}
                    </button>
                  ))}
                </div>
                {hourlyThroughput && (
                  <span className="settings-note">
                    {`≈ ${number(Math.max(1, Math.round(hourlyThroughput)))} email all'ora`}
                  </span>
                )}
              </div>
              {rampRequired && <p className="settings-note">Richiesto da Nightmail.</p>}
            </section>
          </div>
        )}

        <div className="email-studio-nav">
          <div className="email-studio-nav-left">
            {studioTab === "send" && (
              <Button variant="outline" size="sm" onClick={() => setStudioTab("write")}>
                <Icon name="back" size={16} className="size-4" />
                Indietro
              </Button>
            )}
          </div>
          <div className="email-studio-nav-right">
            {sendBlock && <span className="settings-note">{sendBlock}</span>}
            {studioTab === "write" ? (
              <Button size="sm" onClick={() => setStudioTab("send")}>
                Continua
                <Icon name="expand" size={16} className="size-4" />
              </Button>
            ) : (
              <>
                <Tooltip>
                  <TooltipTrigger
                    render={
                      <Button
                        variant="outline"
                        size="sm"
                        onClick={() => void sendTest()}
                        disabled={busy !== null || working || !nightmail.draftId || !setup.sender}
                      >
                        {busy === "test" ? "Invio…" : "Prova"}
                      </Button>
                    }
                  />
                  <TooltipContent>
                    {setup.sender ? `Prova a ${setup.sender.email}` : "Scegli prima il mittente"}
                  </TooltipContent>
                </Tooltip>
                <Button
                  size="sm"
                  onClick={() => void send()}
                  disabled={
                    busy !== null ||
                    working ||
                    !nightmail.draftId ||
                    !preview?.total ||
                    sendBlock !== null
                  }
                >
                  <Icon name="play" size={16} className="size-4" />
                  {busy === "attach"
                    ? "Preparo…"
                    : busy === "launch"
                      ? "Avvio…"
                      : `Invia a ${number(total)}`}
                </Button>
              </>
            )}
          </div>
        </div>
      </CardContent>
    </Card>
  );
}

const percent = (value: number | null) =>
  value === null ? "—" : `${(value * 100).toLocaleString("it-IT", { maximumFractionDigits: 1 })}%`;

const ISSUE_LABELS: [string, string][] = [
  ["bounced", "Rimbalzate"],
  ["complained", "Segnalate come spam"],
  ["delayed", "Rimandate"],
  ["rejected", "Rifiutate"],
  ["suppressed", "Bloccate"],
  ["rendering_failed", "Errore impaginazione"],
  ["acceptance_unknown", "Esito incerto"],
];

function CampaignMetrics({ campaign }: { campaign: CampaignSummary }) {
  const stats = campaign.stats;
  if (!stats) return null;
  const metrics = [
    { label: "Consegnate", value: percent(stats.deliveryRate) },
    { label: "Aperte", value: stats.tracking ? percent(stats.openRate) : "—" },
    { label: "Clic", value: stats.tracking ? percent(stats.clickRate) : "—" },
  ];
  const warning =
    (stats.complaintRate ?? 0) > 0.0008
      ? `Troppe segnalazioni di spam (${percent(stats.complaintRate)}).`
      : (stats.bounceRate ?? 0) > 0.02
        ? `Molti indirizzi inesistenti (${percent(stats.bounceRate)}).`
        : null;
  const issues = ISSUE_LABELS.map(([key, label]) => ({
    label,
    count: campaign.counts[key] ?? 0,
  })).filter((issue) => issue.count > 0);
  const total = campaign.recipients ?? 0;
  const done = stats.delivered + stats.bounced;
  return (
    <div className="email-metrics-wrap">
      {total > 0 && campaign.state !== "done" && (
        <div className="email-progress" aria-label={`${number(done)} di ${number(total)} arrivate`}>
          <span style={{ width: `${Math.min(100, (done / total) * 100)}%` }} />
        </div>
      )}
      <dl className="email-metrics">
        {metrics.map((metric) => (
          <div key={metric.label}>
            <dt>{metric.label}</dt>
            <dd>{metric.value}</dd>
          </div>
        ))}
      </dl>
      {warning && <p className="email-metrics-warning">{warning}</p>}
      {issues.length > 0 && (
        <p className="settings-note">
          {issues.map((issue) => `${issue.label} ${number(issue.count)}`).join(" · ")}
        </p>
      )}
    </div>
  );
}

function CampaignList({
  campaigns,
  loading,
  openDraft,
  onChanged,
  onResume,
  onDuplicate,
}: {
  campaigns: CampaignSummary[];
  loading: boolean;
  openDraft: string | null;
  onChanged: () => void;
  onResume: (id: string) => void;
  onDuplicate: (id: string) => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const [pacingFor, setPacingFor] = useState<string | null>(null);
  const [pacingCap, setPacingCap] = useState("250");
  const [pacingSaving, setPacingSaving] = useState(false);
  const [detailsId, setDetailsId] = useState<string | null>(null);
  const shown = campaigns.filter((campaign) => campaign.id !== openDraft);
  const detailed = campaigns.find((campaign) => campaign.id === detailsId) ?? null;

  async function slow(campaign: CampaignSummary) {
    const perDay = Number(pacingCap);
    if (!Number.isFinite(perDay) || perDay < 100) {
      toast.error("Il limite giornaliero deve essere almeno 100.");
      return;
    }
    setPacingSaving(true);
    try {
      await setEmailCampaignPacing(campaign.id, { perDay });
      toast.success(`Rallentata: massimo ${number(perDay)} al giorno`);
      setPacingFor(null);
      onChanged();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setPacingSaving(false);
    }
  }

  async function control(campaign: CampaignSummary, action: "pause" | "resume" | "cancel") {
    if (
      action === "cancel" &&
      !(await confirmDialog({
        title: "Annullare la campagna?",
        description: "Chi non l'ha ancora ricevuta non la riceverà.",
        actionLabel: "Annulla campagna",
        variant: "destructive",
      }))
    ) {
      return;
    }
    setBusy(campaign.id);
    try {
      await controlEmailCampaign(campaign.id, action);
      onChanged();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  async function discard(campaign: CampaignSummary) {
    if (
      !(await confirmDialog({
        title: "Eliminare la bozza?",
        description: campaign.name,
        actionLabel: "Elimina",
        variant: "destructive",
      }))
    ) {
      return;
    }
    setBusy(campaign.id);
    try {
      await discardEmailDraft(campaign.id);
      forgetAudience(campaign.id);
      onChanged();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  if (shown.length === 0 && !loading) return null;

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2>Campagne</h2>
        <Button variant="ghost" size="sm" onClick={onChanged} disabled={loading}>
          {loading ? "Aggiorno…" : "Aggiorna"}
        </Button>
      </CardHeader>
      <CardContent className="email-campaigns">
        {shown.map((campaign) => {
          const note = campaign.pauseReason ?? campaign.guard ?? campaign.error ?? campaign.waiting;
          const draft = campaign.state === "draft";
          return (
            <article key={campaign.id} className="email-campaign" aria-label={campaign.name}>
              <div className="email-campaign-main">
                <div className="email-campaign-head">
                  <strong>{campaign.name || campaign.subject || "Senza nome"}</strong>
                  <Badge
                    variant={
                      campaign.state === "failed"
                        ? "destructive"
                        : campaign.state === "paused"
                          ? "warning"
                          : campaign.state === "done"
                            ? "default"
                            : "secondary"
                    }
                  >
                    {STATE_LABELS[campaign.state] ?? campaign.state}
                  </Badge>
                </div>
                {campaign.recipients !== null && (
                  <span className="settings-note">
                    {number(campaign.recipients)} destinatari
                    {campaign.finishAt && campaign.state === "sending"
                      ? `, fine prevista ${new Date(campaign.finishAt).toLocaleString("it-IT", { dateStyle: "short", timeStyle: "short" })}`
                      : ""}
                  </span>
                )}
                {note && <span className="settings-note email-campaign-note">{note}</span>}
                {campaign.pacing?.perDay !== null && campaign.pacing?.perDay !== undefined && (
                  <span className="settings-note">
                    Rallentata: massimo {number(campaign.pacing.perDay)} al giorno
                    {campaign.pacing.windowExpanded > 0
                      ? `, ${number(campaign.pacing.windowExpanded)} già partite`
                      : ""}
                    .
                  </span>
                )}
                {campaign.pacing?.planDays ? (
                  <span className="settings-note">
                    Piano graduale in {campaign.pacing.planDays} giorni.
                  </span>
                ) : null}
                <CampaignMetrics campaign={campaign} />
              </div>
              <div className="actions-row">
                {draft && (
                  <>
                    <Button
                      size="sm"
                      disabled={busy !== null}
                      onClick={() => onResume(campaign.id)}
                    >
                      Continua
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busy !== null}
                      onClick={() => void discard(campaign)}
                    >
                      Elimina
                    </Button>
                  </>
                )}
                {!draft && (
                  <Button variant="outline" size="sm" onClick={() => setDetailsId(campaign.id)}>
                    Dettagli
                  </Button>
                )}
                {["sending", "preparing", "scheduled"].includes(campaign.state) && (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy !== null}
                    onClick={() => void control(campaign, "pause")}
                  >
                    <Icon name="pause" size={14} className="size-3.5" />
                    Pausa
                  </Button>
                )}
                {["sending", "scheduled"].includes(campaign.state) && (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={busy !== null || pacingSaving}
                    onClick={() => {
                      setPacingFor(campaign.id);
                      setPacingCap(String(campaign.pacing?.perDay ?? 250));
                    }}
                  >
                    Rallenta
                  </Button>
                )}
                {campaign.state === "paused" && (
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy !== null}
                    onClick={() => void control(campaign, "resume")}
                  >
                    <Icon name="play" size={14} className="size-3.5" />
                    Riprendi
                  </Button>
                )}
                {["sending", "paused", "scheduled", "preparing", "failed"].includes(
                  campaign.state,
                ) && (
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={busy !== null}
                    onClick={() => void control(campaign, "cancel")}
                  >
                    Annulla
                  </Button>
                )}
              </div>
              {pacingFor === campaign.id && (
                <form
                  className="email-campaign-pacing"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void slow(campaign);
                  }}
                >
                  <label htmlFor={`pacing-${campaign.id}`}>Massimo al giorno</label>
                  <input
                    id={`pacing-${campaign.id}`}
                    className="native-number"
                    type="number"
                    min={100}
                    step={100}
                    value={pacingCap}
                    onChange={(event) => setPacingCap(event.target.value)}
                  />
                  <Button type="submit" size="sm" disabled={pacingSaving}>
                    {pacingSaving ? "Salvo…" : "Applica"}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    disabled={pacingSaving}
                    onClick={() => setPacingFor(null)}
                  >
                    Annulla
                  </Button>
                </form>
              )}
            </article>
          );
        })}
      </CardContent>
      <CampaignSheet
        campaign={detailed}
        stateLabel={detailed ? (STATE_LABELS[detailed.state] ?? detailed.state) : ""}
        onClose={() => setDetailsId(null)}
        onDuplicate={(id) => {
          setDetailsId(null);
          onDuplicate(id);
        }}
      >
        {detailed && <CampaignMetrics campaign={detailed} />}
      </CampaignSheet>
    </Card>
  );
}

export function EmailPage({
  active,
  onContactsChanged,
  onOpenSettings,
}: {
  active: boolean;
  onContactsChanged: () => void;
  onOpenSettings?: () => void;
}) {
  const [setup, setSetup] = useState<EmailSetup | null>(null);
  const [campaigns, setCampaigns] = useState<CampaignSummary[]>([]);
  const [loadingCampaigns, setLoadingCampaigns] = useState(false);
  const [senderStatus, setSenderStatus] = useState<SenderStatus | null>(null);
  const [openDraft, setOpenDraft] = useState<string | null>(null);
  const [resume, setResume] = useState<ResumeRequest | null>(null);

  useEffect(() => {
    if (!active) return;
    getEmailSetup().then(setSetup, (error) => toast.error(errorText(error)));
  }, [active]);

  const refreshCampaigns = useCallback(() => {
    setLoadingCampaigns(true);
    getSenderStatus().then(setSenderStatus, () => setSenderStatus(null));
    listEmailCampaigns()
      .then(setCampaigns, (error) => toast.error(errorText(error)))
      .finally(() => setLoadingCampaigns(false));
  }, []);

  const connected = Boolean(setup?.keyConfigured && !setup.problem?.startsWith("La chiave"));
  const hasSender = Boolean(connected && setup?.sender);
  useEffect(() => {
    if (!active || !connected) return;
    refreshCampaigns();
    const timer = window.setInterval(refreshCampaigns, REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [active, connected, refreshCampaigns]);

  useEffect(() => {
    if (!active || !connected) return;
    syncEmailSuppressions().then(
      (result) => {
        if (result.added > 0) {
          onContactsChanged();
          toast.info(`${number(result.added)} contatti aggiunti alla blacklist`, {
            description: "Disiscritti, segnalazioni spam o bounce permanenti da Nightmail.",
          });
        }
      },
      () => undefined,
    );
  }, [active, connected, onContactsChanged]);

  const resumeHandled = useCallback(() => setResume(null), []);
  const resumeDraft = useCallback((id: string) => {
    setResume({ id, nonce: Date.now(), copy: false });
    window.scrollTo({ top: 0, behavior: "smooth" });
  }, []);
  const duplicate = useCallback((id: string) => {
    setResume({ id, nonce: Date.now(), copy: true });
    window.scrollTo({ top: 0, behavior: "smooth" });
  }, []);

  return (
    <section className="content-island" aria-label="Email" hidden={!active}>
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Email</h1>
            <p className="topbar-description">Prepara e invia le tue email.</p>
          </div>
          {setup && (
            <div className="header-metrics">
              <Button variant="ghost" onClick={() => onOpenSettings?.()}>
                <Icon name="settings" size={16} className="size-4 text-faint" />
                Impostazioni
              </Button>
            </div>
          )}
        </header>
      </div>
      {!setup && <p className="table-status">Controllo il collegamento…</p>}
      {hasSender && senderStatus && (
        <div className="island-section email-strip-row">
          <SenderStrip status={senderStatus} />
        </div>
      )}
      {setup && !hasSender && (
        <Card className="island-section">
          <CardContent className="email-setup">
            <p className="settings-note">
              {setup.problem ?? "Collega Nightmail e scegli il mittente nelle Impostazioni."}
            </p>
            <Button onClick={() => onOpenSettings?.()}>Apri Impostazioni</Button>
          </CardContent>
        </Card>
      )}
      {setup && hasSender && (
        <Composer
          setup={setup}
          senderStatus={senderStatus}
          active={active}
          resume={resume}
          onCampaignsChanged={refreshCampaigns}
          onSetupChange={setSetup}
          onDraftChange={setOpenDraft}
          onResumed={resumeHandled}
        />
      )}
      {hasSender && (
        <CampaignList
          campaigns={campaigns}
          loading={loadingCampaigns}
          openDraft={openDraft}
          onChanged={refreshCampaigns}
          onResume={resumeDraft}
          onDuplicate={duplicate}
        />
      )}
    </section>
  );
}
