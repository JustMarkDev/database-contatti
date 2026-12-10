import { useCallback, useEffect, useState } from "react";
import { detectOpencode, detectTypesafe, getTypesafeApiKey, setTypesafeApiKey } from "../api/ai";
import { getContextdevApiKey, setContextdevApiKey } from "../api/search";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Input } from "../components/ui/input";
import { toast } from "../components/ui/toast";
import { Icon } from "../components/Icon";
import { platform } from "../platform";
import { cn } from "../lib/utils";
import type { OpenCodeStatus, Page, TypeSafeKeyView, TypeSafeStatus } from "../types";

const OPENCODE_INSTALL_URL = "https://opencode.ai/v2/install";
const TYPESAFE_URL = "https://typesafe.ai";
const CONTEXTDEV_URL = "https://context.dev";

type Props = {
  active: boolean;
  onNavigate: (page: Page) => void;
};

type ServiceKey = "typesafe" | "opencode" | "contextdev";

const SERVICES: Array<{
  key: ServiceKey;
  title: string;
  description: string;
  step: number;
}> = [
  {
    key: "typesafe",
    title: "Classificazione Jev",
    description: "Categoria, sottocategoria e località dei contatti che importi.",
    step: 1,
  },
  {
    key: "opencode",
    title: "Motore IA",
    description: "Legge i siti e capisce la richiesta. Lo installi dal sito, l'app lo rileva.",
    step: 2,
  },
  {
    key: "contextdev",
    title: "Ricerca siti",
    description: "Trova e legge i siti pubblici quando cerchi nuovi lead.",
    step: 3,
  },
];

