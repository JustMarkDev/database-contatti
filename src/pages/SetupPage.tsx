import { useCallback, useEffect, useState } from "react";
import { detectOpencode, detectSubq, getSubqApiKey, setSubqApiKey } from "../api/ai";
import { getContextdevApiKey, setContextdevApiKey } from "../api/search";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Input } from "../components/ui/input";
import { toast } from "../components/ui/toast";
import { Icon } from "../components/Icon";
import { platform } from "../platform";
import { cn } from "../lib/utils";
import type { OpenCodeStatus, Page, ApiKeyView, SubqStatus } from "../types";

const OPENCODE_INSTALL_URL = "https://opencode.ai/v2/install";
const SUBQ_URL = "https://console.subq.ai";
const CONTEXTDEV_URL = "https://context.dev";

type Props = {
  active: boolean;
  onNavigate: (page: Page) => void;
};

type ServiceKey = "subq" | "opencode" | "contextdev";

const SERVICES: Array<{
  key: ServiceKey;
  title: string;
  description: string;
  step: number;
}> = [
  {
    key: "subq",
    title: "Classificazione SubQ Snap",
    description: "Classifica i contatti importati.",
    step: 1,
  },
  {
    key: "opencode",
    title: "Motore IA",
    description: "Capisce le richieste e legge i siti.",
    step: 2,
  },
  {
    key: "contextdev",
    title: "Ricerca siti",
    description: "Trova i siti giusti per la ricerca.",
    step: 3,
  },
];

export function SetupPage({ active, onNavigate }: Props) {
  const [step, setStep] = useState(1);
  const [opencode, setOpencode] = useState<OpenCodeStatus | null>(null);
  const [subq, setSubq] = useState<SubqStatus | null>(null);
  const [subqKey, setSubqKey] = useState<ApiKeyView | null>(null);
  const [contextdevKey, setContextdevKey] = useState<ApiKeyView | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [saving, setSaving] = useState<ServiceKey | "refresh" | null>(null);
  const [subqDraft, setSubqDraft] = useState("");
  const [contextdevDraft, setContextdevDraft] = useState("");

  const refresh = useCallback(async () => {
    await Promise.all([
      detectOpencode().then(setOpencode, () => setOpencode(null)),
      detectSubq().then(setSubq, () => setSubq(null)),
      getSubqApiKey().then(setSubqKey, () => setSubqKey(null)),
      getContextdevApiKey().then(setContextdevKey, () => setContextdevKey(null)),
    ]);
    setLoaded(true);
  }, []);

  useEffect(() => {
    if (active) void refresh();
  }, [active, refresh]);

  const done: Record<ServiceKey, boolean> = {
    subq: Boolean(subqKey?.configured || subq?.available),
    opencode: Boolean(opencode?.available),
    contextdev: Boolean(contextdevKey?.configured),
  };
  const completed = Object.values(done).filter(Boolean).length;

  useEffect(() => {
    if (!active || !loaded) return;
    setStep((current) => {
      if (current !== 1) return current;
      if (!done.subq) return 1;
      if (!done.opencode) return 2;
      if (!done.contextdev) return 3;
      return 4;
    });
  }, [active, loaded, done.subq, done.opencode, done.contextdev]);

  async function saveSubq(value: string) {
    const trimmed = value.trim();
    if (!trimmed) {
      toast.error("Incolla la chiave SubQ.");
      return;
    }
    setSaving("subq");
    try {
      await setSubqApiKey(trimmed);
      setSubq(await detectSubq().catch(() => null));
      setSubqKey(await getSubqApiKey().catch(() => null));
      setSubqDraft("");
      toast.success("Chiave SubQ salvata.");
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
            <p className="topbar-description">Ogni passaggio si può saltare.</p>
          </div>
        </header>
      </div>

      <div className="grid gap-6 px-5 pb-5 xl:grid-cols-[minmax(0,1fr)_520px]">
        <div className="min-w-0">
          <div className="flex flex-col gap-2">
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
                  Serve la chiave del tuo account SubQ.
                </p>
                <label
                  className="mt-4 mb-1.5 block text-xs font-semibold text-muted-foreground"
                  htmlFor="setup-subq-key"
                >
                  Chiave API SubQ
                </label>
                <div className="flex gap-1.5">
                  <Input
                    id="setup-subq-key"
                    type="password"
                    autoComplete="off"
                    value={subqDraft}
                    onChange={(event) => setSubqDraft(event.currentTarget.value)}
                    placeholder="Incolla la chiave SubQ"
                  />
                  <Button
                    type="button"
                    onClick={() => void saveSubq(subqDraft)}
                    disabled={saving !== null || !subqDraft.trim()}
                  >
                    {saving === "subq" ? "Salvo…" : "Salva e continua"}
                  </Button>
                </div>
                <div className="mt-2.5 flex items-center justify-end gap-3">
                  <div className="flex items-center gap-3">
                    <button
                      type="button"
                      className="text-xs text-muted-foreground underline underline-offset-2 hover:text-foreground"
                      onClick={() => void platform.openExternal(SUBQ_URL)}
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
                  Installa OpenCode e torna qui. I modelli gratis non richiedono accesso.
                </p>
                <div className="mt-4 rounded-lg border border-border-soft bg-surface p-3">
                  <div className="flex items-center justify-between gap-3">
                    <strong className="text-[13px] font-semibold">
                      OpenCode{opencode?.version ? ` ${opencode.version}` : ""}
                    </strong>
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
                  {opencode?.installed && !opencode.available && (
                    <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
                      {opencode.error ?? "Nessun modello disponibile."}
                    </p>
                  )}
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
                  Senza chiave hai 200 letture gratuite al giorno.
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
                <div className="mt-2.5 flex items-center justify-end gap-3">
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
                      Continua senza chiave
                    </button>
                  </div>
                </div>
              </>
            )}

            {step === 4 && (
              <>
                <p className="mt-1 text-[13px] leading-relaxed text-muted-foreground">
                  {completed === 3
                    ? "Tutti i servizi sono collegati."
                    : "Completa quelli mancanti da Impostazioni."}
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
                    Apri Cerca contatti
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
