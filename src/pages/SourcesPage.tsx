import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  addSeedUrls,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevMonitors,
  getContextdevSettings,
  getCoverageReport,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  readMonitorUpdates,
  setContextdevMonitor,
  setContextdevSettings,
  syncContextdevMonitors,
} from "../api/search";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import { Progress } from "../components/ui/progress";
import { toast } from "../components/ui/toast";
import { Icon } from "../components/Icon";
import { loadExplorePrefs } from "../features/explorePrefs";
import { platform } from "../platform";
import { cn } from "../lib/utils";
import { PageTabs } from "../components/PageTabs";
import type {
  ContextDevMonitor,
  ContextDevMonitors,
  ContextDevSettings,
  CoverageRow,
  CrawlProgress,
  LeadDirectory,
  SeedListView,
  SourceStatus,
  SourceTotals,
} from "../types";

const MANUAL_LIST = "Siti aggiunti";
const MAX_SITES_TO_FIND = 200;

type Props = {
  active: boolean;
};

function coverageLabel(entry: LeadDirectory) {
  return entry.regions?.length ? entry.regions.join(", ") : "Nazionale";
}

function SourceRow({
  title,
  type,
  description,
  meta,
  action,
}: {
  title: string;
  type?: { label: string; free?: boolean };
  description?: string;
  meta?: string[];
  action: ReactNode;
}) {
  return (
    <div className="source-row">
      <div className="min-w-0 flex-1">
        <div className="flex flex-wrap items-center gap-2">
          <strong className="text-[13px] font-semibold">{title}</strong>
          {type && <Badge variant={type.free ? "default" : "outline"}>{type.label}</Badge>}
        </div>
        {description && (
          <p className="mt-0.5 max-w-[70ch] text-xs leading-snug text-muted-foreground">
            {description}
          </p>
        )}
      </div>
      {meta && meta.length > 0 && (
        <span className="source-row-meta">{meta.filter(Boolean).join(" · ")}</span>
      )}
      <div className="flex shrink-0 justify-end">{action}</div>
    </div>
  );
}

function SectionCard({
  title,
  action,
  children,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Card className="overflow-hidden py-0">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border-soft px-4 py-2.5">
        <h2 className="m-0 text-[13px] font-semibold">{title}</h2>
        {action}
      </div>
      {children}
    </Card>
  );
}

