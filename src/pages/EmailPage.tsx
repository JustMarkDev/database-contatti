import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent as ReactClipboardEvent,
  type ReactNode,
} from "react";
import {
  attachEmailAudience,
  controlEmailCampaign,
  discardEmailDraft,
  extractEmailDocument,
  fetchEmailImage,
  getEmailSetup,
  importEmailImages,
  getSenderStatus,
  launchEmailCampaign,
  listEmailCampaigns,
  loadEmailDraft,
  planEmailCampaign,
  previewCampaignAudience,
  reviewEmailDraft,
  reviseEmailCampaign,
  saveEmailDraft,
  saveEmailProfile,
  sendEmailCampaignTest,
  setNightmailApiKey,
  syncEmailSuppressions,
  uploadEmailImage,
} from "../api/email";
import {
  emptyAudience,
  forgetAudience,
  hasAnyFilter,
  loadSession,
  planRequest,
  recallAudience,
  rememberAudience,
  saveSession,
} from "../features/emailSession";
import { cleanPastedHtml, needsRichMessage, plainTextToHtml } from "../features/pasteHtml";
import { CheckDetails, EmailPreview, gradeTone } from "../components/EmailPreview";
import { Icon } from "../components/Icon";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card, CardContent, CardHeader } from "../components/ui/card";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import { toast } from "../components/ui/toast";
import { platform } from "../platform";
import type {
  AudiencePreview,
  CampaignAudience,
  CampaignPlan,
  CampaignSummary,
  DraftReview,
  EmailContent,
  EmailImage,
  EmailSelection,
  EmailSetup,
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

const AUDIENCE_GROUPS: {
  key: keyof Omit<CampaignAudience, "includeUnknownArea">;
  label: string;
}[] = [
  { key: "category", label: "Categoria" },
  { key: "subcategory", label: "Tipo" },
  { key: "macroarea", label: "Zona" },
  { key: "regione", label: "Regione" },
];

const number = (value: number) => value.toLocaleString("it-IT");

function errorText(error: unknown) {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

function hasArea(audience: CampaignAudience) {
  return [audience.macroarea, audience.regione].some(
    (selection) => selection.include.length > 0 || selection.exclude.length > 0,
  );
}

function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="email-field">
      <span className="email-field-label">{label}</span>
      {children}
      {hint && <span className="settings-note">{hint}</span>}
    </label>
  );
}

