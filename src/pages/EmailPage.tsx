import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  attachEmailAudience,
  controlEmailCampaign,
  discardEmailDraft,
  getEmailSetup,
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
  done: "Completata",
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

function hasAnyFilter(audience: CampaignAudience) {
  return AUDIENCE_GROUPS.some(
    ({ key }) => audience[key].include.length > 0 || audience[key].exclude.length > 0,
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
}: {
  setup: EmailSetup;
  onChange: (setup: EmailSetup) => void;
}) {
  const readyDomains = setup.domains.filter((domain) => domain.ready);
  const [key, setKey] = useState("");
  const [senderName, setSenderName] = useState(setup.sender?.name ?? "");
  const [senderEmail, setSenderEmail] = useState(
    setup.sender?.email ?? (readyDomains[0] ? `info@${readyDomains[0].name}` : ""),
  );
  const [postalAddress, setPostalAddress] = useState(setup.postalAddress ?? "");
  const [saving, setSaving] = useState(false);

  async function saveKey(value: string) {
    setSaving(true);
    try {
      onChange(await setNightmailApiKey(value));
      setKey("");
      toast.success(value ? "Nightmail collegato" : "Chiave rimossa");
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  }

  async function saveProfile() {
    setSaving(true);
    try {
      onChange(await saveEmailProfile({ senderEmail, senderName, postalAddress }));
      toast.success("Impostazioni di invio salvate");
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2>Impostazioni di invio</h2>
        {setup.ready ? (
          <Badge>Pronto</Badge>
        ) : (
          setup.problem && <Badge variant="warning">{setup.problem}</Badge>
        )}
      </CardHeader>
      <CardContent className="email-setup">
        <section className="settings-row" aria-label="Collegamento Nightmail">
          <div className="settings-row-label">
            <strong>1. Collega Nightmail</strong>
            <span>Il servizio che spedisce le email.</span>
          </div>
          <div className="settings-row-control">
            {setup.keyConfigured ? (
              <p className="settings-note">
                Collegato{setup.workspaceName ? ` a «${setup.workspaceName}»` : ""}
                {setup.keyFromEnv ? " con la chiave da NIGHTMAIL_API_KEY." : "."}
              </p>
            ) : (
              <p className="settings-note">
                Su nightmail.dev apri API keys, crea una chiave e incollala qui. Basta farlo una
                volta.
              </p>
            )}
            <form
              className="key-form"
              onSubmit={(event) => {
                event.preventDefault();
                void saveKey(key.trim());
              }}
            >
              <Input
                aria-label="Chiave Nightmail"
                type="password"
                autoComplete="off"
                value={key}
                onChange={(event) => setKey(event.target.value)}
                placeholder={setup.keyConfigured ? "Sostituisci la chiave" : "Incolla la chiave"}
              />
              <Button type="submit" variant="outline" disabled={!key.trim() || saving}>
                Collega
              </Button>
              {setup.keyConfigured && !setup.keyFromEnv && (
                <Button
                  type="button"
                  variant="ghost"
                  disabled={saving}
                  onClick={() => void saveKey("")}
                >
                  Scollega
                </Button>
              )}
            </form>
          </div>
        </section>
        {setup.keyConfigured && (
          <section className="settings-row" aria-label="Mittente">
            <div className="settings-row-label">
              <strong>2. Chi firma le email</strong>
              <span>Nome, indirizzo e recapito postale.</span>
            </div>
            <form
              className="settings-row-control"
              onSubmit={(event) => {
                event.preventDefault();
                void saveProfile();
              }}
            >
              <div className="flex flex-wrap gap-1.5">
                {setup.domains.length === 0 && (
                  <Badge variant="warning">Nessun dominio su Nightmail</Badge>
                )}
                {setup.domains.map((domain) => (
                  <Badge key={domain.name} variant={domain.ready ? "default" : "warning"}>
                    {domain.name} {domain.ready ? "verificato" : "in verifica"}
                  </Badge>
                ))}
              </div>
              <Field label="Nome mittente">
                <Input
                  aria-label="Nome mittente"
                  value={senderName}
                  onChange={(event) => setSenderName(event.target.value)}
                />
              </Field>
              <Field label="Indirizzo mittente" hint="Deve usare un dominio verificato.">
                <Input
                  aria-label="Indirizzo mittente"
                  type="email"
                  value={senderEmail}
                  onChange={(event) => setSenderEmail(event.target.value)}
                />
              </Field>
              <Field
                label="Indirizzo postale"
                hint="Compare in piccolo in fondo a ogni campagna, come richiesto dalla legge."
              >
                <textarea
                  aria-label="Indirizzo postale"
                  className="native-textarea"
                  rows={3}
                  value={postalAddress}
                  onChange={(event) => setPostalAddress(event.target.value)}
                  placeholder={"Via e numero\nCAP Città (Provincia)"}
                />
              </Field>
              <div>
                <Button
                  type="submit"
                  disabled={
                    saving || !senderName.trim() || !senderEmail.trim() || !postalAddress.trim()
                  }
                >
                  Salva
                </Button>
              </div>
            </form>
          </section>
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
        <span key={`${excluded}-${value}`} className="email-chip" data-excluded={excluded}>
          <span className="text-faint">{excluded ? `Escludi ${label.toLowerCase()}` : label}</span>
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
  return (
    <div className="email-sender-strip" data-tone={tone}>
      <span className="email-sender-grade" aria-hidden>
        {status.warmingUp ? "⋯" : (status.grade ?? "–")}
      </span>
      <span className="email-sender-text">
        <strong>
          {status.standing
            ? "Nightmail ha limitato gli invii"
            : status.warmingUp
              ? "Mittente in rodaggio"
              : `Reputazione del mittente: ${status.grade ?? "in calcolo"}`}
        </strong>
        <span>
          {status.warmingUp
            ? `Nightmail valuta i primi ${number(status.needed)} destinatari (finora ${number(status.sent)}). `
            : ""}
          {status.unlimited
            ? "Nessun limite giornaliero."
            : `Fino a ${number(status.dailyLimit ?? 0)} email al giorno.`}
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

const SUGGESTIONS = [
  "Rendila più bella, con colori eleganti",
  "Più breve",
  "Più formale",
  "Aggiungi un pulsante verso sergioprocopio.it",
];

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

function useNightmailDraft(content: EmailContent | null, enabled: boolean) {
  const [draftId, setDraftId] = useState<string | null>(null);
  const [draftUrl, setDraftUrl] = useState<string | null>(null);
  const [review, setReview] = useState<DraftReview | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [contentError, setContentError] = useState<string | null>(null);
  const idRef = useRef<string | null>(null);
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
              if (saved.url) setDraftUrl(saved.url);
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

  const forget = useCallback(() => {
    generation.current += 1;
    const id = idRef.current;
    idRef.current = null;
    setDraftId(null);
    setDraftUrl(null);
    setReview(null);
    setError(null);
    setContentError(null);
    setSaving(false);
    return id;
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

  return { draftId, draftUrl, review, saving, error, contentError, forget, recheck };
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
      <label htmlFor="email-postal-fix">
        Manca l'indirizzo postale, obbligatorio in fondo alle email: aggiungilo e il voto sale.
      </label>
      <textarea
        id="email-postal-fix"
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

function Composer({
  setup,
  active,
  onCampaignsChanged,
  onSetupChange,
}: {
  setup: EmailSetup;
  active: boolean;
  onCampaignsChanged: () => void;
  onSetupChange: (setup: EmailSetup) => void;
}) {
  const [request, setRequest] = useState("");
  const [mode, setMode] = useState<"write" | "paste">("write");
  const [message, setMessage] = useState("");
  const [plan, setPlan] = useState<CampaignPlan | null>(null);
  const [content, setContent] = useState<EmailContent | null>(null);
  const [images, setImages] = useState<EmailImage[]>([]);
  const [preview, setPreview] = useState<AudiencePreview | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [ai, setAi] = useState<{ changes: string[]; before: EmailContent } | null>(null);
  const [aiBusy, setAiBusy] = useState<string | null>(null);
  const [ask, setAsk] = useState("");
  const [ready, setReady] = useState<CampaignSummary | null>(null);
  const [editorOpened, setEditorOpened] = useState(false);
  const autoFix = useRef(2);
  const previewGeneration = useRef(0);

  const saved = useMemo(
    () => content && { ...content, attachments: usedAttachments(content, images) },
    [content, images],
  );
  const nightmail = useNightmailDraft(saved, active);

  const audience = plan?.audience;
  useEffect(() => {
    if (!audience || !active) return;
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

  const revise = useCallback(
    async (instruction: string, problems: string[], label: string) => {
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
        });
        const next = {
          ...content,
          subject: revision.subject,
          previewText: revision.previewText,
          html: revision.html,
        };
        if (!sameContent(next, content)) {
          setAi({ changes: revision.changes, before: content });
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
    [content, images],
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
      void revise("", [nightmail.contentError], "Correggo l'impaginazione…");
    } else if (fixable.length > 0) {
      autoFix.current -= 1;
      void revise(
        "",
        fixable.map((finding) => finding.hint),
        "Sistemo quello che segnala Nightmail…",
      );
    }
  }, [fixable, nightmail.contentError, nightmail.saving, aiBusy, revise]);

  useEffect(() => {
    if (!editorOpened || !nightmail.draftId) return;
    const id = nightmail.draftId;
    const reload = () => {
      loadEmailDraft(id).then(
        (loaded) =>
          setContent((current) => {
            if (!current) return current;
            const next = {
              name: loaded.name || current.name,
              subject: loaded.subject,
              previewText: loaded.previewText,
              html: loaded.html,
              attachments: loaded.attachments,
            };
            if (sameContent(next, current)) return current;
            autoFix.current = 0;
            setAi(null);
            return next;
          }),
        () => undefined,
      );
    };
    window.addEventListener("focus", reload);
    return () => window.removeEventListener("focus", reload);
  }, [editorOpened, nightmail.draftId]);

  async function prepare() {
    setBusy("plan");
    try {
      const next = await planEmailCampaign(request, mode === "paste" ? message : null);
      setPreview(null);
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

  function editByHand(patch: Partial<EmailContent>) {
    autoFix.current = 0;
    setAi(null);
    setContent((current) => current && { ...current, ...patch });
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
      setAi({ changes: revision.changes, before: content });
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
      toast.success("Prova inviata", { description: `Controlla la casella ${to}.` });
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
    const skipped = target.skipped ?? 0;
    const ok = await confirmDialog({
      title: `Inviare a ${number(eligible)} contatti?`,
      description: [
        skipped
          ? `${number(skipped)} indirizzi vengono saltati perché disiscritti o a rischio.`
          : "",
        target.heldBack
          ? `Nightmail sta ancora valutando il mittente: questa volta partono solo i contatti più affidabili. Gli altri ${number(target.heldBack)} li raggiungi mandando di nuovo la stessa email dopo il voto.`
          : "",
        preview?.recentlyMailed
          ? `${number(preview.recentlyMailed)} contatti sono esclusi perché hanno già ricevuto un'email negli ultimi 30 giorni.`
          : "",
        target.planDays
          ? `Nightmail la spedisce in ${target.planDays} giorni, a gruppi crescenti, per proteggere il dominio.`
          : "",
        "Puoi mettere in pausa quando vuoi dalla lista qui sotto.",
      ]
        .filter(Boolean)
        .join(" "),
      actionLabel: "Invia",
    });
    if (!ok) return;
    setBusy("launch");
    try {
      await launchEmailCampaign(target.id);
      toast.success("Invio avviato");
      nightmail.forget();
      clear();
      onCampaignsChanged();
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  }

  function clear() {
    setPlan(null);
    setContent(null);
    setImages([]);
    setPreview(null);
    setReady(null);
    setAi(null);
    setAsk("");
    setRequest("");
    setMessage("");
    setEditorOpened(false);
  }

  async function restart() {
    const id = nightmail.forget();
    clear();
    if (id) {
      await discardEmailDraft(id).catch(() => undefined);
      onCampaignsChanged();
    }
  }

  const updateAudience = (patch: Partial<CampaignAudience>) =>
    setPlan((current) => current && { ...current, audience: { ...current.audience, ...patch } });

  if (!plan || !content) {
    return (
      <Card className="island-section">
        <CardHeader className="section-heading">
          <h2>Nuova email</h2>
        </CardHeader>
        <CardContent>
          <div className="email-segment" role="radiogroup" aria-label="Come vuoi partire">
            <button
              type="button"
              role="radio"
              aria-checked={mode === "write"}
              onClick={() => setMode("write")}
            >
              Scrivila con l'IA
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={mode === "paste"}
              onClick={() => setMode("paste")}
            >
              Ho già il testo
            </button>
          </div>
          <form
            className="email-ask"
            onSubmit={(event) => {
              event.preventDefault();
              void prepare();
            }}
          >
            {mode === "paste" && (
              <textarea
                aria-label="Messaggio"
                className="native-textarea email-ask-input"
                rows={8}
                value={message}
                onChange={(event) => setMessage(event.target.value)}
                placeholder="Incolla qui l'email che hai già scritto, anche in HTML. L'IA la impagina senza cambiarne le parole e corregge quello che Nightmail segnala."
              />
            )}
            <textarea
              aria-label="Richiesta campagna"
              className="native-textarea email-ask-input"
              rows={mode === "paste" ? 2 : 3}
              value={request}
              onChange={(event) => setRequest(event.target.value)}
              placeholder={
                mode === "paste"
                  ? "A chi la mandi? Es.: a tutte le Pro Loco del Nord"
                  : "Cosa vuoi mandare e a chi? Es.: manda a tutte le Pro Loco italiane, tranne Sud e Isole, la presentazione del nuovo spettacolo"
              }
            />
            <div className="email-ask-foot">
              <span className="settings-note">
                {mode === "paste"
                  ? "L'IA sceglie i contatti e impagina la tua email. Prima dell'invio la vedi e la puoi cambiare."
                  : "L'IA sceglie i contatti e scrive l'email. Prima dell'invio la vedi e la puoi cambiare."}
              </span>
              <Button
                type="submit"
                disabled={!request.trim() || (mode === "paste" && !message.trim()) || busy !== null}
              >
                <Icon name="sparkle" size={16} className="size-4" />
                {busy === "plan" ? "Preparo l'email…" : "Prepara l'email"}
              </Button>
            </div>
          </form>
        </CardContent>
      </Card>
    );
  }

  const check = nightmail.review?.check ?? null;
  const blockers =
    check?.findings.filter((finding) => !finding.fixable && finding.severity === "error") ?? [];
  const working = aiBusy !== null || nightmail.saving;
  const verdict = !check
    ? "Nightmail sta controllando l'email…"
    : blockers.length > 0
      ? blockers.map((finding) => finding.title).join(". ")
      : fixable.length > 0
        ? "Ci sono ancora cose da sistemare nel testo."
        : "Pronta per l'invio.";
  const locked = ready !== null;
  const total = ready?.eligible ?? preview?.total ?? 0;

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2>{content.name || "Nuova email"}</h2>
        <Button variant="ghost" size="sm" onClick={() => void restart()} disabled={busy !== null}>
          {locked ? "Elimina e ricomincia" : "Ricomincia"}
        </Button>
      </CardHeader>
      <CardContent className="email-workbench">
        <EmailPreview
          draftId={nightmail.draftId}
          senderName={setup.sender?.name ?? ""}
          subject={content.subject}
          previewText={content.previewText}
          review={nightmail.review}
          busy={working}
          error={nightmail.error}
          onFixClients={
            working
              ? null
              : (hints) => {
                  autoFix.current = 2;
                  void revise(
                    "Make the email display well in every listed mail client.",
                    hints,
                    "Sistemo l'email per tutti i programmi di posta…",
                  );
                }
          }
        />
        <div className="email-assistant">
          <section className="email-audience" aria-label="Destinatari">
            {plan.summary && <p className="email-review-lead">{plan.summary}</p>}
            {preview ? (
              <div className="email-count">
                <strong>{number(preview.total)}</strong>
                <span>contatti</span>
                {preview.byArea.length > 0 && (
                  <ul className="email-areas">
                    {preview.byArea.map((area) => (
                      <li key={area.name}>
                        {area.name} <strong>{number(area.count)}</strong>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            ) : (
              <p className="settings-note">Conto i contatti…</p>
            )}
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
              {!hasAnyFilter(plan.audience) && (
                <Badge variant="warning">Nessun filtro: andrebbe a tutto il database</Badge>
              )}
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
                  Anche i contatti di cui non si conosce la zona
                  {preview.unknownArea > 0 ? ` (${number(preview.unknownArea)})` : ""}
                </label>
              )}
          </section>

          <section className="email-verdict" aria-label="Stato dell'email" data-busy={working}>
            <p>
              <strong>{aiBusy ?? (nightmail.saving ? "Aggiorno l'anteprima…" : verdict)}</strong>
            </p>
            {fixable.length > 0 && !working && autoFix.current <= 0 && (
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  void revise(
                    "",
                    fixable.map((finding) => finding.hint),
                    "Sistemo quello che segnala Nightmail…",
                  )
                }
              >
                <Icon name="sparkle" size={14} className="size-3.5" />
                Sistema con l'IA
              </Button>
            )}
            {ai && ai.changes.length > 0 && (
              <div className="email-ai-changes">
                <span>L'IA ha cambiato:</span>
                <ul>
                  {ai.changes.map((change) => (
                    <li key={change}>{change}</li>
                  ))}
                </ul>
                <Button
                  variant="ghost"
                  size="sm"
                  disabled={working}
                  onClick={() => {
                    autoFix.current = 0;
                    setContent(ai.before);
                    setAi(null);
                  }}
                >
                  Annulla le modifiche dell'IA
                </Button>
              </div>
            )}
            {check?.findings.some((finding) => finding.ruleId === "postal-address") && (
              <PostalAddressFix
                setup={setup}
                onSetupChange={onSetupChange}
                onSaved={nightmail.recheck}
              />
            )}
            {check && <CheckDetails check={check} />}
          </section>

          <form
            className="email-ask-ai"
            onSubmit={(event) => {
              event.preventDefault();
              void askAi(ask);
            }}
          >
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
              placeholder="Chiedi una modifica: es. aggiungi la data dello spettacolo, 12 marzo"
            />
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
            <div className="actions-row">
              <Button type="submit" variant="outline" disabled={!ask.trim() || working}>
                <Icon name="sparkle" size={16} className="size-4" />
                Modifica
              </Button>
              <Button
                type="button"
                variant="ghost"
                disabled={working}
                onClick={() => void addImage()}
              >
                Aggiungi un'immagine
              </Button>
              {nightmail.draftUrl && (
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() => {
                    setEditorOpened(true);
                    void platform.openExternal(nightmail.draftUrl ?? "");
                  }}
                >
                  Apri l'editor di Nightmail
                </Button>
              )}
            </div>
            {editorOpened && (
              <p className="settings-note">
                Quando torni qui le modifiche fatte nell'editor di Nightmail compaiono da sole.
              </p>
            )}
          </form>

          <details className="email-manual">
            <summary>Modifica a mano</summary>
            <Field label="Oggetto">
              <Input
                aria-label="Oggetto"
                value={content.subject}
                onChange={(event) => editByHand({ subject: event.target.value })}
              />
            </Field>
            <Field label="Frase di anteprima" hint="Compare accanto all'oggetto nella casella.">
              <Input
                aria-label="Frase di anteprima"
                value={content.previewText}
                maxLength={150}
                onChange={(event) => editByHand({ previewText: event.target.value })}
              />
            </Field>
            <Field
              label="HTML"
              hint="Titoli, paragrafi, sezioni colorate, colonne, pulsanti e immagini nel formato di Nightmail."
            >
              <textarea
                aria-label="HTML dell'email"
                className="native-textarea email-html-input"
                rows={12}
                spellCheck={false}
                value={content.html}
                onChange={(event) => editByHand({ html: event.target.value })}
              />
            </Field>
          </details>

          <div className="email-send">
            <Button
              variant="outline"
              onClick={() => void sendTest()}
              disabled={busy !== null || working || !nightmail.draftId || !setup.sender}
            >
              {busy === "test" ? "Invio la prova…" : "Mandami una prova"}
            </Button>
            <Button
              onClick={() => void send()}
              disabled={
                busy !== null || working || !nightmail.draftId || !preview?.total || !setup.ready
              }
            >
              <Icon name="play" size={16} className="size-4" />
              {busy === "attach"
                ? "Preparo i destinatari…"
                : busy === "launch"
                  ? "Avvio…"
                  : `Invia a ${number(total)} contatti`}
            </Button>
            {!setup.ready && (
              <span className="settings-note">Prima completa le impostazioni di invio.</span>
            )}
            {setup.sender && (
              <span className="settings-note">La prova arriva a {setup.sender.email}.</span>
            )}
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
      ? `Troppe segnalazioni di spam (${percent(stats.complaintRate)}): Nightmail può mettere in pausa l'invio.`
      : (stats.bounceRate ?? 0) > 0.02
        ? `Molti indirizzi inesistenti (${percent(stats.bounceRate)}): Nightmail può mettere in pausa l'invio.`
        : null;
  const total = campaign.recipients ?? 0;
  const done = stats.delivered + stats.bounced;
  return (
    <div className="email-metrics-wrap">
      {total > 0 && (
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
  onChanged,
}: {
  campaigns: CampaignSummary[];
  loading: boolean;
  onChanged: () => void;
}) {
  const [busy, setBusy] = useState<string | null>(null);

  async function control(campaign: CampaignSummary, action: "pause" | "resume" | "cancel") {
    if (
      action === "cancel" &&
      !(await confirmDialog({
        title: "Annullare la campagna?",
        description: "Chi non l'ha ancora ricevuta non la riceverà. Non si può tornare indietro.",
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

  return (
    <Card className="island-section">
      <CardHeader className="section-heading section-heading-row">
        <h2>Campagne</h2>
        <Button variant="outline" size="sm" onClick={onChanged} disabled={loading}>
          {loading ? "Aggiorno…" : "Aggiorna"}
        </Button>
      </CardHeader>
      <CardContent className="email-campaigns">
        {campaigns.length === 0 && !loading && (
          <p className="table-empty-state">
            Nessuna campagna ancora. Scrivi qui sopra a chi vuoi mandare la prima.
          </p>
        )}
        {campaigns.map((campaign) => {
          const note = campaign.pauseReason ?? campaign.guard ?? campaign.error ?? campaign.waiting;
          return (
            <article key={campaign.id} className="email-campaign" aria-label={campaign.name}>
              <div className="email-campaign-main">
                <div className="flex flex-wrap items-center gap-2">
                  <strong>{campaign.name}</strong>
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
                <span className="settings-note">
                  {campaign.subject ?? ""}
                  {campaign.recipients !== null
                    ? ` — ${number(campaign.recipients)} destinatari`
                    : ""}
                  {campaign.finishAt && campaign.state === "sending"
                    ? `, fine prevista ${new Date(campaign.finishAt).toLocaleString("it-IT")}`
                    : ""}
                </span>
                {note && <span className="settings-note email-campaign-note">{note}</span>}
                <CampaignMetrics campaign={campaign} />
              </div>
              <div className="actions-row">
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
                {campaign.url && (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => void platform.openExternal(campaign.url ?? "")}
                  >
                    Apri su Nightmail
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
          toast.info(
            `${number(result.added)} indirizzi disiscritti da Nightmail aggiunti alla blacklist`,
          );
        }
      },
      () => undefined,
    );
  }, [active, connected, onContactsChanged]);

  if (!active) return null;
  return (
    <section className="content-island" aria-label="Invio Email">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Invio Email</h1>
            <p className="topbar-description">
              Scrivi cosa mandare e a chi: l'IA prepara l'email, Nightmail la spedisce.
            </p>
          </div>
          {setup?.ready && (
            <div className="header-metrics">
              <Button variant="outline" onClick={() => setShowSetup((value) => !value)}>
                <Icon name="settings" size={16} className="size-4 text-faint" />
                {showSetup ? "Chiudi impostazioni" : "Impostazioni di invio"}
              </Button>
            </div>
          )}
        </header>
      </div>
      {!setup && <p className="table-status">Controllo il collegamento…</p>}
      {connected && senderStatus && (
        <div className="island-section">
          <SenderStrip status={senderStatus} />
        </div>
      )}
      {setup && (!setup.ready || showSetup) && (
        <SetupCard key={JSON.stringify(setup)} setup={setup} onChange={setSetup} />
      )}
      {setup && connected && (
        <Composer
          setup={setup}
          active={active}
          onCampaignsChanged={refreshCampaigns}
          onSetupChange={setSetup}
        />
      )}
      {connected && (
        <CampaignList
          campaigns={campaigns}
          loading={loadingCampaigns}
          onChanged={refreshCampaigns}
        />
      )}
    </section>
  );
}