export function SourcesPage({ active }: Props) {
  const [directories, setDirectories] = useState<LeadDirectory[] | null>(null);
  const [seedLists, setSeedLists] = useState<SeedListView[]>([]);
  const [totals, setTotals] = useState<SourceTotals | null>(null);
  const [statuses, setStatuses] = useState<SourceStatus[]>([]);
  const [coverage, setCoverage] = useState<CoverageRow[]>([]);
  const [settings, setSettings] = useState<ContextDevSettings | null>(null);
  const [monitors, setMonitors] = useState<ContextDevMonitors | null>(null);
  const [monitorBusy, setMonitorBusy] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [progress, setProgress] = useState<CrawlProgress | null>(null);
  const [urlDraft, setUrlDraft] = useState("");
  const [sourceQuery, setSourceQuery] = useState("");
  const [sourceCategory, setSourceCategory] = useState("");
  const [showAllQueued, setShowAllQueued] = useState(false);
  const [coverageFilter, setCoverageFilter] = useState<
    "all" | "covered" | "queue" | "uncovered" | "generic" | "invalid"
  >("all");
  const [coverageQuery, setCoverageQuery] = useState("");
  const [tab, setTab] = useState<"lists" | "sites" | "coverage">("lists");
  const [refreshKey, setRefreshKey] = useState(0);

  const refresh = useCallback(() => setRefreshKey((value) => value + 1), []);

  useEffect(() => {
    if (!active) return;
    let mounted = true;
    void Promise.all([
      listLeadDirectories(),
      listSeedLists(),
      getSourceTotals(),
      getSourceStatuses(),
      getCoverageReport(),
      getContextdevSettings(),
    ])
      .then(
        ([
          nextDirectories,
          nextSeedLists,
          nextTotals,
          nextStatuses,
          nextCoverage,
          nextSettings,
        ]) => {
          if (!mounted) return;
          setDirectories(nextDirectories);
          setSeedLists(nextSeedLists);
          setTotals(nextTotals);
          setStatuses(nextStatuses);
          setCoverage(nextCoverage);
          setSettings(nextSettings);
        },
      )
      .catch((error) => {
        if (mounted) toast.error(String(error));
      });
    void getContextdevMonitors().then(
      (next) => mounted && setMonitors(next),
      () => undefined,
    );
    return () => {
      mounted = false;
    };
  }, [active, refreshKey]);

  useEffect(() => {
    if (!active) return;
    let mounted = true;
    void readMonitorUpdates().then(
      (next) => mounted && setMonitors(next),
      () => undefined,
    );
    return () => {
      mounted = false;
    };
  }, [active]);

  useEffect(() => {
    if (!active) return;
    let unlisten: (() => void) | undefined;
    void platform
      .listen<CrawlProgress>("lead-crawl-progress", (event) => {
        setProgress(event.payload.finished ? null : event.payload);
      })
      .then((cleanup) => {
        unlisten = cleanup;
      });
    return () => unlisten?.();
  }, [active]);

  const importable = (directories ?? []).filter((entry) => entry.data_url);
  const explorable = (directories ?? []).filter((entry) => !entry.data_url);
  const categories = Array.from(new Set(explorable.map((entry) => entry.category))).sort(
    (left, right) => left.localeCompare(right),
  );
  const normalizedQuery = sourceQuery.trim().toLowerCase();
  const filteredExplorable = explorable.filter((entry) => {
    if (sourceCategory && entry.category !== sourceCategory) return false;
    if (!normalizedQuery) return true;
    return [entry.name, entry.publisher, entry.category, entry.subcategory, entry.note]
      .join(" ")
      .toLowerCase()
      .includes(normalizedQuery);
  });
  const filtering = Boolean(normalizedQuery || sourceCategory);
  const visibleMonitors = (monitors?.monitors ?? []).filter(
    (monitor) =>
      !filtering || filteredExplorable.some((entry) => entry.id === monitor.directory_id),
  );
  const seedByName = new Map(seedLists.map((row) => [row.list_name, row]));
  const statusById = new Map(statuses.map((row) => [row.source_id, row]));
  const manual = seedLists.find((row) => row.list_name === MANUAL_LIST);

  function sourceStatusLabel(entry: LeadDirectory, importable: boolean) {
    const status = statusById.get(entry.id);
    if (!status) return importable ? "Mai importato" : "Disponibile";
    if (status.imported > 0) {
      return `Già importato · ${status.imported.toLocaleString("it-IT")}`;
    }
    if (importable) {
      return status.archive > 0
        ? `In archivio · ${status.archive.toLocaleString("it-IT")}`
        : "Mai importato";
    }
    if (status.visited_pages > 0) {
      return `Letto · ${status.visited_pages.toLocaleString("it-IT")} pagine`;
    }
    return status.archive > 0
      ? `In archivio · ${status.archive.toLocaleString("it-IT")}`
      : "Disponibile";
  }

  function coverageStatus(row: CoverageRow) {
    if (!row.taxonomy_valid) return "invalid";
    if (row.generic) return "generic";
    if (row.catalog_lists > 0) return "covered";
    if (row.sites > 0) return "queue";
    return "uncovered";
  }

  const coverageCounts = {
    covered: coverage.filter((row) => coverageStatus(row) === "covered").length,
    queue: coverage.filter((row) => coverageStatus(row) === "queue").length,
    uncovered: coverage.filter((row) => coverageStatus(row) === "uncovered").length,
    generic: coverage.filter((row) => coverageStatus(row) === "generic").length,
    invalid: coverage.filter((row) => coverageStatus(row) === "invalid").length,
  };

  const normalizedCoverageQuery = coverageQuery.trim().toLowerCase();
  const coverageRows = coverage.filter((row) => {
    if (coverageFilter !== "all" && coverageStatus(row) !== coverageFilter) return false;
    if (!normalizedCoverageQuery) return true;
    return [row.category, row.subcategory ?? ""]
      .join(" ")
      .toLowerCase()
      .includes(normalizedCoverageQuery);
  });

  const catalogNames = new Set(explorable.map((entry) => entry.name));
  const queuedSeedLists = seedLists
    .filter((row) => row.list_name !== MANUAL_LIST && !catalogNames.has(row.list_name))
    .sort((left, right) => right.total - left.total);
  const visibleQueued = showAllQueued ? queuedSeedLists : queuedSeedLists.slice(0, 8);
  const totalSites = totals?.sites ?? 0;
  const pendingSites = totals?.pending ?? 0;

  async function perform(label: string, action: () => Promise<string>) {
    setBusy(label);
    try {
      const message = await action();
      toast.success(message);
      refresh();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(null);
      setProgress(null);
    }
  }

  function importDirectory(entry: LeadDirectory) {
    void perform(`Importo ${entry.name}`, async () => {
      const summary = await exploreDirectory({ sourceId: entry.id });
      return `${entry.name}: ${summary.lead_count.toLocaleString("it-IT")} indirizzi importati`;
    });
  }

  async function exploreSource(entry: LeadDirectory) {
    const confirmed = await confirmDialog({
      title: `Cercare in ${entry.name}?`,
      description:
        "L'app leggerà le pagine pubbliche dell'elenco e aggiungerà i siti trovati a quelli da leggere. Usa context.dev.",
      actionLabel: "Cerca",
    });
    if (!confirmed) return;
    void perform(`Cerco in ${entry.name}`, async () => {
      const summary = await exploreDirectory({ sourceId: entry.id });
      return `${entry.name}: ${summary.page_count.toLocaleString("it-IT")} pagine lette, ${summary.lead_count.toLocaleString("it-IT")} indirizzi`;
    });
  }

  async function updateMonitors(action: () => Promise<ContextDevMonitors>) {
    setMonitorBusy(true);
    try {
      const next = await action();
      setMonitors(next);
      if (next.problem) toast.error(next.problem);
    } catch (error) {
      toast.error(String(error));
    } finally {
      setMonitorBusy(false);
    }
  }

  function monitorStatus(monitor: ContextDevMonitor) {
    if (monitor.pending_pages > 0) {
      return `${monitor.pending_pages.toLocaleString("it-IT")} pagine cambiate`;
    }
    if (monitor.monitor_id && monitor.frequency_hours) {
      const days = monitor.frequency_hours / 24;
      return days >= 1 && Number.isInteger(days)
        ? `Controllato ogni ${days === 1 ? "giorno" : `${days} giorni`}`
        : `Controllato ogni ${monitor.frequency_hours} ore`;
    }
    return monitor.enabled ? "Da attivare" : "Non sorvegliato";
  }

  function monitorDescription(monitor: ContextDevMonitor) {
    const parts = [];
    if (monitor.pending_summary) parts.push(monitor.pending_summary);
    if (monitor.yield_per_credit != null)
      parts.push(
        `${monitor.yield_per_credit.toLocaleString("it-IT", { maximumFractionDigits: 1 })} indirizzi per credito`,
      );
    if (monitor.changes_per_week != null)
      parts.push(
        `${monitor.changes_per_week.toLocaleString("it-IT", { maximumFractionDigits: 1 })} cambi a settimana`,
      );
    if (monitor.last_error) parts.push(monitor.last_error);
    return parts.length ? parts.join(" · ") : monitor.url;
  }

  async function findSites(list: SeedListView) {
    const confirmed = await confirmDialog({
      title: `Cercare i siti di ${list.list_name}?`,
      description: `${list.without_site.toLocaleString("it-IT")} enti sono noti solo per nome. Una ricerca web per ciascuno, poi il sito viene controllato prima di leggerlo.`,
      actionLabel: "Cerca",
    });
    if (!confirmed) return;
    void perform(`Cerco i siti di ${list.list_name}`, async () => {
      const found = await findSeedSites(list.list_name, MAX_SITES_TO_FIND);
      return `${list.list_name}: ${found.toLocaleString("it-IT")} siti trovati da leggere`;
    });
  }

  async function readNewSites() {
    if (!pendingSites) return;
    const { pagesPerSite, pdfsPerSite } = loadExplorePrefs();
    const confirmed = await confirmDialog({
      title: `Leggere ${pendingSites.toLocaleString("it-IT")} siti?`,
      description:
        "L'app legge i siti in coda e salva gli indirizzi trovati. Puoi fermarla in qualsiasi momento dalla barra di avanzamento.",
      actionLabel: "Leggi",
    });
    if (!confirmed) return;
    void perform("Leggo i siti in coda", async () => {
      const summary = await exploreSeeds({
        listName: null,
        category: null,
        subcategory: null,
        regione: null,
        limit: 50,
        maxPages: pagesPerSite,
        maxPdfs: pdfsPerSite,
        maxCredits: settings?.max_credits_per_run ?? 0,
      });
      return `${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
    });
  }

  async function readSeedList(list: SeedListView) {
    if (!list.pending) return;
    const { pagesPerSite, pdfsPerSite } = loadExplorePrefs();
    const confirmed = await confirmDialog({
      title: `Leggere la lista ${list.list_name}?`,
      description: `${list.pending.toLocaleString("it-IT")} siti di questa lista sono ancora da leggere. L'app ne legge una parte e salva gli indirizzi trovati.`,
      actionLabel: "Leggi",
    });
    if (!confirmed) return;
    void perform(`Leggo ${list.list_name}`, async () => {
      const summary = await exploreSeeds({
        listName: list.list_name,
        category: null,
        subcategory: null,
        regione: null,
        limit: 50,
        maxPages: pagesPerSite,
        maxPdfs: pdfsPerSite,
        maxCredits: settings?.max_credits_per_run ?? 0,
      });
      return `${list.list_name}: ${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
    });
  }

  async function addUrl() {
    const url = urlDraft.trim();
    if (!url) {
      toast.error("Incolla un indirizzo web.");
      return;
    }
    setBusy("Aggiungo il sito");
    try {
      const added = await addSeedUrls(MANUAL_LIST, [url], null, null);
      setUrlDraft("");
      toast.success(added === 1 ? "Sito aggiunto ai siti da leggere." : "Nessun indirizzo valido.");
      refresh();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(null);
    }
  }

  async function toggleMaps() {
    if (!settings) return;
    const next = { ...settings, maps_enabled: !settings.maps_enabled };
    setSettings(next);
    try {
      setSettings(await setContextdevSettings(next));
      toast.success(next.maps_enabled ? "Google Maps attivato." : "Google Maps disattivato.");
    } catch (error) {
      setSettings(settings);
      toast.error(String(error));
    }
  }

  if (!active) return null;

  const counts = importable.length + explorable.length;

  return (
    <section className="content-island" aria-label="Fonti">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Fonti</h1>
            <p className="topbar-description">Elenchi e siti che l'assistente usa per cercare.</p>
          </div>
        </header>
      </div>

      <PageTabs
        label="Tipo di fonte"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: "lists", label: "Elenchi", count: counts },
          { value: "sites", label: "Siti in coda", count: totalSites },
          { value: "coverage", label: "Copertura", count: coverage.length },
        ]}
      />

      {busy && (
        <div className="px-5 pt-3">
          <Card className="gap-2 p-3" role="status">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <strong className="text-[13px] font-semibold">{busy}</strong>
              <span className="text-xs text-muted-foreground">
                {progress
                  ? `${progress.done} di ${progress.total} siti, ${progress.leads.toLocaleString("it-IT")} lead${progress.host ? ` · ${progress.host}` : ""}`
                  : "In corso…"}
              </span>
            </div>
            {progress && (
              <Progress
                value={(progress.done / Math.max(1, progress.total)) * 100}
                className="w-full"
              />
            )}
          </Card>
        </div>
      )}

      {tab === "lists" ? (
        <div className="flex flex-col gap-4 px-5 py-4">
          <div className="flex flex-wrap items-center gap-2">
            <div className="search-field">
              <Icon name="search" size={16} className="search-field-icon" />
              <Input
                className="pl-9"
                value={sourceQuery}
                onChange={(event) => setSourceQuery(event.currentTarget.value)}
                placeholder="Cerca un elenco o una zona…"
                aria-label="Cerca un elenco"
              />
            </div>
            <select
              className="h-8 rounded-lg border border-input bg-field px-2 text-xs text-foreground outline-none focus-visible:border-ring"
              value={sourceCategory}
              onChange={(event) => setSourceCategory(event.currentTarget.value)}
              aria-label="Categoria dell'elenco"
            >
              <option value="">Tutte le categorie</option>
              {categories.map((category) => (
                <option key={category} value={category}>
                  {category}
                </option>
              ))}
            </select>
          </div>

          <SectionCard title="Pronti da importare">
            {importable.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">
                Nessun elenco strutturato disponibile.
              </p>
            ) : (
              importable.map((entry) => (
                <SourceRow
                  key={entry.id}
                  title={entry.name}
                  type={{ label: "CSV · gratis", free: true }}
                  description={entry.note}
                  meta={[coverageLabel(entry), sourceStatusLabel(entry, true)]}
                  action={
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => importDirectory(entry)}
                      disabled={busy !== null}
                      aria-label={`Importa ${entry.name}`}
                    >
                      Importa
                    </Button>
                  }
                />
              ))
            )}
          </SectionCard>

          <SectionCard title="Elenchi pubblici">
            {filteredExplorable.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">
                Nessun elenco corrisponde alla ricerca.
              </p>
            ) : (
              filteredExplorable.map((entry) => {
                const seed = seedByName.get(entry.name);
                return (
                  <SourceRow
                    key={entry.id}
                    title={entry.name}
                    type={{ label: "Elenco" }}
                    description={entry.note}
                    meta={[coverageLabel(entry), sourceStatusLabel(entry, false)]}
                    action={
                      <div className="flex flex-wrap justify-end gap-1.5">
                        {seed && seed.without_site > 0 && (
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={() => void findSites(seed)}
                            disabled={busy !== null}
                          >
                            Trova i siti
                          </Button>
                        )}
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          onClick={() => void exploreSource(entry)}
                          disabled={busy !== null}
                        >
                          Cerca qui
                        </Button>
                      </div>
                    }
                  />
                );
              })
            )}
          </SectionCard>

          {monitors && visibleMonitors.length > 0 && (
            <SectionCard
              title={`Elenchi sorvegliati · ${monitors.used ?? 0}${monitors.limit != null ? ` di ${monitors.limit}` : ""}`}
              action={
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => void updateMonitors(syncContextdevMonitors)}
                  disabled={monitorBusy || busy !== null}
                >
                  {monitorBusy ? "Aggiorno…" : "Aggiorna sorveglianza"}
                </Button>
              }
            >
              {monitors.problem && (
                <p className="m-0 border-b border-border-soft px-4 py-2 text-xs text-muted-foreground">
                  {monitors.problem}
                </p>
              )}
              {visibleMonitors.map((monitor) => {
                const entry = directories?.find((item) => item.id === monitor.directory_id);
                return (
                  <SourceRow
                    key={monitor.directory_id}
                    title={monitor.name}
                    type={
                      monitor.monitor_id
                        ? { label: "Sorvegliato", free: true }
                        : monitor.recommended
                          ? { label: "Consigliato" }
                          : undefined
                    }
                    description={monitorDescription(monitor)}
                    meta={[
                      `${Math.round(monitor.monthly_credits).toLocaleString("it-IT")} crediti/mese`,
                      monitorStatus(monitor),
                    ]}
                    action={
                      <div className="flex flex-wrap justify-end gap-1.5">
                        {monitor.pending_pages > 0 && entry && (
                          <Button
                            type="button"
                            size="sm"
                            onClick={() => void exploreSource(entry)}
                            disabled={busy !== null}
                          >
                            Leggi le novità
                          </Button>
                        )}
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          aria-label={`${monitor.enabled ? "Smetti di sorvegliare" : "Sorveglia"} ${monitor.name}`}
                          onClick={() =>
                            void updateMonitors(() =>
                              setContextdevMonitor(monitor.directory_id, !monitor.enabled),
                            )
                          }
                          disabled={monitorBusy || busy !== null}
                        >
                          {monitor.enabled ? "Non sorvegliare" : "Sorveglia"}
                        </Button>
                      </div>
                    }
                  />
                );
              })}
            </SectionCard>
          )}
        </div>
      ) : tab === "sites" ? (
        <div className="flex flex-col gap-4 px-5 py-4">
          <SectionCard
            title={`Liste in coda · ${pendingSites.toLocaleString("it-IT")} siti da leggere`}
            action={
              <Button
                type="button"
                size="sm"
                onClick={() => void readNewSites()}
                disabled={busy !== null || pendingSites === 0}
              >
                Leggi i nuovi
              </Button>
            }
          >
            {queuedSeedLists.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">
                Nessuna lista fuori dal catalogo.
              </p>
            ) : (
              <>
                {visibleQueued.map((list) => (
                  <SourceRow
                    key={list.list_name}
                    title={list.list_name}
                    meta={[
                      `${list.total.toLocaleString("it-IT")} siti`,
                      `${list.pending.toLocaleString("it-IT")} da leggere`,
                      list.failed ? `${list.failed.toLocaleString("it-IT")} irraggiungibili` : "",
                      list.to_verify
                        ? `${list.to_verify.toLocaleString("it-IT")} da verificare`
                        : "",
                    ]}
                    action={
                      list.pending > 0 ? (
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          onClick={() => void readSeedList(list)}
                          disabled={busy !== null}
                        >
                          Leggi
                        </Button>
                      ) : (
                        <Badge variant="outline">Letta</Badge>
                      )
                    }
                  />
                ))}
                {queuedSeedLists.length > 8 && (
                  <div className="px-4 py-3">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setShowAllQueued((value) => !value)}
                    >
                      {showAllQueued
                        ? "Mostra solo le prime"
                        : `Mostra tutte (${queuedSeedLists.length})`}
                    </Button>
                  </div>
                )}
              </>
            )}
          </SectionCard>

          <SectionCard
            title="Aggiungi un sito"
            action={
              manual?.total ? (
                <span className="text-[11px] text-faint">
                  {manual.total.toLocaleString("it-IT")} aggiunti
                </span>
              ) : undefined
            }
          >
            <div className="px-4 py-3">
              <div className="flex flex-wrap gap-2">
                <Input
                  value={urlDraft}
                  onChange={(event) => setUrlDraft(event.currentTarget.value)}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void addUrl();
                  }}
                  placeholder="https://www.example.test/contatti"
                  aria-label="URL del nuovo sito"
                  className="min-w-[220px] flex-1"
                />
                <Button
                  type="button"
                  size="sm"
                  onClick={() => void addUrl()}
                  disabled={busy !== null || !urlDraft.trim()}
                >
                  Aggiungi
                </Button>
              </div>
            </div>
          </SectionCard>

          <SectionCard title="Come trova siti nuovi">
            <SourceRow
              title="Ricerca web"
              description="Una ricerca per provincia, più quella libera."
              action={<Badge variant="default">Sempre attivo</Badge>}
            />
            <SourceRow
              title="Link in uscita"
              description="Dai siti già letti, per esempio le parrocchie di una diocesi."
              action={<Badge variant="default">Sempre attivo</Badge>}
            />
            <SourceRow
              title="Google Maps"
              description="Accetta una scheda solo se nome e comune coincidono."
              action={
                <Button
                  type="button"
                  variant={settings?.maps_enabled ? "outline" : "default"}
                  size="sm"
                  onClick={() => void toggleMaps()}
                  disabled={!settings}
                >
                  {settings?.maps_enabled ? "Disattiva" : "Attiva"}
                </Button>
              }
            />
          </SectionCard>
        </div>
      ) : (
        <div className="flex flex-col gap-4 px-5 py-4">
          <div className="flex flex-wrap gap-1.5">
            {(
              [
                ["all", `Tutte ${coverage.length}`],
                ["covered", `Coperti ${coverageCounts.covered}`],
                ["queue", `Solo coda ${coverageCounts.queue}`],
                ["uncovered", `Scoperti ${coverageCounts.uncovered}`],
                ["generic", `Generiche ${coverageCounts.generic}`],
                ["invalid", `Fuori tassonomia ${coverageCounts.invalid}`],
              ] as const
            ).map(([value, label]) => (
              <Button
                key={value}
                type="button"
                size="sm"
                variant={coverageFilter === value ? "default" : "outline"}
                onClick={() => setCoverageFilter(value)}
              >
                {label}
              </Button>
            ))}
          </div>

          <div className="search-field">
            <Icon name="search" size={16} className="search-field-icon" />
            <Input
              className="pl-9"
              value={coverageQuery}
              onChange={(event) => setCoverageQuery(event.currentTarget.value)}
              placeholder="Cerca categoria o sottocategoria…"
              aria-label="Cerca nella copertura"
            />
          </div>

          <div className="overflow-x-auto rounded-lg border border-border-soft">
            <table className="w-full min-w-[760px] border-collapse text-left text-xs">
              <thead className="bg-surface text-[10px] tracking-wide text-faint uppercase">
                <tr>
                  <th className="px-3 py-2 font-semibold">Categoria</th>
                  <th className="px-3 py-2 font-semibold">Sottocategoria</th>
                  <th className="px-3 py-2 text-right font-semibold">Contatti</th>
                  <th className="px-3 py-2 text-right font-semibold">Senza regione</th>
                  <th className="px-3 py-2 text-right font-semibold">Siti</th>
                  <th className="px-3 py-2 text-right font-semibold">Da leggere</th>
                  <th className="px-3 py-2 text-right font-semibold">Catalogo</th>
                  <th className="px-3 py-2 text-right font-semibold">Coda</th>
                  <th className="px-3 py-2 font-semibold">Stato</th>
                </tr>
              </thead>
              <tbody>
                {coverageRows.map((row) => {
                  const status = coverageStatus(row);
                  return (
                    <tr
                      key={`${row.category}|${row.subcategory ?? ""}`}
                      className={cn(
                        "border-t border-border-soft",
                        status === "uncovered" && "bg-warning/5",
                        status === "invalid" && "bg-destructive/5",
                      )}
                    >
                      <td className="px-3 py-2 text-muted-foreground">{row.category}</td>
                      <td className="px-3 py-2 font-medium">{row.subcategory ?? "—"}</td>
                      <td className="px-3 py-2 text-right tabular-nums">
                        {row.contacts.toLocaleString("it-IT")}
                      </td>
                      <td className="px-3 py-2 text-right tabular-nums">
                        {row.without_region.toLocaleString("it-IT")}
                      </td>
                      <td className="px-3 py-2 text-right tabular-nums">
                        {row.sites.toLocaleString("it-IT")}
                      </td>
                      <td className="px-3 py-2 text-right tabular-nums">
                        {row.pending.toLocaleString("it-IT")}
                      </td>
                      <td className="px-3 py-2 text-right tabular-nums">{row.catalog_lists}</td>
                      <td className="px-3 py-2 text-right tabular-nums">{row.seed_lists}</td>
                      <td className="px-3 py-2">
                        <Badge
                          variant={
                            status === "covered"
                              ? "default"
                              : status === "queue" || status === "generic"
                                ? "outline"
                                : status === "uncovered"
                                  ? "warning"
                                  : "destructive"
                          }
                        >
                          {status === "covered"
                            ? "Coperto"
                            : status === "generic"
                              ? "Generica"
                              : status === "queue"
                                ? "Solo coda"
                                : status === "uncovered"
                                  ? "Scoperto"
                                  : "Fuori tassonomia"}
                        </Badge>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {coverageRows.length === 0 && (
            <p className="m-0 text-xs text-muted-foreground">Nessuna riga corrisponde al filtro.</p>
          )}
        </div>
      )}
    </section>
  );
}