function SetupCard({
  setup,
  onChange,
  onClose,
}: {
  setup: EmailSetup;
  onChange: (setup: EmailSetup) => void;
  onClose?: () => void;
}) {
  const readyDomains = setup.domains.filter((domain) => domain.ready);
  const [key, setKey] = useState("");
  const [senderName, setSenderName] = useState(setup.sender?.name ?? "");
  const [senderEmail, setSenderEmail] = useState(
    setup.sender?.email ?? (readyDomains[0] ? `info@${readyDomains[0].name}` : ""),
  );
  const [saving, setSaving] = useState(false);

  async function saveKey(value: string) {
    setSaving(true);
    try {
      onChange(await setNightmailApiKey(value));
      setKey("");
      toast.success(value ? "Nightmail collegato" : "Nightmail scollegato");
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  }

  async function saveProfile() {
    setSaving(true);
    try {
      onChange(await saveEmailProfile({ senderEmail, senderName }));
      toast.success("Mittente salvato");
      onClose?.();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  }

  const keyBroken = Boolean(setup.problem?.startsWith("La chiave"));
  const needsKey = !setup.keyConfigured || keyBroken;

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2>{needsKey ? "Collega Nightmail" : "Chi firma le email"}</h2>
        {onClose && (
          <Button variant="ghost" size="sm" onClick={onClose}>
            Chiudi
          </Button>
        )}
      </CardHeader>
      <CardContent className="email-setup">
        {needsKey ? (
          <form
            className="email-setup-form"
            onSubmit={(event) => {
              event.preventDefault();
              void saveKey(key.trim());
            }}
          >
            <Field
              label="Chiave Nightmail"
              hint={
                keyBroken ? (setup.problem ?? undefined) : "La trovi su nightmail.dev in API keys."
              }
            >
              <Input
                aria-label="Chiave Nightmail"
                type="password"
                autoComplete="off"
                value={key}
                onChange={(event) => setKey(event.target.value)}
                placeholder="nm_…"
              />
            </Field>
            <div>
              <Button type="submit" disabled={!key.trim() || saving}>
                Collega
              </Button>
            </div>
          </form>
        ) : (
          <form
            className="email-setup-form"
            onSubmit={(event) => {
              event.preventDefault();
              void saveProfile();
            }}
          >
            <div className="email-setup-grid">
              <Field label="Nome">
                <Input
                  aria-label="Nome mittente"
                  value={senderName}
                  placeholder="Es. Sergio Procopio"
                  onChange={(event) => setSenderName(event.target.value)}
                />
              </Field>
              <Field
                label="Indirizzo email"
                hint={
                  readyDomains.length === 0
                    ? "Nessun dominio verificato su Nightmail."
                    : `Deve finire con @${readyDomains.map((domain) => domain.name).join(" o @")}`
                }
              >
                <Input
                  aria-label="Indirizzo mittente"
                  type="email"
                  value={senderEmail}
                  onChange={(event) => setSenderEmail(event.target.value)}
                />
              </Field>
            </div>
            <div className="email-setup-actions">
              <Button type="submit" disabled={saving || !senderName.trim() || !senderEmail.trim()}>
                Salva
              </Button>
              {setup.keyConfigured && !setup.keyFromEnv && (
                <Button
                  type="button"
                  variant="ghost"
                  disabled={saving}
                  onClick={() => void saveKey("")}
                >
                  Scollega Nightmail
                </Button>
              )}
            </div>
          </form>
        )}
      </CardContent>
    </Card>
  );
}

function SelectionChips({
  label,
  selection,
  disabled,
  onChange,
}: {
  label: string;
  selection: EmailSelection;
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
        <span
          key={`${excluded}-${value}`}
          className="email-chip"
          data-excluded={excluded}
          title={excluded ? `${label} esclusa` : label}
        >
          {excluded && <span className="text-faint">tranne</span>}
          <strong>{value}</strong>
          <button
            type="button"
            disabled={disabled}
            aria-label={`Togli ${value}`}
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
            ? `${number(status.sent)} di ${number(status.needed)} invii`
            : (limit ?? "nessun limite giornaliero")}
          {status.warmingUp && limit ? `, ${limit}` : ""}
        </span>
      </span>
      {status.warmingUp && (
        <span className="email-sender-progress" aria-hidden>
          <span style={{ width: `${progress}%` }} />
        </span>
      )}
    </div>
  );
}

const SUGGESTIONS = ["Più breve", "Più formale", "Più elegante"];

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

function PostalAddressFix({
  setup,
  onSetupChange,
  onSaved,
}: {
  setup: EmailSetup;
  onSetupChange: (setup: EmailSetup) => void;
  onSaved: () => void;
}) {
  const [address, setAddress] = useState("");
  const [saving, setSaving] = useState(false);
  const sender = setup.sender;
  if (!sender) return null;
  async function save() {
    if (!sender) return;
    setSaving(true);
    try {
      onSetupChange(
        await saveEmailProfile({
          senderEmail: sender.email,
          senderName: sender.name,
          postalAddress: address,
        }),
      );
      toast.success("Indirizzo salvato");
      onSaved();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  }
  return (
    <form
      className="email-postal-fix"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <textarea
        aria-label="Indirizzo postale"
        className="native-textarea"
        rows={2}
        value={address}
        onChange={(event) => setAddress(event.target.value)}
        placeholder="Via, numero civico, CAP, città"
      />
      <Button type="submit" size="sm" disabled={saving || !address.trim()}>
        {saving ? "Salvo…" : "Salva l'indirizzo"}
      </Button>
    </form>
  );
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
}: {
  onChange: (message: { text: string; html: string }) => void;
  onLoading: (count: number) => void;
  loaded?: { html: string; nonce: number } | null;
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
      data-placeholder="Due righe sull'idea, oppure incolla l'email già pronta, anche da Google Docs con le immagini."
      onInput={sync}
      onPaste={paste}
    />
  );
}

