import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  addContactSeeds,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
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
import { PageTabs } from "../components/PageTabs";
import { platform } from "../platform";
import type {
  CrawlProgress,
  LeadDirectory,
  SeedListView,
  SourceStatus,
  SourceTotals,
} from "../types";

const MANUAL_LIST = "Siti aggiunti";
const MAX_SITES_TO_FIND = 200;
const MAX_GAP_SEEDS = 500;

function exploreQueued(
  listName: string | null,
  pagesPerSite: number,
  pdfsPerSite: number,
  maxCredits: number,
) {
  return exploreSeeds({
    listName,
    category: null,
    subcategory: null,
    regione: null,
    limit: 50,
    maxPages: pagesPerSite,
    maxPdfs: pdfsPerSite,
    maxCredits,
  });
}

type Props = {
  active: boolean;
  embedded?: boolean;
  onChanged?: () => void;
};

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
  const [maxCredits, setMaxCredits] = useState(0);
  const [busy, setBusy] = useState<string | null>(null);
  const [progress, setProgress] = useState<CrawlProgress | null>(null);
  const [sourceQuery, setSourceQuery] = useState("");
  const [sourceCategory, setSourceCategory] = useState("");
  const [showUsed, setShowUsed] = useState(false);
  const [showAllQueued, setShowAllQueued] = useState(false);
  const [tab, setTab] = useState<"lists" | "sites">("lists");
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
      getContextdevSettings(),
    ])
      .then(([nextDirectories, nextSeedLists, nextTotals, nextStatuses, nextSettings]) => {
        if (!mounted) return;
        setDirectories(nextDirectories);
        setSeedLists(nextSeedLists);
        setTotals(nextTotals);
        setStatuses(nextStatuses);
        setMaxCredits(nextSettings.max_credits_per_run);
      })
      .catch((error) => {
        if (mounted) toast.error(String(error));
      });
    return () => {
      mounted = false;
    };
  }, [active, refreshKey]);

  useEffect(() => {
    if (!active) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void platform
      .listen<CrawlProgress>("lead-crawl-progress", (event) => {
        setProgress(event.payload.finished ? null : event.payload);
      })
      .then((cleanup) => {
        if (cancelled) cleanup();
        else unlisten = cleanup;
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [active]);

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
      const summary = await exploreQueued(null, pagesPerSite, pdfsPerSite, maxCredits);
      return `${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
    });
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
      const summary = await exploreQueued(list.list_name, pagesPerSite, pdfsPerSite, maxCredits);
      return `${list.list_name}: ${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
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
          { value: "sites", label: "Siti in coda", count: totalSites },
        ]}
      />

      {busy && (
        <div className="px-5 pt-3">
          <Card className="gap-2 p-3" role="status">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <strong className="text-[13px] font-semibold">{busy}</strong>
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
                    entry.data_url ? (
                      <Button
                        type="button"
                        size="sm"
                        onClick={() => addContacts(entry)}
                        disabled={busy !== null}
                        aria-label={`Aggiungi contatti da ${entry.name}`}
                      >
                        Aggiungi contatti
                      </Button>
                    ) : (
                      <Badge variant="outline">Fonte per l'assistente</Badge>
                    )
                  }
                />
              ))
            )}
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
                <Button
                  type="button"
                  size="sm"
                  onClick={() => void readNewSites()}
                  disabled={busy !== null || pendingSites === 0}
                >
                  Leggi i siti in coda
                </Button>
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
                    action={
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        onClick={() => void findSites(list)}
                        disabled={busy !== null}
                      >
                        Trova i siti
                      </Button>
                    }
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
