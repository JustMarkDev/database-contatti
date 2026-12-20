import { useCallback, useEffect, useState, type ReactNode } from "react";
import { detectOpencode, detectSubq, getSubqApiKey, setSubqApiKey } from "../api/ai";
import { getMcpCommand, syncAutomationPrefs } from "../api/agentTasks";
import { getEmailSetup, saveEmailProfile, setNightmailApiKey } from "../api/email";
import { exportDatabaseBackup, importDatabaseBackup } from "../api/backup";
import { refreshDashboard } from "../api/contacts";
import {
  getContextdevApiKey,
  getContextdevSettings,
  getContextdevUsage,
  getContextdevUsageHistory,
  setContextdevApiKey,
  setContextdevSettings,
} from "../api/search";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../components/ui/table";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectGroupLabel,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../components/ui/select";
import { Icon } from "../components/Icon";
import { PageTabs } from "../components/PageTabs";
import {
  loadExplorePrefs,
  PAGES_PER_SITE_OPTIONS,
  saveExplorePrefs,
  PDFS_PER_SITE_OPTIONS,
  type ExplorePrefs,
} from "../features/explorePrefs";
import {
  EFFORT_LEVELS,
  loadOpenCodePrefs,
  saveOpenCodePrefs,
  type OpenCodePrefs,
} from "../features/opencodePrefs";
import { toast } from "../components/ui/toast";
import { emptyFilters } from "../features/filters";
import { platform } from "../platform";
import type {
  ContextDevSettings,
  ContextDevUsage,
  ContextDevUsageHistory,
  OpenCodeStatus,
  ApiKeyView,
  EmailSetup,
  SubqStatus,
} from "../types";

function opencodeProvider(id: string) {
  const slash = id.indexOf("/");
  return slash === -1 ? "opencode" : id.slice(0, slash);
}

function isFreeModel(id: string) {
  return /(?:^|[-_:])free$/i.test(id);
}

const OPENCODE_PROVIDER_ORDER = ["opencode", "opencode-go"];
const OPENCODE_PROVIDER_LABELS: Record<string, string> = {
  "opencode-go": "OpenCode Go (abbonamento)",
  opencode: "OpenCode",
};

function groupOpenCodeModels(models: OpenCodeStatus["models"]) {
  const groups = new Map<string, OpenCodeStatus["models"]>();
  for (const model of models) {
    const provider = opencodeProvider(model.id);
    groups.set(provider, [...(groups.get(provider) ?? []), model]);
  }
  return [...groups.entries()].sort(([left], [right]) => {
    const rank = (provider: string) => {
      const index = OPENCODE_PROVIDER_ORDER.indexOf(provider);
      return index === -1 ? OPENCODE_PROVIDER_ORDER.length : index;
    };
    return rank(left) - rank(right) || left.localeCompare(right);
  });
}

function formatCount(value: number) {
  return value.toLocaleString("it-IT");
}

type Tab = "services" | "credits" | "search" | "data";

type Props = {
  active: boolean;
  busy: boolean;
  setBusy: (value: string | false) => void;
  onSummary: (contacts: number, blacklist: number, reviewCount: number) => void | Promise<void>;
  onDatabaseRestored?: () => void | Promise<void>;
  onBlacklistCount: (value: number) => void | Promise<void>;
  onOpenSetup?: () => void;
};

function SettingsGroup({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className="settings-group" aria-label={title}>
      <header className="settings-group-head">
        <h2>{title}</h2>
        {action}
      </header>
      <div className="settings-group-body">{children}</div>
    </section>
  );
}

function ServiceRow({
  name,
  role,
  status,
  error,
  children,
}: {
  name: string;
  role: string;
  status?: { label: string; ok: boolean } | null;
  error?: string | null;
  children?: ReactNode;
}) {
  return (
    <div className="settings-row" aria-label={name} role="group">
      <div className="settings-row-label">
        <strong>{name}</strong>
        <span>{role}</span>
      </div>
      <div className="settings-row-control">
        {status && (
          <Badge className="self-start" variant={status.ok ? "default" : "warning"}>
            {status.label}
          </Badge>
        )}
        {error && <p className="settings-note">{error}</p>}
        {children}
      </div>
    </div>
  );
}