function StartForm({
  busy,
  onPrepare,
}: {
  busy: boolean;
  onPrepare: (who: string, message: string) => void;
}) {
  const [who, setWho] = useState("");
  const [message, setMessage] = useState({ text: "", html: "" });
  const [loading, setLoading] = useState(0);
  const [documentName, setDocumentName] = useState<string | null>(null);
  const [documentLoading, setDocumentLoading] = useState(false);
  const [loadedDocument, setLoadedDocument] = useState<{ html: string; nonce: number } | null>(
    null,
  );
  const rich = needsRichMessage(message.text, message.html);
  const images = (message.html.match(/<img\b/gi) ?? []).length;
  const ready = Boolean(message.text.trim()) || images > 0;
  const note = documentLoading
    ? "Leggo la proposta…"
    : loading
      ? "Copio le immagini…"
      : documentName
        ? `Proposta caricata da ${documentName}: l'IA la impagina senza cambiare le parole.`
        : images
          ? `${images === 1 ? "1 immagine" : `${images} immagini`} incluse. L'IA impagina senza cambiare le parole.`
          : rich
            ? "Testo incollato: l'IA lo impagina senza cambiare le parole."
            : "";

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
      const html =
        document.kind === "html"
          ? cleanPastedHtml(document.content)
          : plainTextToHtml(document.content);
      if (!html.trim()) throw new Error("La proposta non contiene testo leggibile.");
      setLoadedDocument({ html, nonce: Date.now() });
      setDocumentName(document.name);
      toast.success("Proposta caricata", { description: document.name });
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
          onSubmit={(event) => {
            event.preventDefault();
            const asHtml = rich || Boolean(documentName);
            onPrepare(who, asHtml ? cleanPastedHtml(message.html) : message.text.trim());
          }}
        >
          <Field label="A chi?">
            <Input
              aria-label="A chi la mandi"
              value={who}
              onChange={(event) => setWho(event.target.value)}
              placeholder="Es. parrocchie del Nord"
            />
          </Field>
          <div className="email-source">
            <div className="email-source-head">
              <span className="email-field-label">Cosa vuoi dire?</span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => void loadDocument()}
                disabled={documentLoading || busy || loading > 0}
              >
                <Icon name="upload" size={16} className="size-4 text-faint" />
                {documentLoading ? "Leggo…" : "Carica proposta"}
              </Button>
            </div>
            <MessageEditor onChange={setMessage} onLoading={setLoading} loaded={loadedDocument} />
            <span className="email-source-hint">
              PDF, DOCX, HTML o testo già pronti. Se hai già l'HTML definitivo, caricalo qui.
            </span>
          </div>
          <div className="email-start-foot">
            <span className="settings-note" aria-live="polite">
              {note}
            </span>
            <Button type="submit" disabled={!who.trim() || !ready || busy || loading > 0}>
              <Icon name="sparkle" size={16} className="size-4" />
              {busy ? "Preparo l'email…" : "Prepara l'email"}
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}