export function SetupPage({ active, onNavigate }: Props) {
  const [step, setStep] = useState(1);
  const [opencode, setOpencode] = useState<OpenCodeStatus | null>(null);
  const [typesafe, setTypesafe] = useState<TypeSafeStatus | null>(null);
  const [typesafeKey, setTypesafeKey] = useState<TypeSafeKeyView | null>(null);
  const [contextdevKey, setContextdevKey] = useState<TypeSafeKeyView | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [saving, setSaving] = useState<ServiceKey | "refresh" | null>(null);
  const [typesafeDraft, setTypesafeDraft] = useState("");
  const [contextdevDraft, setContextdevDraft] = useState("");

  const refresh = useCallback(async () => {
    await Promise.all([
      detectOpencode().then(setOpencode, () => setOpencode(null)),
      detectTypesafe().then(setTypesafe, () => setTypesafe(null)),
      getTypesafeApiKey().then(setTypesafeKey, () => setTypesafeKey(null)),
      getContextdevApiKey().then(setContextdevKey, () => setContextdevKey(null)),
    ]);
    setLoaded(true);
  }, []);

  useEffect(() => {
    if (active) void refresh();
  }, [active, refresh]);

  const done: Record<ServiceKey, boolean> = {
    typesafe: Boolean(typesafeKey?.configured || typesafe?.available),
    opencode: Boolean(opencode?.available),
    contextdev: Boolean(contextdevKey?.configured),
  };
  const completed = Object.values(done).filter(Boolean).length;

  useEffect(() => {
    if (!active || !loaded) return;
    setStep((current) => {
      if (current !== 1) return current;
      if (!done.typesafe) return 1;
      if (!done.opencode) return 2;
      if (!done.contextdev) return 3;
      return 4;
    });
  }, [active, loaded, done.typesafe, done.opencode, done.contextdev]);

  async function saveTypesafe(value: string) {
    const trimmed = value.trim();
    if (!trimmed) {
      toast.error("Incolla la chiave TypeSafe.");
      return;
    }
    setSaving("typesafe");
    try {
      await setTypesafeApiKey(trimmed);
      setTypesafe(await detectTypesafe().catch(() => null));
      setTypesafeKey(await getTypesafeApiKey().catch(() => null));
      setTypesafeDraft("");
      toast.success("Chiave TypeSafe salvata.");
      setStep(2);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setSaving(null);
    }
  }

  async function saveContextdev(value: string) {
    const trimmed = value.trim();
    if (!trimmed) {
      toast.error("Incolla la chiave context.dev.");
      return;
    }
    setSaving("contextdev");
    try {
      await setContextdevApiKey(trimmed);
      setContextdevKey(await getContextdevApiKey().catch(() => null));
      setContextdevDraft("");
      toast.success("Chiave context.dev salvata.");
      setStep(4);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setSaving(null);
    }
  }

  async function checkOpencode() {
    setSaving("refresh");
    try {
      const status = await detectOpencode();
      setOpencode(status);
      if (status.available) {
        toast.success(
          status.authenticated
            ? "OpenCode è pronto con il tuo abbonamento."
            : "OpenCode è pronto con i modelli gratis.",
        );
        setStep(3);
      } else if (status.installed) {
        toast.warning(status.error ?? "OpenCode è installato ma non trova modelli. Riprova.");
      } else {
        toast.warning(
          "OpenCode non risulta ancora installato. Completa l'installazione e riprova.",
        );
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setSaving(null);
    }
  }

  if (!active) return null;

  const stepTitle = step === 4 ? "Puoi iniziare" : (SERVICES[step - 1]?.title ?? "");

  return (
    <section className="content-island" aria-label="Primo avvio">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h1>Primo avvio</h1>
              <Badge variant={!loaded ? "outline" : completed === 3 ? "default" : "warning"}>
                {loaded ? `${completed} di 3` : "Verifico…"}
              </Badge>
            </div>
            <p className="topbar-description">
              Collega i servizi che servono all'IA. Puoi saltare e completare dopo.
            </p>
          </div>
          <div className="header-metrics">
            <div>
              <span>Configurati</span>
              <strong>{loaded ? `${completed} di 3` : "…"}</strong>
            </div>
          </div>
        </header>
      </div>

      <div className="grid gap-6 px-5 pb-5 xl:grid-cols-[minmax(0,1fr)_520px]">
        <div className="min-w-0">
          <h2 className="m-0 text-[17px] font-semibold tracking-[-0.01em]">
            Tre servizi, una configurazione sola.
          </h2>
          <p className="mt-1 max-w-[56ch] text-[13px] leading-relaxed text-muted-foreground">
            L'app li usa solo quando servono. Non devi scegliere modelli: le chiavi restano sul tuo
            computer.
          </p>
          <div className="mt-5 flex flex-col gap-2">
            {SERVICES.map((service, index) => {
              const isDone = done[service.key];
              const isActive = loaded && step === service.step;
              return (
                <div
                  key={service.key}
                  className={cn(
                    "grid grid-cols-[28px_minmax(0,1fr)_auto] items-center gap-3 rounded-lg border p-3",
                    isActive ? "border-brand/40 bg-brand/5" : "border-border-soft bg-surface",
                  )}
                >
                  <span
                    className={cn(
                      "grid size-7 place-items-center rounded-full border text-xs font-semibold",
                      isDone
                        ? "border-brand/45 bg-brand/10 text-brand"
                        : isActive
                          ? "border-brand/35 text-brand"
                          : "border-border text-muted-foreground",
                    )}
                    aria-hidden="true"
                  >
                    {isDone ? "✓" : index + 1}
                  </span>
                  <div className="min-w-0">
                    <strong className="block text-[13px] font-semibold">{service.title}</strong>
                    <span className="block text-xs leading-snug text-muted-foreground">
                      {service.description}
                    </span>
                  </div>
                  <Badge variant={!loaded ? "outline" : isDone ? "default" : "warning"}>
                    {!loaded
                      ? "Verifico…"
                      : service.key === "opencode"
                        ? isDone
                          ? "Pronto"
                          : opencode?.installed
                            ? "Da autenticare"
                            : "Da installare"
                        : isDone
                          ? "Collegato"
                          : "Da collegare"}
                  </Badge>
                </div>
              );
            })}
          </div>
          <p className="mt-4 max-w-[62ch] rounded-lg border border-border-soft bg-surface p-3 text-xs leading-relaxed text-muted-foreground">
            Puoi saltare un passaggio: l'app te lo ricorda in{" "}
            <strong className="font-semibold text-foreground">Impostazioni → Provider IA</strong>.
            Nulla viene scaricato finché non avvii una ricerca.
          </p>
        </div>

        {!loaded ? (
          <Card className="gap-2 self-start px-5 py-6" role="status">
            <strong className="text-sm font-semibold">Controllo i servizi…</strong>
            <p className="m-0 text-[13px] leading-relaxed text-muted-foreground">
              Leggo le chiavi salvate e rilevo OpenCode. Un attimo.
            </p>
            <div className="mt-1 flex gap-1.5" aria-hidden="true">
              {[1, 2, 3].map((value) => (
                <span
                  key={value}
                  className="h-1 flex-1 animate-pulse rounded-full bg-accent"
                  style={{ animationDelay: `${value * 120}ms` }}
                />
              ))}
            </div>
          </Card>
        ) : (
          <Card className="gap-0 self-start px-5 py-5">
            <div className="mb-4 flex gap-1.5" aria-hidden="true">
              {[1, 2, 3].map((value) => (
                <span
                  key={value}
                  className={cn("h-1 flex-1 rounded-full", step > value ? "bg-brand" : "bg-accent")}
                />
              ))}
            </div>
            <div className="mb-1 text-[10px] font-semibold tracking-[0.1em] text-faint uppercase">
              {step === 4 ? "Configurazione" : `Passo ${step} di 3`}
            </div>
            <h3 className="m-0 text-base font-semibold">{stepTitle}</h3>

            {step === 1 && (
              <>
                <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                  TypeSafe assegna categoria, sottocategoria e località ai contatti. Serve la chiave
                  del tuo account TypeSafe.
                </p>
                <label
                  className="mt-4 mb-1.5 block text-xs font-semibold text-muted-foreground"
                  htmlFor="setup-typesafe-key"
                >
                  Chiave API TypeSafe
                </label>
                <div className="flex gap-1.5">
                  <Input
                    id="setup-typesafe-key"
                    type="password"
                    autoComplete="off"
                    value={typesafeDraft}
                    onChange={(event) => setTypesafeDraft(event.currentTarget.value)}
                    placeholder="Incolla la chiave TypeSafe"
                  />
                  <Button
                    type="button"
                    onClick={() => void saveTypesafe(typesafeDraft)}
                    disabled={saving !== null || !typesafeDraft.trim()}
                  >
                    {saving === "typesafe" ? "Salvo…" : "Salva e continua"}
                  </Button>
                </div>
                <div className="mt-2.5 flex items-center justify-between gap-3">
                  <span className="text-[11px] text-faint">La chiave resta sul tuo computer.</span>
                  <div className="flex items-center gap-3">
                    <button
                      type="button"
                      className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                      onClick={() => void platform.openExternal(TYPESAFE_URL)}
                    >
                      Dove la trovo?
                    </button>
                    <button
                      type="button"
                      className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                      onClick={() => setStep(2)}
                    >
                      Salta per ora
                    </button>
                  </div>
                </div>
              </>
            )}

            {step === 2 && (
              <>
                <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                  OpenCode legge i siti e capisce la richiesta. Installalo e torna qui: lo rilevo
                  io, senza terminale. I modelli gratis funzionano anche senza accedere.
                </p>
                <div className="mt-4 rounded-lg border border-border-soft bg-surface p-3">
                  <div className="flex items-center justify-between gap-3">
                    <strong className="text-[13px] font-semibold">OpenCode</strong>
                    <Badge variant={opencode?.available ? "default" : "warning"}>
                      {opencode?.available
                        ? opencode.authenticated
                          ? "Abbonamento"
                          : "Modelli gratis"
                        : opencode?.installed
                          ? "Nessun modello"
                          : "Non installato"}
                    </Badge>
                  </div>
                  <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                    {opencode?.installed
                      ? opencode.available
                        ? opencode.authenticated
                          ? `Installato${opencode.version ? ` (v${opencode.version})` : ""}, con abbonamento.`
                          : `Installato${opencode.version ? ` (v${opencode.version})` : ""}. Usa i modelli gratis; accedi a OpenCode solo se hai un abbonamento.`
                        : (opencode.error ?? "Installato, ma nessun modello disponibile.")
                      : "Scarica OpenCode dal sito ufficiale e completa l'accesso."}
                  </p>
                </div>
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    onClick={() => void platform.openExternal(OPENCODE_INSTALL_URL)}
                  >
                    Apri l'installazione
                  </Button>
                  <Button
                    type="button"
                    onClick={() => void checkOpencode()}
                    disabled={saving !== null}
                  >
                    {saving === "refresh" ? "Controllo…" : "Ricontrolla"}
                  </Button>
                  <button
                    type="button"
                    className="ml-auto text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                    onClick={() => setStep(3)}
                  >
                    Salta per ora
                  </button>
                </div>
              </>
            )}

            {step === 3 && (
              <>
                <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                  context.dev trova e legge i siti pubblici. Si usa solo quando cerchi nuovi lead,
                  non per importare o consultare l'archivio.
                </p>
                <label
                  className="mt-4 mb-1.5 block text-xs font-semibold text-muted-foreground"
                  htmlFor="setup-contextdev-key"
                >
                  Chiave API context.dev
                </label>
                <div className="flex gap-1.5">
                  <Input
                    id="setup-contextdev-key"
                    type="password"
                    autoComplete="off"
                    value={contextdevDraft}
                    onChange={(event) => setContextdevDraft(event.currentTarget.value)}
                    placeholder="Incolla la chiave context.dev"
                  />
                  <Button
                    type="button"
                    onClick={() => void saveContextdev(contextdevDraft)}
                    disabled={saving !== null || !contextdevDraft.trim()}
                  >
                    {saving === "contextdev" ? "Salvo…" : "Salva e continua"}
                  </Button>
                </div>
                <div className="mt-2.5 flex items-center justify-between gap-3">
                  <span className="text-[11px] text-faint">La chiave resta sul tuo computer.</span>
                  <div className="flex items-center gap-3">
                    <button
                      type="button"
                      className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                      onClick={() => void platform.openExternal(CONTEXTDEV_URL)}
                    >
                      Dove la trovo?
                    </button>
                    <button
                      type="button"
                      className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                      onClick={() => setStep(4)}
                    >
                      Salta per ora
                    </button>
                  </div>
                </div>
              </>
            )}

            {step === 4 && (
              <>
                <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                  Hai collegato {completed} servizi su 3. Quelli saltati puoi completarli dalle
                  Impostazioni.
                </p>
                <ul className="mt-3 flex flex-col gap-2">
                  {SERVICES.map((service) => (
                    <li key={service.key} className="flex items-center gap-2 text-xs">
                      <span
                        className={cn(
                          "grid size-4 place-items-center rounded-full border text-[9px]",
                          done[service.key]
                            ? "border-brand/45 bg-brand/10 text-brand"
                            : "border-border text-transparent",
                        )}
                        aria-hidden="true"
                      >
                        ✓
                      </span>
                      <span
                        className={done[service.key] ? "text-foreground" : "text-muted-foreground"}
                      >
                        {service.title}
                      </span>
                    </li>
                  ))}
                </ul>
                <div className="mt-4 flex flex-wrap gap-2">
                  <Button type="button" onClick={() => onNavigate("search")}>
                    <Icon name="sparkle" size={16} className="size-4" />
                    Apri Cerca lead
                  </Button>
                  <Button type="button" variant="outline" onClick={() => onNavigate("contacts")}>
                    Vai ai contatti
                  </Button>
                  <button
                    type="button"
                    className="ml-auto self-center text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                    onClick={() => setStep(1)}
                  >
                    Ricomincia
                  </button>
                </div>
              </>
            )}

            {step > 1 && step < 4 && (
              <button
                type="button"
                className="mt-4 self-start text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                onClick={() => setStep(step - 1)}
              >
                Indietro
              </button>
            )}
          </Card>
        )}
      </div>
    </section>
  );
}