function ApiKeyForm({
  label,
  configured,
  removable,
  onSave,
}: {
  label: string;
  configured: boolean;
  removable: boolean;
  onSave: (value: string) => Promise<boolean>;
}) {
  const [draft, setDraft] = useState("");

  async function save(value: string) {
    if (await onSave(value)) setDraft("");
  }

  return (
    <form
      className="key-form"
      onSubmit={(event) => {
        event.preventDefault();
        void save(draft.trim());
      }}
    >
      <Input
        aria-label={label}
        type="password"
        autoComplete="off"
        value={draft}
        onChange={(event) => setDraft(event.target.value)}
        placeholder={configured ? "Sostituisci la chiave" : "Incolla la chiave"}
      />
      <Button type="submit" variant="outline" disabled={!draft.trim()}>
        Salva chiave
      </Button>
      {removable && (
        <Button type="button" variant="ghost" onClick={() => void save("")}>
          Rimuovi
        </Button>
      )}
    </form>
  );
}

function ServicesTab({ active, onOpenSetup }: { active: boolean; onOpenSetup?: () => void }) {
  const [opencode, setOpencode] = useState<OpenCodeStatus | null>(null);
  const [subq, setSubq] = useState<SubqStatus | null>(null);
  const [subqKey, setSubqKey] = useState<ApiKeyView | null>(null);
  const [contextdevKey, setContextdevKey] = useState<ApiKeyView | null>(null);
  const [emailSetup, setEmailSetup] = useState<EmailSetup | null>(null);
  const [senderName, setSenderName] = useState("");
  const [senderEmail, setSenderEmail] = useState("");
  const [loading, setLoading] = useState(true);
  const [prefs, setPrefs] = useState<OpenCodePrefs>(loadOpenCodePrefs);
  const [mcpCommand, setMcpCommand] = useState<string | null>(null);

  function updatePrefs(next: OpenCodePrefs) {
    setPrefs(next);
    saveOpenCodePrefs(next);
    void syncAutomationPrefs();
  }

  const refresh = useCallback(async () => {
    setLoading(true);
    await Promise.all([
      detectOpencode().then(setOpencode, () => setOpencode(null)),
      detectSubq().then(setSubq, () => setSubq(null)),
      getSubqApiKey().then(setSubqKey, () => setSubqKey(null)),
      getContextdevApiKey().then(setContextdevKey, () => setContextdevKey(null)),
      getEmailSetup().then(
        (setup) => {
          setEmailSetup(setup);
          setSenderName(setup.sender?.name ?? "");
          setSenderEmail(setup.sender?.email ?? "");
        },
        () => setEmailSetup(null),
      ),
      getMcpCommand().then(
        (command) => setMcpCommand(typeof command === "string" ? command : null),
        () => setMcpCommand(null),
      ),
    ]);
    setLoading(false);
  }, []);

  useEffect(() => {
    if (active) void refresh();
  }, [active, refresh]);

  async function saveSubqKey(value: string) {
    try {
      setSubqKey(await setSubqApiKey(value));
      setSubq(await detectSubq());
      toast.success(value ? "Chiave SubQ salvata." : "Chiave SubQ rimossa.");
      return true;
    } catch (error) {
      toast.error(String(error));
      return false;
    }
  }

  async function saveContextdevKey(value: string) {
    try {
      setContextdevKey(await setContextdevApiKey(value));
      toast.success(value ? "Chiave context.dev salvata." : "Chiave context.dev rimossa.");
      return true;
    } catch (error) {
      toast.error(String(error));
      return false;
    }
  }

  async function saveNightmailKey(value: string) {
    try {
      const setup = await setNightmailApiKey(value);
      setEmailSetup(setup);
      setSenderName(setup.sender?.name ?? "");
      setSenderEmail(setup.sender?.email ?? "");
      toast.success(value ? "Nightmail collegato." : "Nightmail scollegato.");
      return true;
    } catch (error) {
      toast.error(String(error));
      return false;
    }
  }

  async function saveSenderIdentity() {
    if (!senderName.trim() || !senderEmail.trim()) return;
    try {
      const setup = await saveEmailProfile({ senderName, senderEmail });
      setEmailSetup(setup);
      toast.success("Mittente salvato.");
    } catch (error) {
      toast.error(String(error));
    }
  }

  const currentModel =
    opencode && prefs.model && opencode.models.some((model) => model.id === prefs.model)
      ? prefs.model
      : (opencode?.selected_model ?? "");
  const modelGroups = opencode ? groupOpenCodeModels(opencode.models) : [];
  const defaultEffort = opencode?.models.find((model) => model.id === currentModel)?.variants[0];

  useEffect(() => {
    if (
      opencode?.selected_model &&
      prefs.model &&
      !opencode.models.some((model) => model.id === prefs.model)
    ) {
      updatePrefs({ model: opencode.selected_model, effort: null });
    }
  }, [opencode, prefs.model]);

  const opencodeStatus = opencode
    ? !opencode.installed
      ? { label: "Non installato", ok: false }
      : opencode.models.length === 0
        ? { label: "Nessun modello", ok: false }
        : { label: opencode.authenticated ? "Abbonamento" : "Modelli gratis", ok: true }
    : null;

  return (
    <SettingsGroup
      title="Servizi collegati"
      action={
        <div className="flex gap-2">
          {onOpenSetup && (
            <Button type="button" variant="ghost" size="sm" onClick={onOpenSetup}>
              Configurazione guidata
            </Button>
          )}
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => void refresh()}
            disabled={loading}
          >
            {loading ? "Verifica…" : "Ricontrolla"}
          </Button>
        </div>
      }
    >
      <ServiceRow
        name="SubQ Snap"
        role="Classifica i contatti"
        status={
          subqKey || subq
            ? subqKey?.configured
              ? {
                  label: subqKey.from_env ? "Chiave da SUBQ_API_KEY" : "Collegato",
                  ok: true,
                }
              : { label: "Chiave mancante", ok: false }
            : null
        }
      >
        <ApiKeyForm
          label="Chiave API SubQ"
          configured={Boolean(subqKey?.configured)}
          removable={Boolean(subqKey?.configured && !subqKey.from_env)}
          onSave={saveSubqKey}
        />
      </ServiceRow>
      <ServiceRow
        name={opencode?.version ? `OpenCode ${opencode.version}` : "OpenCode"}
        role="Capisce le richieste e legge i siti"
        status={opencodeStatus}
        error={opencode?.error}
      >
        {opencode && opencode.models.length > 0 && (
          <div className="grid gap-2 sm:grid-cols-[minmax(0,1fr)_160px]">
            <Select
              value={currentModel}
              onValueChange={(model) =>
                updatePrefs({ ...prefs, model: model as string, effort: null })
              }
            >
              <SelectTrigger aria-label="Modello OpenCode">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {modelGroups.map(([provider, models]) => (
                  <SelectGroup key={provider}>
                    <SelectGroupLabel>
                      {OPENCODE_PROVIDER_LABELS[provider] ?? provider}
                    </SelectGroupLabel>
                    {models.map((model) => (
                      <SelectItem key={model.id} value={model.id}>
                        {model.id}
                        {isFreeModel(model.id) && (
                          <span className="ms-2 text-[11px] text-brand">gratis</span>
                        )}
                      </SelectItem>
                    ))}
                  </SelectGroup>
                ))}
              </SelectContent>
            </Select>
            <Select
              value={prefs.effort ?? "default"}
              onValueChange={(effort) =>
                updatePrefs({
                  ...prefs,
                  effort: effort === "default" ? null : (effort as string),
                })
              }
            >
              <SelectTrigger aria-label="Impegno del modello">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="default">
                  Impegno predefinito{defaultEffort ? ` (${defaultEffort})` : ""}
                </SelectItem>
                {EFFORT_LEVELS.map((level) => (
                  <SelectItem key={level} value={level}>
                    {level}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        )}
      </ServiceRow>
      <ServiceRow
        name="context.dev"
        role="Trova e legge i siti pubblici"
        status={
          contextdevKey
            ? contextdevKey.configured
              ? {
                  label: contextdevKey.from_env
                    ? "Chiave da CONTEXT_DEV_API_KEY"
                    : "Chiave API configurata",
                  ok: true,
                }
              : { label: "Solo letture gratuite", ok: false }
            : null
        }
      >
        <ApiKeyForm
          label="Chiave API context.dev"
          configured={Boolean(contextdevKey?.configured)}
          removable={Boolean(contextdevKey?.configured && !contextdevKey.from_env)}
          onSave={saveContextdevKey}
        />
      </ServiceRow>
      <ServiceRow
        name="Nightmail"
        role="Invio email e mittente predefinito"
        status={
          emailSetup
            ? emailSetup.keyConfigured
              ? emailSetup.ready
                ? { label: "Collegato", ok: true }
                : { label: "Da completare", ok: false }
              : { label: "Non collegato", ok: false }
            : null
        }
      >
        <ApiKeyForm
          label="Chiave Nightmail"
          configured={Boolean(emailSetup?.keyConfigured)}
          removable={Boolean(emailSetup?.keyConfigured && !emailSetup?.keyFromEnv)}
          onSave={saveNightmailKey}
        />
        {emailSetup?.keyConfigured && (
          <form
            className="key-form"
            onSubmit={(event) => {
              event.preventDefault();
              void saveSenderIdentity();
            }}
          >
            <Input
              aria-label="Nome mittente"
              value={senderName}
              placeholder="Nome"
              onChange={(event) => setSenderName(event.target.value)}
            />
            <Input
              aria-label="Email mittente"
              type="email"
              value={senderEmail}
              placeholder="email@dominio.it"
              onChange={(event) => setSenderEmail(event.target.value)}
            />
            <Button
              type="submit"
              variant="outline"
              disabled={!senderName.trim() || !senderEmail.trim()}
            >
              Salva mittente
            </Button>
          </form>
        )}
        {emailSetup?.problem && <p className="settings-note">{emailSetup.problem}</p>}
        {emailSetup?.sender && (
          <p className="settings-note">
            Le email partono da {emailSetup.sender.email} e le risposte tornano allo stesso
            indirizzo. Disiscrizioni, segnalazioni spam e bounce permanenti finiscono
            automaticamente negli esclusi.
          </p>
        )}
        {emailSetup && emailSetup.domains.length > 0 && (
          <p className="settings-note">
            Domini: {emailSetup.domains.map((domain) => domain.name).join(", ")}
          </p>
        )}
      </ServiceRow>
      {mcpCommand && (
        <ServiceRow
          name="Assistenti AI (MCP)"
          role="Leggono i contatti e avviano ricerche da soli: incolla questo comando nel programma che usi"
        >
          <p className="settings-note">
            Può leggere ed esportare i contatti, importare file, avviare ricerche e completare i
            dati in background.
          </p>
          <div className="flex flex-wrap items-center gap-2">
            <code className="settings-code" aria-label="Comando MCP">
              {mcpCommand}
            </code>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() =>
                void navigator.clipboard.writeText(mcpCommand).then(
                  () => toast.success("Comando copiato."),
                  () => toast.error("Copia non riuscita: seleziona il testo e copialo a mano."),
                )
              }
            >
              Copia
            </Button>
          </div>
        </ServiceRow>
      )}
    </SettingsGroup>
  );
}

function NumberSetting({
  label,
  hint,
  value,
  onCommit,
}: {
  label: string;
  hint?: string;
  value: number;
  onCommit: (value: number) => void;
}) {
  return (
    <label className="settings-field">
      <span>{label}</span>
      <Input
        key={`${label}-${value}`}
        type="number"
        min={0}
        aria-label={label}
        defaultValue={value}
        onBlur={(event) => {
          const next = Math.max(0, Number(event.currentTarget.value) || 0);
          if (next !== value) onCommit(next);
        }}
      />
      {hint && <small>{hint}</small>}
    </label>
  );
}

function ChoiceSetting({
  label,
  hint,
  value,
  options,
  onChange,
}: {
  label: string;
  hint?: string;
  value: number;
  options: readonly number[];
  onChange: (value: number) => void;
}) {
  return (
    <label className="settings-field">
      <span>{label}</span>
      <Select value={String(value)} onValueChange={(next) => onChange(Number(next))}>
        <SelectTrigger aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => (
            <SelectItem key={option} value={String(option)}>
              {option}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      {hint && <small>{hint}</small>}
    </label>
  );
}

function UsageHistory({ history }: { history: ContextDevUsageHistory | null }) {
  if (!history) return null;
  const days = history.history?.data ?? [];
  const peak = Math.max(1, ...days.map((day) => day.credits_used));
  return (
    <SettingsGroup title="Ultimi 30 giorni">
      {history.problem && <p className="settings-note">{history.problem}</p>}
      {history.history && (
        <div className="flex flex-col gap-2">
          <p className="m-0 text-sm">
            <strong>{formatCount(history.history.total_credits_used)}</strong> crediti ·{" "}
            {formatCount(history.history.total_request_count)} richieste
          </p>
          <div className="usage-bars" role="img" aria-label="Crediti usati ogni giorno">
            {days.map((day) => (
              <span
                key={day.start}
                className="usage-bar"
                style={{ height: `${Math.max(2, (day.credits_used / peak) * 100)}%` }}
                title={`${new Date(day.start).toLocaleDateString("it-IT")}: ${formatCount(day.credits_used)} crediti`}
              />
            ))}
          </div>
        </div>
      )}
      {history.runs.length > 0 && (
        <Table aria-label="Costo delle ultime ricerche">
          <TableHeader>
            <TableRow>
              <TableHead>Ricerca</TableHead>
              <TableHead>Data</TableHead>
              <TableHead className="text-right">Crediti</TableHead>
              <TableHead className="text-right">Letture gratuite</TableHead>
              <TableHead className="text-right">Contatti</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {history.runs.map((run) => (
              <TableRow key={run.id}>
                <TableCell>{run.label}</TableCell>
                <TableCell>{new Date(run.created_at).toLocaleDateString("it-IT")}</TableCell>
                <TableCell className="text-right">{formatCount(run.credits_used)}</TableCell>
                <TableCell className="text-right">{formatCount(run.free_reads)}</TableCell>
                <TableCell className="text-right">{formatCount(run.lead_count)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </SettingsGroup>
  );
}

function CreditsTab({ active }: { active: boolean }) {
  const [contextdevKey, setContextdevKey] = useState<ApiKeyView | null>(null);
  const [contextdev, setContextdev] = useState<ContextDevSettings | null>(null);
  const [usage, setUsage] = useState<ContextDevUsage | null>(null);
  const [history, setHistory] = useState<ContextDevUsageHistory | null>(null);

  useEffect(() => {
    if (!active) return;
    void getContextdevApiKey().then(setContextdevKey, () => setContextdevKey(null));
    void getContextdevSettings().then(setContextdev, () => setContextdev(null));
    void getContextdevUsage().then(setUsage, () => setUsage(null));
    void getContextdevUsageHistory().then(setHistory, () => setHistory(null));
  }, [active]);

  async function saveContextdev(next: ContextDevSettings) {
    try {
      setContextdev(await setContextdevSettings(next));
      setUsage(await getContextdevUsage().catch(() => null));
    } catch (error) {
      toast.error(String(error));
    }
  }

  const keyless = usage?.keyless;
  const balance = usage?.usage;
  const topupWithoutBudget =
    balance?.auto_topup.enabled && !balance.auto_topup.monthly_budget_credits;

  return (
    <>
      <SettingsGroup title="Saldo context.dev">
        <dl className="settings-stats">
          <div>
            <dt>Crediti rimasti</dt>
            <dd>
              {balance
                ? formatCount(balance.credits_remaining)
                : contextdevKey?.configured
                  ? "—"
                  : "Nessuna chiave"}
            </dd>
          </div>
          {keyless?.enabled && (
            <div>
              <dt>Letture gratuite oggi</dt>
              <dd>
                {formatCount(keyless.remaining)} su {formatCount(keyless.limit)}
              </dd>
            </div>
          )}
          {balance?.plan && (
            <div>
              <dt>Piano</dt>
              <dd>
                {balance.plan.name}
                {balance.plan.concurrent_requests
                  ? ` · ${formatCount(balance.plan.concurrent_requests)} in parallelo`
                  : ""}
              </dd>
            </div>
          )}
          {balance?.next_refill && (
            <div>
              <dt>Rinnovo</dt>
              <dd>
                {new Date(balance.next_refill.at).toLocaleDateString("it-IT")} ·{" "}
                {formatCount(balance.next_refill.credits)}
              </dd>
            </div>
          )}
        </dl>
        {topupWithoutBudget && (
          <Badge className="self-start" variant="warning">
            Ricarica automatica senza budget
          </Badge>
        )}
        {usage?.problem && <p className="settings-note">{usage.problem}</p>}
        {contextdev && (
          <label className="settings-check">
            <input
              type="checkbox"
              checked={contextdev.keyless_first}
              onChange={(event) =>
                void saveContextdev({ ...contextdev, keyless_first: event.currentTarget.checked })
              }
            />
            Usa prima le letture gratuite
          </label>
        )}
      </SettingsGroup>

      <UsageHistory history={history} />
    </>
  );
}

function SearchSettingsTab({ active }: { active: boolean }) {
  const [contextdev, setContextdev] = useState<ContextDevSettings | null>(null);
  const [explore, setExplore] = useState<ExplorePrefs>(loadExplorePrefs);

  function updateExplore(next: ExplorePrefs) {
    setExplore(next);
    saveExplorePrefs(next);
    void syncAutomationPrefs();
  }

  useEffect(() => {
    if (!active) return;
    void getContextdevSettings().then(setContextdev, () => setContextdev(null));
  }, [active]);

  async function saveContextdev(next: ContextDevSettings) {
    try {
      setContextdev(await setContextdevSettings(next));
    } catch (error) {
      toast.error(String(error));
    }
  }

  return (
    <>
      <SettingsGroup title="Come trova siti nuovi">
        <p className="settings-note">
          La ricerca web e i link in uscita dai siti già letti sono sempre attivi.
        </p>
        {contextdev && (
          <label className="settings-check">
            <input
              type="checkbox"
              checked={contextdev.maps_enabled}
              onChange={(event) =>
                void saveContextdev({ ...contextdev, maps_enabled: event.currentTarget.checked })
              }
            />
            Usa anche Google Maps
          </label>
        )}
      </SettingsGroup>

      {contextdev && (
        <SettingsGroup title="Limiti per ricerca">
          <div className="settings-fields">
            <ChoiceSetting
              label="Pagine per sito"
              hint="1 credito l'una"
              value={explore.pagesPerSite}
              options={PAGES_PER_SITE_OPTIONS}
              onChange={(pagesPerSite) => updateExplore({ ...explore, pagesPerSite })}
            />
            <ChoiceSetting
              label="PDF per sito"
              hint="Letti dall'app, nessun credito"
              value={explore.pdfsPerSite}
              options={PDFS_PER_SITE_OPTIONS}
              onChange={(pdfsPerSite) => updateExplore({ ...explore, pdfsPerSite })}
            />
            <NumberSetting
              label="Crediti al massimo per ricerca"
              hint="0 = nessun limite"
              value={contextdev.max_credits_per_run}
              onCommit={(max_credits_per_run) =>
                void saveContextdev({ ...contextdev, max_credits_per_run })
              }
            />
            <NumberSetting
              label="Riserva di crediti"
              hint="Mai spesi"
              value={contextdev.reserve}
              onCommit={(reserve) => void saveContextdev({ ...contextdev, reserve })}
            />
          </div>
        </SettingsGroup>
      )}
    </>
  );
}

export function SettingsPage({
  active,
  busy,
  setBusy,
  onSummary,
  onDatabaseRestored,
  onBlacklistCount,
  onOpenSetup,
}: Props) {
  const [version, setVersion] = useState<string | null>(null);
  const [tab, setTab] = useState<Tab>("services");

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    void platform.appVersion().then(
      (value) => {
        if (!cancelled) setVersion(value);
      },
      () => {
        if (!cancelled) setVersion(null);
      },
    );
    return () => {
      cancelled = true;
    };
  }, [active]);

  async function handleExportBackup() {
    try {
      const today = new Date().toISOString().slice(0, 10);
      const path = await platform.saveFile({
        defaultPath: `copia-contatti-${today}.sqlite3.zst`,
        filters: [
          { name: "Copia di sicurezza compressa (.zst)", extensions: ["zst"] },
          { name: "Database SQLite non compresso (.sqlite3, .db)", extensions: ["sqlite3", "db"] },
        ],
      });
      if (!path) return;

      setBusy("Copia di sicurezza in corso");
      const toastId = toast.loading("Creo la copia di sicurezza…");
      try {
        const report = await exportDatabaseBackup(path);
        const sizeDisplay =
          report.size_bytes >= 1024 * 1024 * 1024
            ? `${(report.size_bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`
            : `${(report.size_bytes / (1024 * 1024)).toFixed(1)} MB`;
        toast.success(`Copia di sicurezza salvata (${sizeDisplay})`, {
          id: toastId,
          description: report.path,
        });
      } catch (error) {
        toast.error("Copia di sicurezza non riuscita", { id: toastId, description: String(error) });
      } finally {
        setBusy(false);
      }
    } catch (error) {
      toast.error("Impossibile salvare la copia di sicurezza", { description: String(error) });
    }
  }

  async function handleImportBackup() {
    try {
      const selected = await platform.openFiles({
        multiple: false,
        filters: [{ name: "Copia di sicurezza", extensions: ["zst", "zip", "sqlite3", "db"] }],
      });
      if (!selected) return;
      const filePath = Array.isArray(selected) ? selected[0] : selected;
      if (!filePath) return;

      const confirmed = await confirmDialog({
        title: "Ripristinare la copia di sicurezza?",
        description: "Tutti i dati attuali vengono sostituiti. Non si può annullare.",
        actionLabel: "Ripristina",
        cancelLabel: "Annulla",
        variant: "destructive",
      });
      if (!confirmed) return;

      setBusy("Ripristino in corso");
      const toastId = toast.loading("Ripristino la copia…");
      try {
        const report = await importDatabaseBackup(filePath);
        if (onDatabaseRestored) {
          await onDatabaseRestored();
        } else {
          const dashboard = await refreshDashboard(emptyFilters());
          await onSummary(
            dashboard.database_total,
            dashboard.blacklist_count,
            dashboard.pending_review_count,
          );
          await onBlacklistCount(dashboard.blacklist_count);
        }
        toast.success("Copia ripristinata", {
          id: toastId,
          description: `${report.contact_count.toLocaleString("it-IT")} contatti, ${report.blacklist_count.toLocaleString("it-IT")} esclusi.`,
        });
      } catch (error) {
        toast.error("Ripristino non riuscito", { id: toastId, description: String(error) });
      } finally {
        setBusy(false);
      }
    } catch (error) {
      toast.error("Impossibile aprire la copia di sicurezza", { description: String(error) });
    }
  }

  if (!active) return null;

  return (
    <section className="content-island" aria-label="Impostazioni">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div className="flex flex-wrap items-center gap-2">
            <h1>Impostazioni</h1>
            {version && (
              <Badge
                variant="outline"
                className="font-mono normal-case tracking-normal"
                aria-label={`Versione applicazione ${version}`}
                title={`Versione applicazione ${version}`}
              >
                v{version}
              </Badge>
            )}
          </div>
        </header>
      </div>

      <PageTabs
        label="Sezioni delle impostazioni"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: "services", label: "Servizi" },
          { value: "credits", label: "Consumo" },
          { value: "search", label: "Ricerca" },
          { value: "data", label: "Dati" },
        ]}
      />

      <div className="settings-body">
        {tab === "services" && <ServicesTab active={active} onOpenSetup={onOpenSetup} />}
        {tab === "credits" && <CreditsTab active={active} />}
        {tab === "search" && <SearchSettingsTab active={active} />}
        {tab === "data" && (
          <SettingsGroup title="Copia di sicurezza">
            <p className="settings-note">
              Un unico file compresso (.zst) con contatti, esclusi e storico. Le vecchie copie .zip
              si importano ancora.
            </p>
            <div className="flex flex-wrap gap-2">
              <Button type="button" onClick={() => void handleExportBackup()} disabled={busy}>
                <Icon name="download" size={16} className="size-4" />
                Salva copia di sicurezza
              </Button>
              <Button
                type="button"
                variant="outline"
                onClick={() => void handleImportBackup()}
                disabled={busy}
              >
                <Icon name="upload" size={16} className="size-4" />
                Ripristina copia
              </Button>
            </div>
          </SettingsGroup>
        )}
      </div>
    </section>
  );
}