function Composer({
  setup,
  active,
  resume,
  onCampaignsChanged,
  onSetupChange,
  onDraftChange,
  onResumed,
}: {
  setup: EmailSetup;
  active: boolean;
  resume: { id: string; nonce: number } | null;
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
  const [clientHints, setClientHints] = useState<string[]>([]);
  const [aiBusy, setAiBusy] = useState<string | null>(null);
  const [ask, setAsk] = useState("");
  const [audienceAsk, setAudienceAsk] = useState("");
  const [ready, setReady] = useState<CampaignSummary | null>(null);
  const autoFix = useRef(initial ? 0 : 2);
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

  const currentScore = nightmail.review?.check?.score ?? null;
  const revise = useCallback(
    async (instruction: string, problems: string[], label: string, polish = false) => {
      if (!content) return false;
      setAiBusy(label);
      try {
        const revision = await reviseEmailCampaign({
          subject: content.subject,
          previewText: content.previewText,
          html: content.html,
          images: images.map(({ src, name }) => ({ src, name })),
          instruction,
          problems,
          polish,
        });
        const next = {
          ...content,
          subject: revision.subject,
          previewText: revision.previewText,
          html: revision.html,
        };
        if (!sameContent(next, content)) {
          setAi((current) => ({
            changes: revision.changes,
            before: content,
            scoreBefore: current?.scoreBefore ?? currentScore,
          }));
          setContent(next);
        }
        return true;
      } catch (error) {
        toast.error(errorText(error));
        return false;
      } finally {
        setAiBusy(null);
      }
    },
    [content, images, currentScore],
  );

  const fixable = useMemo(
    () =>
      nightmail.review?.check?.findings.filter(
        (finding) => finding.fixable && finding.severity !== "info",
      ) ?? [],
    [nightmail.review],
  );

  useEffect(() => {
    if (aiBusy || nightmail.saving || autoFix.current <= 0) return;
    if (nightmail.contentError) {
      autoFix.current -= 1;
      void revise("", [nightmail.contentError], "Sistemo l'impaginazione…");
    } else if (fixable.length > 0) {
      autoFix.current -= 1;
      void revise(
        "",
        fixable.map((finding) => finding.hint),
        "Sistemo il testo…",
      );
    }
  }, [fixable, nightmail.contentError, nightmail.saving, aiBusy, revise]);

  const clear = useCallback(() => {
    setPlan(null);
    setContent(null);
    setImages([]);
    setPreview(null);
    setReady(null);
    setAi(null);
    setAsk("");
    setAudienceAsk("");
  }, []);

  const resumeId = resume?.id;
  const resumeNonce = resume?.nonce;
  useEffect(() => {
    if (!resumeId || resumeNonce === undefined) return;
    let current = true;
    setBusy("resume");
    loadEmailDraft(resumeId)
      .then((loaded) => {
        if (!current) return;
        const remembered = recallAudience(resumeId);
        clear();
        autoFix.current = 0;
        nightmail.adopt(resumeId);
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
  }, [resumeId, resumeNonce, clear, nightmail.adopt, onResumed]);

  async function prepare(who: string, what: string) {
    setBusy("plan");
    try {
      let body = what;
      let pasted: EmailImage[] = [];
      if (/<img\b/i.test(what)) {
        const imported = await importEmailImages(what);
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
      const { request, message } = planRequest(who, body);
      const next = await planEmailCampaign(request, message);
      nightmail.adopt(null);
      setPreview(null);
      setReady(null);
      setAi(null);
      setImages(pasted);
      setPlan(next);
      autoFix.current = 2;
      setContent({
        name: next.name,
        subject: next.subject,
        previewText: next.previewText,
        html: next.html,
        attachments: [],
      });
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  async function changeAudience(request: string) {
    if (!content || !request.trim()) return;
    setBusy("audience");
    try {
      const next = await planEmailCampaign(request, content.html);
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
    autoFix.current = 0;
    setAi(null);
    setContent((current) => current && { ...current, ...patch });
  }

  async function improve() {
    const check = nightmail.review?.check;
    const notes = [
      ...(nightmail.contentError ? [nightmail.contentError] : []),
      ...(check?.findings
        .filter((finding) => finding.ruleId !== "postal-address")
        .map((finding) => `${finding.title}: ${finding.hint || finding.fix}`) ?? []),
      ...(check?.categories
        .filter((category) => category.score < 90)
        .map((category) => `Voce «${category.label}» del voto: ${category.score}/100, da alzare`) ??
        []),
      ...clientHints,
    ];
    autoFix.current = 1;
    setAi(null);
    await revise("", [...new Set(notes)], "Miglioro l'email…", true);
  }

  async function askAi(instruction: string) {
    if (!instruction.trim()) return;
    autoFix.current = 2;
    if (await revise(instruction, [], "Applico la modifica…")) setAsk("");
  }

  async function addImage() {
    const picked = await platform.openFiles({
      multiple: false,
      filters: [{ name: "Immagini", extensions: ["png", "jpg", "jpeg", "gif", "webp"] }],
    });
    const path = Array.isArray(picked) ? picked[0] : picked;
    if (!path) return;
    setAiBusy("Carico l'immagine…");
    try {
      const image = await uploadEmailImage(path);
      setImages((current) => [...current, image]);
      autoFix.current = 2;
      if (!content) return;
      const revision = await reviseEmailCampaign({
        subject: content.subject,
        previewText: content.previewText,
        html: content.html,
        images: [...images, image].map(({ src, name }) => ({ src, name })),
        instruction: `Inserisci l'immagine «${image.name}» (src="${image.src}") nel punto più adatto, a tutta larghezza, con un testo alternativo descrittivo.`,
        problems: [],
      });
      setAi({ changes: revision.changes, before: content, scoreBefore: currentScore });
      setContent({
        ...content,
        subject: revision.subject,
        previewText: revision.previewText,
        html: revision.html,
      });
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setAiBusy(null);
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
    let target = ready;
    if (!target) {
      setBusy("attach");
      try {
        target = await attachEmailAudience(nightmail.draftId, plan.audience);
        setReady(target);
        onCampaignsChanged();
      } catch (error) {
        toast.error(errorText(error));
        return;
      } finally {
        setBusy(null);
      }
    }
    const eligible = target.eligible ?? 0;
    const notes = [
      target.skipped
        ? `${number(target.skipped)} indirizzi saltati perché disiscritti o a rischio.`
        : "",
      target.heldBack
        ? `Mittente in rodaggio: ora partono i contatti più affidabili, gli altri ${number(target.heldBack)} dopo.`
        : "",
      target.planDays ? `Spedizione graduale in ${target.planDays} giorni.` : "",
    ].filter(Boolean);
    const ok = await confirmDialog({
      title: `Inviare a ${number(eligible)} contatti?`,
      description: notes.join(" ") || "Puoi mettere in pausa quando vuoi.",
      actionLabel: "Invia",
    });
    if (!ok) return;
    setBusy("launch");
    try {
      await launchEmailCampaign(target.id);
      toast.success("Invio avviato");
      forgetAudience(target.id);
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
    const id = nightmail.adopt(null);
    clear();
    if (id) {
      forgetAudience(id);
      await discardEmailDraft(id).catch(() => undefined);
      onCampaignsChanged();
    }
  }

  const updateAudience = (patch: Partial<CampaignAudience>) => {
    setReady(null);
    setPlan((current) => current && { ...current, audience: { ...current.audience, ...patch } });
  };

  if (!plan || !content) {
    return (
      <StartForm
        busy={busy === "plan" || busy === "resume"}
        onPrepare={(who, what) => void prepare(who, what)}
      />
    );
  }

  const review = nightmail.review;
  const check = review?.check ?? null;
  const blockers =
    check?.findings.filter((finding) => !finding.fixable && finding.severity === "error") ?? [];
  const working = aiBusy !== null || nightmail.saving;
  const problem =
    nightmail.error ?? nightmail.contentError ?? (review && !check ? review.checkError : null);
  const verdict = aiBusy
    ? { tone: "busy", text: aiBusy }
    : nightmail.saving
      ? { tone: "busy", text: "Nightmail controlla l'email…" }
      : problem
        ? { tone: "bad", text: problem }
        : !check
          ? { tone: "busy", text: "Nightmail controlla l'email…" }
          : blockers.length > 0
            ? { tone: "bad", text: blockers.map((finding) => finding.title).join(". ") }
            : fixable.length > 0
              ? { tone: "warn", text: "Si può migliorare." }
              : { tone: "good", text: "Pronta da inviare." };
  const scoreChange =
    ai && ai.scoreBefore !== null && check && !working && check.score !== ai.scoreBefore
      ? { from: ai.scoreBefore, to: check.score }
      : null;
  const locked = busy === "attach" || busy === "launch";
  const filtered = hasAnyFilter(plan.audience);
  const total = ready?.eligible ?? preview?.total ?? 0;
  const sendBlock = !setup.ready
    ? (setup.problem ?? "Completa il mittente.")
    : !filtered
      ? "Scrivi a chi mandarla."
      : null;

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2 className="email-title">{content.name || "Nuova email"}</h2>
        <Button variant="ghost" size="sm" onClick={() => void restart()} disabled={busy !== null}>
          <Icon name="delete" size={14} className="size-3.5" />
          Elimina bozza
        </Button>
      </CardHeader>
      <CardContent className="email-workbench">
        <EmailPreview
          draftId={nightmail.draftId}
          senderName={setup.sender?.name ?? ""}
          subject={content.subject}
          previewText={content.previewText}
          review={review}
          busy={working}
          error={problem}
          onClientHints={setClientHints}
        />
        <div className="email-assistant">
          <section className="email-block" aria-label="Destinatari">
            <h3 className="email-block-title">Destinatari</h3>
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
                <div className="email-chips">
                  {AUDIENCE_GROUPS.map(({ key, label }) => (
                    <SelectionChips
                      key={key}
                      label={label}
                      selection={plan.audience[key]}
                      disabled={locked}
                      onChange={(selection) => updateAudience({ [key]: selection })}
                    />
                  ))}
                </div>
                {preview &&
                  hasArea(plan.audience) &&
                  (preview.unknownArea > 0 || plan.audience.includeUnknownArea) && (
                    <label className="email-check">
                      <input
                        type="checkbox"
                        disabled={locked}
                        checked={plan.audience.includeUnknownArea}
                        onChange={(event) =>
                          updateAudience({ includeUnknownArea: event.currentTarget.checked })
                        }
                      />
                      Anche chi non ha una zona ({number(preview.unknownArea)})
                    </label>
                  )}
              </>
            ) : (
              <p className="settings-note">Nessun destinatario scelto.</p>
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
                disabled={busy !== null}
                onChange={(event) => setAudienceAsk(event.target.value)}
                placeholder={filtered ? "Cambia: es. solo Lombardia" : "Es. parrocchie del Nord"}
              />
              <Button
                type="submit"
                variant="outline"
                size="sm"
                disabled={!audienceAsk.trim() || busy !== null}
              >
                {busy === "audience" ? "Cerco…" : filtered ? "Cambia" : "Scegli"}
              </Button>
            </form>
          </section>

          <section
            className="email-block email-verdict"
            aria-label="Stato dell'email"
            data-tone={verdict.tone}
            aria-live="polite"
          >
            <p className="email-verdict-line">
              <span className="email-verdict-dot" aria-hidden />
              {verdict.text}
            </p>
            <Button
              className="email-improve"
              onClick={() => void improve()}
              disabled={working || !nightmail.draftId}
            >
              <Icon name="sparkle" size={16} className="size-4" />
              {aiBusy === "Miglioro l'email…" ? "Miglioro…" : "Migliora"}
            </Button>
            {check?.findings.some((finding) => finding.ruleId === "postal-address") && (
              <PostalAddressFix
                setup={setup}
                onSetupChange={onSetupChange}
                onSaved={nightmail.recheck}
              />
            )}
            {ai && (
              <div className="email-ai-changes">
                <span>
                  {scoreChange
                    ? `Voto da ${scoreChange.from} a ${scoreChange.to}.`
                    : "L'IA ha modificato l'email."}
                </span>
                <button
                  type="button"
                  className="email-link"
                  disabled={working}
                  onClick={() => {
                    autoFix.current = 0;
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
            )}
            {check && <CheckDetails check={check} />}
          </section>

          <form
            className="email-block email-ask-ai"
            onSubmit={(event) => {
              event.preventDefault();
              void askAi(ask);
            }}
          >
            <h3 className="email-block-title">Modifica</h3>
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
              placeholder="Es. aggiungi la data: 12 marzo"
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
                Immagine
              </Button>
              <Button type="submit" size="sm" variant="outline" disabled={!ask.trim() || working}>
                <Icon name="sparkle" size={14} className="size-3.5" />
                Modifica
              </Button>
            </div>
            <details className="email-manual">
              <summary>Modifica a mano</summary>
              <Field label="Oggetto">
                <Input
                  aria-label="Oggetto"
                  value={content.subject}
                  onChange={(event) => editByHand({ subject: event.target.value })}
                />
              </Field>
              <Field label="Anteprima nella casella">
                <Input
                  aria-label="Frase di anteprima"
                  value={content.previewText}
                  maxLength={150}
                  onChange={(event) => editByHand({ previewText: event.target.value })}
                />
              </Field>
              <Field label="Codice del messaggio">
                <textarea
                  aria-label="Codice del messaggio"
                  className="native-textarea email-html-input"
                  rows={10}
                  spellCheck={false}
                  value={content.html}
                  onChange={(event) => editByHand({ html: event.target.value })}
                />
              </Field>
            </details>
          </form>

          <div className="email-send">
            <Button
              variant="outline"
              onClick={() => void sendTest()}
              disabled={busy !== null || working || !nightmail.draftId || !setup.sender}
              title={setup.sender ? `Arriva a ${setup.sender.email}` : undefined}
            >
              {busy === "test" ? "Invio la prova…" : "Mandami una prova"}
            </Button>
            <Button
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
                ? "Preparo i destinatari…"
                : busy === "launch"
                  ? "Avvio…"
                  : `Invia a ${number(total)} contatti`}
            </Button>
            {sendBlock && <span className="settings-note">{sendBlock}</span>}
          </div>
        </div>
      </CardContent>
    </Card>
  );
}

const percent = (value: number | null) =>
  value === null ? "—" : `${(value * 100).toLocaleString("it-IT", { maximumFractionDigits: 1 })}%`;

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
    </div>
  );
}

function CampaignList({
  campaigns,
  loading,
  openDraft,
  onChanged,
  onResume,
}: {
  campaigns: CampaignSummary[];
  loading: boolean;
  openDraft: string | null;
  onChanged: () => void;
  onResume: (id: string) => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);
  const shown = campaigns.filter((campaign) => campaign.id !== openDraft);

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
                {["sending", "paused", "scheduled", "preparing"].includes(campaign.state) && (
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
            </article>
          );
        })}
      </CardContent>
    </Card>
  );
}

export function EmailPage({
  active,
  onContactsChanged,
}: {
  active: boolean;
  onContactsChanged: () => void;
}) {
  const [setup, setSetup] = useState<EmailSetup | null>(null);
  const [showSetup, setShowSetup] = useState(false);
  const [campaigns, setCampaigns] = useState<CampaignSummary[]>([]);
  const [loadingCampaigns, setLoadingCampaigns] = useState(false);
  const [senderStatus, setSenderStatus] = useState<SenderStatus | null>(null);
  const [openDraft, setOpenDraft] = useState<string | null>(null);
  const [resume, setResume] = useState<{ id: string; nonce: number } | null>(null);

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
          toast.info(`${number(result.added)} disiscritti aggiunti alla blacklist`);
        }
      },
      () => undefined,
    );
  }, [active, connected, onContactsChanged]);

  const resumeHandled = useCallback(() => setResume(null), []);
  const resumeDraft = useCallback((id: string) => {
    setResume({ id, nonce: Date.now() });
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
          {hasSender && setup?.sender && (
            <div className="header-metrics">
              <Button variant="ghost" onClick={() => setShowSetup((value) => !value)}>
                <Icon name="settings" size={16} className="size-4 text-faint" />
                {setup.sender.name}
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
      {setup && (!hasSender || showSetup) && (
        <SetupCard
          key={JSON.stringify(setup)}
          setup={setup}
          onChange={setSetup}
          onClose={hasSender ? () => setShowSetup(false) : undefined}
        />
      )}
      {setup && hasSender && (
        <Composer
          setup={setup}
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
        />
      )}
    </section>
  );
}
