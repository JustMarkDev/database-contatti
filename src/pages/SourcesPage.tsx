import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import {
  addSeedUrls,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  setContextdevSettings,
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
import type {
  ContextDevSettings,
  CrawlProgress,
  LeadDirectory,
  SeedListView,
  SourceTotals,
} from "../types";

const MANUAL_LIST = "Siti aggiunti";
const MAX_SITES_TO_FIND = 200;

type Props = {
  active: boolean;
  onNavigateSearch: () => void;
  databaseTotal: number;
};

function coverageLabel(entry: LeadDirectory) {
  return entry.regions?.length ? entry.regions.join(", ") : "Nazionale";
}

function SourceRow({
  title,
  type,
  description,
  coverage,
  status,
  action,
}: {
  title: string;
  type?: { label: string; free?: boolean };
  description: string;
  coverage: string;
  status: string;
  action: ReactNode;
}) {
  return (
    <div className="grid gap-3 border-b border-border-soft px-4 py-3 last:border-b-0 md:grid-cols-[minmax(0,1fr)_130px_170px_auto] md:items-center">
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <strong className="text-[13px] font-semibold">{title}</strong>
          {type && <Badge variant={type.free ? "default" : "outline"}>{type.label}</Badge>}
        </div>
        <p className="mt-0.5 max-w-[70ch] text-xs leading-snug text-muted-foreground">
          {description}
        </p>
      </div>
      <span className="text-xs text-muted-foreground">{coverage}</span>
      <span className="text-xs text-faint">{status}</span>
      <div className="flex justify-start md:justify-end">{action}</div>
    </div>
  );
}

function SectionCard({
  title,
  note,
  children,
}: {
  title: string;
  note?: string;
  children: ReactNode;
}) {
  return (
    <Card className="overflow-hidden py-0">
      <div className="flex flex-wrap items-baseline justify-between gap-2 border-b border-border-soft px-4 py-3">
        <h2 className="m-0 text-[13px] font-semibold">{title}</h2>
        {note && <span className="text-[11px] text-faint">{note}</span>}
      </div>
      {children}
    </Card>
  );
}

export function SourcesPage({ active, onNavigateSearch, databaseTotal }: Props) {
  const [directories, setDirectories] = useState<LeadDirectory[] | null>(null);
  const [seedLists, setSeedLists] = useState<SeedListView[]>([]);
  const [totals, setTotals] = useState<SourceTotals | null>(null);
  const [settings, setSettings] = useState<ContextDevSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState<string | null>(null);
  const [progress, setProgress] = useState<CrawlProgress | null>(null);
  const [urlDraft, setUrlDraft] = useState("");
  const [urlFormOpen, setUrlFormOpen] = useState(false);
  const [sourceQuery, setSourceQuery] = useState("");
  const [sourceCategory, setSourceCategory] = useState("");
  const [showAllQueued, setShowAllQueued] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  const urlInputRef = useRef<HTMLInputElement | null>(null);

  const refresh = useCallback(() => setRefreshKey((value) => value + 1), []);

  useEffect(() => {
    if (!active) return;
    let mounted = true;
    setLoading(true);
    void Promise.all([
      listLeadDirectories(),
      listSeedLists(),
      getSourceTotals(),
      getContextdevSettings(),
    ])
      .then(([nextDirectories, nextSeedLists, nextTotals, nextSettings]) => {
        if (!mounted) return;
        setDirectories(nextDirectories);
        setSeedLists(nextSeedLists);
        setTotals(nextTotals);
        setSettings(nextSettings);
      })
      .catch((error) => {
        if (mounted) toast.error(String(error));
      })
      .finally(() => {
        if (mounted) setLoading(false);
      });
    return () => {
      mounted = false;
    };
  }, [active, refreshKey]);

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
  const seedByName = new Map(seedLists.map((row) => [row.list_name, row]));
  const manual = seedLists.find((row) => row.list_name === MANUAL_LIST);
  const catalogNames = new Set(explorable.map((entry) => entry.name));
  const queuedSeedLists = seedLists
    .filter((row) => row.list_name !== MANUAL_LIST && !catalogNames.has(row.list_name))
    .sort((left, right) => right.total - left.total);
  const visibleQueued = showAllQueued ? queuedSeedLists : queuedSeedLists.slice(0, 8);
  const totalSites = totals?.sites ?? 0;
  const pendingSites = totals?.pending ?? 0;
  const totalLeads = totals?.leads ?? 0;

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
      title: `Esplorare ${entry.name}?`,
      description:
        "L'app leggerà le pagine pubbliche dell'elenco e aggiungerà i siti trovati a quelli da leggere. Usa context.dev.",
      actionLabel: "Esplora",
    });
    if (!confirmed) return;
    void perform(`Esploro ${entry.name}`, async () => {
      const summary = await exploreDirectory({ sourceId: entry.id });
      return `${entry.name}: ${summary.page_count.toLocaleString("it-IT")} pagine lette, ${summary.lead_count.toLocaleString("it-IT")} indirizzi`;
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
    const { pagesPerSite, schoolPdfs } = loadExplorePrefs();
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
        maxPdfs: schoolPdfs,
        maxCredits: settings?.max_credits_per_run ?? 0,
      });
      return `${summary.lead_count.toLocaleString("it-IT")} indirizzi, ${summary.page_count.toLocaleString("it-IT")} pagine lette`;
    });
  }

  async function readSeedList(list: SeedListView) {
    if (!list.pending) return;
    const { pagesPerSite, schoolPdfs } = loadExplorePrefs();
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
        maxPdfs: schoolPdfs,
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
      setUrlFormOpen(false);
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

  return (
    <section className="content-island" aria-label="Fonti">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Fonti</h1>
            <p className="topbar-description">
              Elenchi, siti e canali che l'assistente può usare. Le fonti nuove aggiunte al codice
              compaiono qui automaticamente.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button
              type="button"
              variant="outline"
              onClick={() => {
                setUrlFormOpen((value) => !value);
                window.setTimeout(() => urlInputRef.current?.focus(), 0);
              }}
            >
              <Icon name="plus" size={16} className="size-4" />
              Aggiungi fonte
            </Button>
          </div>
        </header>
      </div>

      <div className="flex flex-wrap items-center gap-x-5 gap-y-1 px-5 pb-3 text-xs text-muted-foreground">
        <span>
          <strong className="font-semibold text-foreground">{importable.length}</strong> importabili
        </span>
        <span>
          <strong className="font-semibold text-foreground">{explorable.length}</strong> da
          esplorare
        </span>
        <span>
          <strong className="font-semibold text-foreground">
            {totalSites.toLocaleString("it-IT")}
          </strong>{" "}
          siti distinti
        </span>
        <span>
          <strong className="font-semibold text-foreground">
            {totalLeads.toLocaleString("it-IT")}
          </strong>{" "}
          lead in area di prova
        </span>
        <span>
          <strong className="font-semibold text-foreground">
            {databaseTotal.toLocaleString("it-IT")}
          </strong>{" "}
          contatti in archivio
        </span>
        <span className="ml-auto">3 canali di scoperta</span>
      </div>

      <div className="px-5 pb-3">
        <p className="m-0 rounded-lg border border-border-soft bg-surface p-3 text-xs leading-relaxed text-muted-foreground">
          <strong className="font-semibold text-foreground">
            Fonti, coda e archivio sono tre cose diverse.
          </strong>{" "}
          Le fonti dicono dove cercare, i siti sono i domini in coda di lettura, i contatti sono
          quelli già importati ({databaseTotal.toLocaleString("it-IT")}). Un elenco può risultare
          «Mai letto» anche se i suoi contatti sono già in archivio: lo stato qui riguarda la
          ricerca, non l'importazione.
        </p>
      </div>

      <div className="flex flex-wrap items-center gap-2 px-5 pb-3">
        <div className="search-field">
          <Icon name="search" size={16} className="search-field-icon" />
          <Input
            className="pl-9"
            value={sourceQuery}
            onChange={(event) => setSourceQuery(event.currentTarget.value)}
            placeholder="Cerca una fonte per nome, ente o categoria…"
            aria-label="Cerca una fonte"
          />
        </div>
        <select
          className="h-8 rounded-lg border border-input bg-field px-2 text-xs text-foreground outline-none focus-visible:border-ring"
          value={sourceCategory}
          onChange={(event) => setSourceCategory(event.currentTarget.value)}
          aria-label="Categoria della fonte"
        >
          <option value="">Tutte le categorie</option>
          {categories.map((category) => (
            <option key={category} value={category}>
              {category}
            </option>
          ))}
        </select>
        <span className="text-xs text-faint">
          {filteredExplorable.length.toLocaleString("it-IT")} da esplorare
        </span>
      </div>

      {urlFormOpen && (
        <div className="px-5 pb-4">
          <Card className="gap-2 p-3">
            <div className="flex flex-wrap items-center gap-2">
              <Input
                ref={urlInputRef}
                value={urlDraft}
                onChange={(event) => setUrlDraft(event.currentTarget.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter") void addUrl();
                }}
                placeholder="Incolla un sito o una pagina elenco (https://…)"
                aria-label="URL della nuova fonte"
                className="min-w-[240px] flex-1"
              />
              <Button type="button" onClick={() => void addUrl()} disabled={busy !== null}>
                Aggiungi URL
              </Button>
              <Button type="button" variant="ghost" onClick={() => setUrlFormOpen(false)}>
                Annulla
              </Button>
            </div>
            <p className="m-0 text-[11px] text-faint">
              Il sito entra nei siti da leggere. Puoi leggerlo da qui o dalla pagina Cerca lead.
            </p>
          </Card>
        </div>
      )}

      {busy && (
        <div className="px-5 pb-4">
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

      <div className="flex flex-col gap-4 px-5 pb-5">
        {loading && !directories ? (
          <p className="py-8 text-center text-sm text-muted-foreground">Caricamento fonti…</p>
        ) : (
          <>
            <SectionCard title="Elenchi importabili" note="dati strutturati, import senza crediti">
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
                    coverage={coverageLabel(entry)}
                    status="Import diretto"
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

            <SectionCard
              title="Catalogo elenchi pubblici"
              note="fonti disponibili, non la coda di lettura"
            >
              {filteredExplorable.length === 0 ? (
                <p className="px-4 py-4 text-xs text-muted-foreground">
                  Nessuna fonte corrisponde alla ricerca.
                </p>
              ) : (
                filteredExplorable.map((entry) => {
                  const seed = seedByName.get(entry.name);
                  const status = seed
                    ? seed.without_site > 0
                      ? `${seed.crawled.toLocaleString("it-IT")} letti · ${seed.without_site.toLocaleString("it-IT")} senza sito`
                      : `${seed.crawled.toLocaleString("it-IT")} letti · ${seed.pending.toLocaleString("it-IT")} da leggere`
                    : "Mai letto";
                  return (
                    <SourceRow
                      key={entry.id}
                      title={entry.name}
                      type={{ label: "Elenco" }}
                      description={entry.note}
                      coverage={coverageLabel(entry)}
                      status={status}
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
                            variant="ghost"
                            size="sm"
                            onClick={() => void exploreSource(entry)}
                            disabled={busy !== null}
                          >
                            {seed ? "Aggiorna" : "Esplora"}
                          </Button>
                        </div>
                      }
                    />
                  );
                })
              )}
            </SectionCard>

            <SectionCard
              title="Liste già in coda"
              note="seed da importazioni o ricerche precedenti"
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
                      type={{ label: "Coda" }}
                      description="Siti già noti, in attesa di essere letti."
                      coverage="—"
                      status={`${list.total.toLocaleString("it-IT")} siti · ${list.pending.toLocaleString("it-IT")} da leggere${
                        list.failed
                          ? ` · ${list.failed.toLocaleString("it-IT")} non raggiungibili`
                          : ""
                      }${list.to_verify ? ` · ${list.to_verify.toLocaleString("it-IT")} da verificare` : ""}`}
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

            <SectionCard title="Siti da leggere" note="domini unici, non contatti">
              <SourceRow
                title="Siti in coda"
                type={{ label: "Siti" }}
                description="Domini unici già noti, in attesa di lettura. Non sono i contatti in archivio."
                coverage="Tutta Italia"
                status={`${totalSites.toLocaleString("it-IT")} noti · ${pendingSites.toLocaleString("it-IT")} da leggere`}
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
              />
              <SourceRow
                title="URL incollati"
                type={{ label: "Siti" }}
                description="Siti aggiunti a mano, fuori dagli elenchi."
                coverage="—"
                status={`${(manual?.total ?? 0).toLocaleString("it-IT")} URL`}
                action={
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() => {
                      setUrlFormOpen(true);
                      window.setTimeout(() => urlInputRef.current?.focus(), 0);
                    }}
                    disabled={busy !== null}
                  >
                    Aggiungi URL
                  </Button>
                }
              />
              <div className="flex items-center justify-between gap-3 px-4 py-3 text-xs text-muted-foreground">
                <span>Vuoi vedere i lead già trovati?</span>
                <Button type="button" variant="ghost" size="sm" onClick={onNavigateSearch}>
                  Apri Cerca lead
                </Button>
              </div>
            </SectionCard>

            <SectionCard title="Canali di scoperta" note="come trovare siti nuovi">
              <SourceRow
                title="Ricerca web"
                type={{ label: "Canale" }}
                description="Una ricerca per provincia della regione scelta, più la ricerca libera."
                coverage="Italia"
                status="Sempre attivo"
                action={<Badge variant="default">Attivo</Badge>}
              />
              <SourceRow
                title="Google Maps"
                type={{ label: "Canale" }}
                description="Accetta una scheda solo se nome e comune coincidono."
                coverage="Italia"
                status={settings?.maps_enabled ? "Attivo" : "Spento"}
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
              <SourceRow
                title="Link in uscita"
                type={{ label: "Canale" }}
                description="Dai siti già letti: una diocesi elenca le parrocchie, un comune le associazioni."
                coverage="Da siti noti"
                status="Sempre attivo"
                action={<Badge variant="default">Attivo</Badge>}
              />
            </SectionCard>

            <p className="rounded-lg border border-border-soft bg-surface p-3 text-xs leading-relaxed text-muted-foreground">
              <strong className="font-semibold text-foreground">
                Come funziona con le nuove fonti.
              </strong>{" "}
              Aggiungendo un elenco al codice, compare qui nella sezione giusta. L'assistente lo usa
              solo quando è pertinente alla ricerca: non servono nuovi pulsanti in Cerca lead.
            </p>
          </>
        )}
      </div>
    </section>
  );
}
