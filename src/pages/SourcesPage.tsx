import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  addContactSeeds,
  exploreDirectory,
  getContextdevMonitors,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  listSiteTasks,
  queueSiteTask,
  readMonitorUpdates,
  removeSiteTask,
  setContextdevMonitor,
} from "../api/search";
import { syncAutomationPrefs } from "../api/agentTasks";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import { Progress } from "../components/ui/progress";
import { toast } from "../components/ui/toast";
import { Icon } from "../components/Icon";
import { PageTabs } from "../components/PageTabs";
import { platform } from "../platform";
import type {
  ContextDevMonitor,
  CrawlProgress,
  LeadDirectory,
  SeedListView,
  SiteTask,
  SourceStatus,
  SourceTotals,
} from "../types";

const MANUAL_LIST = "Siti aggiunti";
const MAX_GAP_SEEDS = 500;

type Props = {
  active: boolean;
  embedded?: boolean;
  onChanged?: () => void;
};

function taskStatus(task: SiteTask) {
  if (task.running) return "In corso";
  const at = new Date(task.resume_at * 1000);
  if (at.getTime() <= Date.now()) return "In coda";
  const time = at.toLocaleTimeString("it-IT", { hour: "2-digit", minute: "2-digit" });
  const today = at.toDateString() === new Date().toDateString();
  return `Riprende ${today ? "alle" : "domani alle"} ${time}`;
}

function coverageLabel(entry: LeadDirectory) {
  return entry.regions?.length ? entry.regions.join(", ") : "Nazionale";
}

function SourceRow({
  title,
  description,
  meta,
  action,
}: {
  title: string;
  description?: string;
  meta?: string[];
  action: ReactNode;
}) {
  return (
    <div className="source-row">
      <div className="min-w-0 flex-1">
        <strong className="text-[13px] font-semibold">{title}</strong>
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
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-border px-4 py-3">
        <h2 className="m-0 text-[10px] font-medium tracking-[0.14em] uppercase text-faint">
          {title}
        </h2>
        {action}
      </div>
      {children}
    </Card>
  );
}

export function SourcesPage({ active, embedded = false, onChanged }: Props) {
  const [directories, setDirectories] = useState<LeadDirectory[] | null>(null);
  const [seedLists, setSeedLists] = useState<SeedListView[]>([]);
  const [totals, setTotals] = useState<SourceTotals | null>(null);
  const [statuses, setStatuses] = useState<SourceStatus[]>([]);
  const [tasks, setTasks] = useState<SiteTask[]>([]);
  const [monitors, setMonitors] = useState<ContextDevMonitor[]>([]);
  const [monitorBusy, setMonitorBusy] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [progress, setProgress] = useState<CrawlProgress | null>(null);
  const [sourceQuery, setSourceQuery] = useState("");
  const [sourceCategory, setSourceCategory] = useState("");
  const [showUsed, setShowUsed] = useState(false);
  const [showAllQueued, setShowAllQueued] = useState(false);
  const [tab, setTab] = useState<"lists" | "monitors" | "sites">("lists");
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
      listSiteTasks(),
      getContextdevMonitors(),
    ])
      .then(
        ([nextDirectories, nextSeedLists, nextTotals, nextStatuses, nextTasks, nextMonitors]) => {
          if (!mounted) return;
          setDirectories(nextDirectories);
          setSeedLists(nextSeedLists);
          setTotals(nextTotals);
          setStatuses(nextStatuses);
          setTasks(nextTasks);
          setMonitors(nextMonitors);
        },
      )
      .catch((error) => {
        if (mounted) toast.error(String(error));
      });
    return () => {
      mounted = false;
    };
  }, [active, refreshKey]);

  useEffect(() => {
    if (!active) return;
    let mounted = true;
    readMonitorUpdates()
      .then((next) => {
        if (mounted) setMonitors(next);
      })
      .catch((error) => {
        if (mounted) toast.error(String(error));
      });
    return () => {
      mounted = false;
    };
  }, [active]);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    const cleanups: (() => void)[] = [];
    const keep = (cleanup: () => void) => {
      if (cancelled) cleanup();
      else cleanups.push(cleanup);
    };
    void platform
      .listen<CrawlProgress>("lead-crawl-progress", (event) => {
        setProgress(event.payload.finished ? null : event.payload);
      })
      .then(keep);
    void platform
      .listen<string | null>("site-queue-changed", (event) => {
        if (event.payload) toast.info(event.payload);
        refresh();
        onChanged?.();
      })
      .then(keep);
    return () => {
      cancelled = true;
      cleanups.forEach((cleanup) => cleanup());
    };
  }, [active, onChanged, refresh]);

  const statusById = new Map(statuses.map((row) => [row.source_id, row]));
  const wasUsed = (entry: LeadDirectory) => {
    const status = statusById.get(entry.id);
    return Boolean(status && (status.imported > 0 || status.visited_pages > 0));
  };
  const availableLists = (directories ?? []).filter((entry) => showUsed || !wasUsed(entry));
  const categories = Array.from(new Set(availableLists.map((entry) => entry.category))).sort(
    (left, right) => left.localeCompare(right),
  );
  const normalizedQuery = sourceQuery.trim().toLowerCase();
  const filteredLists = availableLists
    .filter((entry) => {
      if (sourceCategory && entry.category !== sourceCategory) return false;
      if (!normalizedQuery) return true;
      return [entry.name, entry.publisher, entry.category, entry.subcategory, entry.note]
        .join(" ")
        .toLowerCase()
        .includes(normalizedQuery);
    })
    .sort((left, right) => {
      const direct = Number(Boolean(right.data_url)) - Number(Boolean(left.data_url));
      return direct || left.name.localeCompare(right.name, "it");
    });
  const catalogNames = new Set((directories ?? []).map((entry) => entry.name));
  const queuedSeedLists = seedLists
    .filter((row) => row.list_name !== MANUAL_LIST && !catalogNames.has(row.list_name))
    .sort(
      (left, right) =>
        right.priority - left.priority ||
        right.total - left.total ||
        left.list_name.localeCompare(right.list_name, "it"),
    );
  const siteQueues = queuedSeedLists.filter((row) => row.total > row.without_site);
  const nameQueues = queuedSeedLists.filter((row) => row.without_site > 0);
  const visibleSiteQueues = showAllQueued ? siteQueues : siteQueues.slice(0, 8);
  const visibleNameQueues = showAllQueued ? nameQueues : nameQueues.slice(0, 8);
  const withoutSiteTotal = nameQueues.reduce((sum, row) => sum + row.without_site, 0);
  const totalSites = totals?.sites ?? 0;
  const pendingSites = totals?.pending ?? 0;

  async function perform(label: string, action: () => Promise<string>) {
    setBusy(label);
    try {
      const message = await action();
      toast.success(message);
      refresh();
      onChanged?.();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(null);
      setProgress(null);
    }
  }

  function addContacts(entry: LeadDirectory) {
    void perform(`Cerco in ${entry.name}`, async () => {
      const summary = await exploreDirectory({ sourceId: entry.id });
      return `${entry.name}: ${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
    });
  }

  async function updateQueue(action: () => Promise<SiteTask[]>) {
    try {
      await syncAutomationPrefs();
      setTasks(await action());
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function toggleMonitor(monitor: ContextDevMonitor) {
    setMonitorBusy(monitor.directory_id);
    try {
      setMonitors(await setContextdevMonitor(monitor.directory_id, !monitor.enabled));
    } catch (error) {
      toast.error(String(error));
    } finally {
      setMonitorBusy(null);
    }
  }

  function queueAction(kind: SiteTask["kind"], listName: string | null, start: ReactNode) {
    const task = tasks.find((row) => row.kind === kind && row.list_name === listName);
    if (!task) return start;
    return (
      <div className="flex items-center gap-1.5">
        <Badge variant="outline" title={task.note ?? undefined}>
          {taskStatus(task)}
        </Badge>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={`Ferma ${listName ?? "tutti i siti"}`}
          onClick={() => void updateQueue(() => removeSiteTask(task.id))}
        >
          Ferma
        </Button>
      </div>
    );
  }

  async function addGapSeeds() {
    const confirmed = await confirmDialog({
      title: "Aggiungere siti dai contatti?",
      description:
        "L'app sceglie le categorie e le zone con meno copertura e mette in coda i siti non ancora presenti.",
      actionLabel: "Aggiungi",
    });
    if (!confirmed) return;
    void perform("Aggiungo siti dai contatti", async () => {
      const added = await addContactSeeds(null, null, null, MAX_GAP_SEEDS);
      return `${added.toLocaleString("it-IT")} siti aggiunti alla coda`;
    });
  }

  if (!active) return null;

  const body = (
    <>
      <PageTabs
        label="Sezioni delle fonti"
        value={tab}
        onChange={setTab}
        tabs={[
          { value: "lists", label: "Elenchi", count: availableLists.length },
          {
            value: "monitors",
            label: "Monitoraggio",
            count: monitors.filter((monitor) => monitor.enabled).length,
          },
          { value: "sites", label: "Siti in coda", count: totalSites },
        ]}
      />

      {(busy || progress) && (
        <div className="px-5 pt-3">
          <Card className="gap-2 p-3" role="status">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <strong className="text-[13px] font-semibold">{busy ?? progress?.label}</strong>
              <span className="text-xs text-muted-foreground">
                {progress
                  ? `${progress.done} di ${progress.total} siti, ${progress.leads.toLocaleString("it-IT")} contatti${progress.host ? ` · ${progress.host}` : ""}`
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
              className="h-9 rounded-[2px] border border-input bg-field px-3 text-xs text-foreground outline-none focus-visible:border-ring"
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
            <label className="settings-check">
              <input
                type="checkbox"
                checked={showUsed}
                onChange={(event) => setShowUsed(event.currentTarget.checked)}
              />
              Mostra elenchi già usati
            </label>
          </div>

          <SectionCard title="Elenchi disponibili">
            {filteredLists.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">
                Nessun elenco nuovo: hai già usato tutti gli elenchi disponibili.
              </p>
            ) : (
              filteredLists.map((entry) => (
                <SourceRow
                  key={entry.id}
                  title={entry.name}
                  description={entry.note}
                  meta={[wasUsed(entry) ? "Già usato" : "", coverageLabel(entry)]}
                  action={
                    <Button
                      type="button"
                      size="sm"
                      onClick={() => addContacts(entry)}
                      disabled={busy !== null}
                      aria-label={`Aggiungi contatti da ${entry.name}`}
                    >
                      Aggiungi contatti
                    </Button>
                  }
                />
              ))
            )}
          </SectionCard>
        </div>
      ) : tab === "monitors" ? (
        <div className="flex flex-col gap-4 px-5 py-4">
          <SectionCard title="Monitoraggio">
            {monitors.map((monitor) => {
              const entry = directories?.find((item) => item.id === monitor.directory_id);
              return (
                <SourceRow
                  key={monitor.directory_id}
                  title={monitor.name}
                  description={monitor.last_error ?? undefined}
                  meta={[
                    monitor.pending_pages
                      ? `${monitor.pending_pages.toLocaleString("it-IT")} novità`
                      : "",
                    `${monitor.monthly_credits.toLocaleString("it-IT")} crediti/mese`,
                  ]}
                  action={
                    <div className="flex items-center gap-2">
                      {monitor.pending_pages > 0 && entry && (
                        <Button
                          type="button"
                          size="sm"
                          onClick={() => addContacts(entry)}
                          disabled={busy !== null}
                          aria-label={`Leggi le novità di ${monitor.name}`}
                        >
                          Leggi
                        </Button>
                      )}
                      <label className="settings-check">
                        <input
                          type="checkbox"
                          aria-label={`Monitora ${monitor.name}`}
                          checked={monitor.enabled}
                          disabled={monitorBusy !== null}
                          onChange={() => void toggleMonitor(monitor)}
                        />
                        {monitor.enabled ? "Attivo" : "Spento"}
                      </label>
                    </div>
                  }
                />
              );
            })}
          </SectionCard>
        </div>
      ) : (
        <div className="flex flex-col gap-4 px-5 py-4">
          <SectionCard
            title={`Siti in coda · ${pendingSites.toLocaleString("it-IT")} da leggere`}
            action={
              <div className="flex flex-wrap justify-end gap-1.5">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => void addGapSeeds()}
                  disabled={busy !== null}
                >
                  Aggiungi dai contatti
                </Button>
                {queueAction(
                  "read",
                  null,
                  <Button
                    type="button"
                    size="sm"
                    onClick={() => void updateQueue(() => queueSiteTask("read", null))}
                    disabled={pendingSites === 0}
                  >
                    Leggi i siti in coda
                  </Button>,
                )}
              </div>
            }
          >
            {siteQueues.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">
                Nessun sito fuori dagli elenchi.
              </p>
            ) : (
              <>
                {visibleSiteQueues.map((list) => (
                  <SourceRow
                    key={list.list_name}
                    title={list.list_name}
                    meta={[
                      `${Math.max(0, list.total - list.without_site).toLocaleString("it-IT")} siti`,
                      `${list.pending.toLocaleString("it-IT")} da leggere`,
                      list.to_verify
                        ? `${list.to_verify.toLocaleString("it-IT")} da verificare`
                        : "",
                    ]}
                    action={queueAction(
                      "read",
                      list.list_name,
                      list.pending > 0 ? (
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          onClick={() =>
                            void updateQueue(() => queueSiteTask("read", list.list_name))
                          }
                        >
                          Leggi
                        </Button>
                      ) : (
                        <Badge variant="outline">Letta</Badge>
                      ),
                    )}
                  />
                ))}
                {siteQueues.length > 8 && (
                  <div className="px-4 py-3">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setShowAllQueued((value) => !value)}
                    >
                      {showAllQueued
                        ? "Mostra solo le prime"
                        : `Mostra tutte (${siteQueues.length})`}
                    </Button>
                  </div>
                )}
              </>
            )}
          </SectionCard>

          <SectionCard
            title={`Enti senza sito da cercare · ${withoutSiteTotal.toLocaleString("it-IT")}`}
          >
            {nameQueues.length === 0 ? (
              <p className="px-4 py-4 text-xs text-muted-foreground">Nessun ente da cercare.</p>
            ) : (
              <>
                {visibleNameQueues.map((list) => (
                  <SourceRow
                    key={list.list_name}
                    title={list.list_name}
                    meta={[
                      `${list.without_site.toLocaleString("it-IT")} da cercare`,
                      list.category ?? "",
                      list.subcategory ?? "",
                    ]}
                    action={queueAction(
                      "find",
                      list.list_name,
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() =>
                          void updateQueue(() => queueSiteTask("find", list.list_name))
                        }
                      >
                        Trova i siti
                      </Button>,
                    )}
                  />
                ))}
                {nameQueues.length > 8 && (
                  <div className="px-4 py-3">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      onClick={() => setShowAllQueued((value) => !value)}
                    >
                      {showAllQueued
                        ? "Mostra solo i primi"
                        : `Mostra tutti (${nameQueues.length})`}
                    </Button>
                  </div>
                )}
              </>
            )}
          </SectionCard>
        </div>
      )}
    </>
  );

  if (embedded) return <div className="sources-embedded">{body}</div>;

  return (
    <section className="content-island" aria-label="Fonti">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Fonti</h1>
            <p className="topbar-description">Elenchi e siti da cui arrivano i contatti.</p>
          </div>
        </header>
      </div>
      {body}
    </section>
  );
}
