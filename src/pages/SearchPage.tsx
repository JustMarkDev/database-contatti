import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  cancelLeadCrawl,
  discoverByMaps,
  discoverBySearch,
  exploreDirectory,
  exploreSeeds,
  exportSearchLeadsTxt,
  getContextdevSettings,
  getLeadFilterOptions,
  listLeadDirectories,
  listSearchLeads,
  listSearchRuns,
  listSeedLists,
  listSubcategoryCoverage,
  planLeadRequest,
  promoteSearchLeads,
} from "../api/search";
import { Button } from "../components/ui/button";
import { Input } from "../components/ui/input";
import { Badge } from "../components/ui/badge";
import { Card } from "../components/ui/card";
import { Progress } from "../components/ui/progress";
import { Icon } from "../components/Icon";
import { MultiFilter } from "../components/MultiFilter";
import { SingleSelect } from "../components/SingleSelect";
import { DetailsSheet, type DetailSection } from "../components/ContactDetailsSheet";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { toast } from "../components/ui/toast";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../components/ui/table";
import { loadExplorePrefs } from "../features/explorePrefs";
import { platform } from "../platform";
import { cn } from "../lib/utils";
import { SourcesPage } from "./SourcesPage";
import type {
  ContextDevSettings,
  CrawlProgress,
  FieldFilter,
  LeadFilterOptions,
  LeadFilters,
  LeadDirectory,
  LeadPlan,
  SearchLeadView,
  SearchRunView,
  SeedListView,
  SubcategoryCoverage,
} from "../types";

const PAGE_SIZE = 100;
const MAX_SITES_PER_RUN = 500;
const REGIONI = [
  "Abruzzo",
  "Basilicata",
  "Calabria",
  "Campania",
  "Emilia Romagna",
  "Friuli Venezia Giulia",
  "Lazio",
  "Liguria",
  "Lombardia",
  "Marche",
  "Molise",
  "Piemonte",
  "Puglia",
  "Sardegna",
  "Sicilia",
  "Toscana",
  "Trentino Alto Adige",
  "Umbria",
  "Valle d'Aosta",
  "Veneto",
];

export const LEAD_COLUMNS = [
  "email",
  "ente",
  "categoria",
  "sottocategoria",
  "comune",
  "provincia",
  "regione",
  "pec",
  "fonti",
  "stato",
] as const;

const emptyField = (): FieldFilter => ({ include: [], exclude: [] });
export const emptyLeadFilters = (): LeadFilters => ({
  query: "",
  kind: emptyField(),
  run: emptyField(),
  category: emptyField(),
  subcategory: emptyField(),
  regione: emptyField(),
  provincia: emptyField(),
  method: emptyField(),
  pec: emptyField(),
  stato: emptyField(),
});
const emptyOptions = (): LeadFilterOptions => ({
  run: [],
  category: [],
  subcategory: [],
  regione: [],
  provincia: [],
  method: [],
  pec: [],
  stato: [],
});

export function formatMethod(method: string | null | undefined): string {
  if (!method) return "—";
  const [base, ...extra] = method.split("+");
  const label =
    {
      open_data: "Dati aperti",
      contextdev: "Sito web (context.dev)",
      sito: "Sito web",
      tinyfish: "Sito (TinyFish)",
      archivio: "Archivio web",
      commoncrawl: "Common Crawl",
      elenco: "Elenco",
    }[base] ?? base;
  return extra.includes("ia") ? `${label} + IA` : label;
}

const STATO_LABELS: Record<string, string> = {
  nuovo: "Nuovo",
  completa: "Completa il contatto",
  nel_database: "Già nel database",
};
const formatStato = (value: string) => STATO_LABELS[value] ?? value;
const yesNo = (value: boolean) => (value ? "Sì" : "No");

function leadSections(lead: SearchLeadView): DetailSection[] {
  return [
    [
      "Email",
      [
        ["Chiave confronto", lead.email_comparison_key],
        ["PEC", yesNo(lead.is_pec)],
        ["Stato", formatStato(lead.stato)],
      ],
    ],
    [
      "Ente e persona",
      [
        ["Organizzazione", lead.organization],
        ["Ufficio o gruppo", lead.department],
        ["Persona", lead.person_name],
        ["Ruolo", lead.role],
        ["Codice ufficiale", lead.official_code],
        ["Sito web", lead.website],
      ],
    ],
    [
      "Classificazione",
      [
        ["Categoria", lead.category],
        ["Sottocategoria", lead.subcategory],
      ],
    ],
    [
      "Località",
      [
        ["Indirizzo", lead.address],
        ["CAP", lead.postal_code],
        ["Comune", lead.comune],
        ["Provincia", lead.provincia],
        ["Regione", lead.regione],
        ["Macroarea", lead.macroarea],
        ["Paese", lead.paese],
      ],
    ],
    [
      "Fonte",
      [
        ["Ricerca", lead.run_label],
        ["Metodo", formatMethod(lead.method)],
        ["Pagina", lead.source_url],
        ["Trovato il", lead.retrieved_at],
        ["Ricerche che lo contengono", lead.source_count],
      ],
    ],
  ];
}

type Target = { category: string; subcategory: string };

type RunTotals = { lead_count: number; page_count: number };

type ChatEntry =
  | { id: number; kind: "bot"; text: string }
  | { id: number; kind: "user"; text: string }
  | {
      id: number;
      kind: "plan";
      plan: LeadPlan;
      query: string;
      knownSites: number;
      pending: number;
      sourceNames: string[];
      seedListNames: string[];
    }
  | {
      id: number;
      kind: "result";
      found: number;
      pages: number;
      cancelled: boolean;
    }
  | { id: number; kind: "error"; text: string };

type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;
type ChatEntryInput = DistributiveOmit<ChatEntry, "id">;

const addTotals = (total: RunTotals, part: RunTotals | null): RunTotals => ({
  lead_count: total.lead_count + (part?.lead_count ?? 0),
  page_count: total.page_count + (part?.page_count ?? 0),
});

function emptyPlan(): LeadPlan {
  return {
    category: null,
    subcategory: null,
    regione: null,
    source_ids: [],
    web_query: "",
  };
}

function isFieldActive(field: FieldFilter) {
  return field.include.length > 0 || field.exclude.length > 0;
}

function activeFilterCount(filters: LeadFilters) {
  return [
    filters.kind,
    filters.run,
    filters.category,
    filters.subcategory,
    filters.regione,
    filters.provincia,
    filters.method,
    filters.pec,
    filters.stato,
  ].filter(isFieldActive).length;
}

function ChatBubble({
  entry,
  activePlanId,
  confirming,
  onConfirm,
  onManual,
  onAdd,
  promoting,
}: {
  entry: ChatEntry;
  activePlanId: number | null;
  confirming: boolean;
  onConfirm: (entry: ChatEntry) => void;
  onManual: () => void;
  onAdd: () => void;
  promoting: boolean;
}) {
  if (entry.kind === "user") {
    return (
      <div className="search-chat-bubble user">
        <p>{entry.text}</p>
      </div>
    );
  }
  if (entry.kind === "bot") {
    return (
      <div className="search-chat-bubble bot">
        <p>{entry.text}</p>
      </div>
    );
  }
  if (entry.kind === "error") {
    return (
      <div className="search-chat-bubble bot search-chat-error">
        <p>{entry.text}</p>
      </div>
    );
  }
  if (entry.kind === "plan") {
    const target = [entry.plan.subcategory, entry.plan.regione || "tutta Italia"].join(" · ");
    const source =
      entry.knownSites > 0
        ? `${entry.knownSites.toLocaleString("it-IT")} siti già noti`
        : "ricerca web";
    const extra = entry.sourceNames.length
      ? ` + ${entry.sourceNames.length} ${entry.sourceNames.length === 1 ? "elenco" : "elenchi"}`
      : "";
    return (
      <div className="search-chat-bubble bot">
        <p>
          {entry.knownSites > 0 ? (
            <>
              Per «{entry.query}» ho{" "}
              <strong>{entry.knownSites.toLocaleString("it-IT")} siti già noti</strong>. Leggo prima
              quelli.
            </>
          ) : (
            <>
              Per «{entry.query}» non ho ancora siti o elenchi salvati in questa zona. Parto dalla
              ricerca web e leggo i risultati. Non invento indirizzi.
            </>
          )}
        </p>
        <div className="search-chat-plan">
          <div>
            <span>Cosa cerco</span>
            <b>{target}</b>
          </div>
          <div>
            <span>Fonte</span>
            <b>
              {source}
              {extra}
            </b>
          </div>
          <div>
            <span>Cosa faccio</span>
            <b>leggo, estraggo, controllo</b>
          </div>
        </div>
        {entry.sourceNames.length > 0 && (
          <p className="search-chat-sources">Elenchi: {entry.sourceNames.join(", ")}</p>
        )}
        {entry.seedListNames.length > 0 && (
          <p className="search-chat-sources">Siti in coda: {entry.seedListNames.join(", ")}</p>
        )}
        {confirming && activePlanId === entry.id && (
          <div className="search-chat-actions">
            <Button type="button" size="sm" onClick={() => onConfirm(entry)} disabled={promoting}>
              <Icon name="sparkle" size={16} className="size-4" />
              Sì, procedi
            </Button>
            <Button type="button" size="sm" variant="ghost" onClick={onManual}>
              Modifica
            </Button>
          </div>
        )}
      </div>
    );
  }
  return (
    <div
      className={cn(
        "search-chat-bubble bot search-chat-result",
        entry.found === 0 && "search-chat-empty",
      )}
    >
      {entry.found > 0 ? (
        <>
          <strong className="search-chat-result-title">
            {entry.found.toLocaleString("it-IT")} indirizzi nuovi
          </strong>
          <p className="search-chat-meta">
            {entry.pages.toLocaleString("it-IT")} pagine lette. Li trovi nella tabella.
            {entry.cancelled
              ? " Esplorazione fermata: i contatti trovati finora sono salvati."
              : ""}
          </p>
          <Button type="button" size="sm" onClick={onAdd} disabled={promoting}>
            {promoting
              ? "Aggiungo…"
              : `Aggiungi ${entry.found.toLocaleString("it-IT")} al database`}
          </Button>
        </>
      ) : (
        <>
          <strong className="search-chat-result-title">
            {entry.cancelled ? "Esplorazione fermata." : "Non ho trovato nuovi indirizzi."}
          </strong>
          <p className="search-chat-meta">
            {entry.cancelled
              ? "I contatti trovati finora sono salvati."
              : "Ho letto i siti disponibili e non ho trovato email verificabili. Non voglio inventarle."}
          </p>
          <div className="search-chat-actions">
            <Button type="button" size="sm" variant="outline" onClick={onManual}>
              Cambia zona o tipo
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

type Props = {
  active: boolean;
  databaseTotal: number;
  onContactsChanged: () => void;
  onOpenContacts?: () => void;
};

export function SearchPage({ active, databaseTotal, onContactsChanged, onOpenContacts }: Props) {
  const [filters, setFilters] = useState<LeadFilters>(emptyLeadFilters);
  const [searchText, setSearchText] = useState("");
  const [options, setOptions] = useState<LeadFilterOptions>(emptyOptions);
  const [runs, setRuns] = useState<SearchRunView[]>([]);
  const [leads, setLeads] = useState<SearchLeadView[]>([]);
  const [total, setTotal] = useState(0);
  const [offset, setOffset] = useState(0);
  const [loading, setLoading] = useState(false);
  const [hasLoaded, setHasLoaded] = useState(false);
  const [selected, setSelected] = useState<SearchLeadView | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  const [promoting, setPromoting] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [progress, setProgress] = useState<CrawlProgress | null>(null);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [view, setView] = useState<"search" | "sources">("search");

  const [chatInput, setChatInput] = useState("");
  const [chatEntries, setChatEntries] = useState<ChatEntry[]>([]);
  const [phase, setPhase] = useState<"idle" | "confirm" | "running" | "done">("idle");
  const [activePlanId, setActivePlanId] = useState<number | null>(null);
  const [manualOpen, setManualOpen] = useState(false);
  const [target, setTarget] = useState<Target | null>(null);
  const [regione, setRegione] = useState("");

  const [directories, setDirectories] = useState<LeadDirectory[]>([]);
  const [seedLists, setSeedLists] = useState<SeedListView[]>([]);
  const [coverage, setCoverage] = useState<SubcategoryCoverage[]>([]);
  const [settings, setSettings] = useState<ContextDevSettings | null>(null);

  const generation = useRef(0);
  const mounted = useRef(true);
  const searchTimer = useRef<number | null>(null);
  const chatRef = useRef<HTMLDivElement | null>(null);
  const entryId = useRef(0);
  const stopped = useRef(false);
  const runRef = useRef(0);

  const refresh = useCallback(() => setRefreshKey((value) => value + 1), []);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      generation.current += 1;
      if (searchTimer.current) window.clearTimeout(searchTimer.current);
    };
  }, []);

  useEffect(() => {
    if (!active) return;
    let unlisten: (() => void) | undefined;
    void platform
      .listen<CrawlProgress>("lead-crawl-progress", (event) => {
        if (!mounted.current) return;
        setProgress(event.payload.finished ? null : event.payload);
        if (event.payload.finished) refresh();
      })
      .then((cleanup) => {
        unlisten = cleanup;
      });
    return () => unlisten?.();
  }, [active, refresh]);

  useEffect(() => {
    if (!active) return;
    const report = (error: unknown) => {
      if (mounted.current) toast.error(String(error));
    };
    void Promise.all([
      listLeadDirectories(),
      listSeedLists(),
      listSubcategoryCoverage(null),
      getContextdevSettings(),
      listSearchRuns(),
    ])
      .then(([nextDirectories, nextSeedLists, nextCoverage, nextSettings, nextRuns]) => {
        if (!mounted.current) return;
        setDirectories(nextDirectories);
        setSeedLists(nextSeedLists);
        setCoverage(nextCoverage);
        setSettings(nextSettings);
        setRuns(nextRuns);
      })
      .catch(report);
    void getLeadFilterOptions([])
      .then((value) => mounted.current && setOptions(value))
      .catch(report);
  }, [active, refreshKey]);

  useEffect(() => {
    if (chatEntries.length > 0) return;
    setChatEntries([
      {
        id: ++entryId.current,
        kind: "bot",
        text: "Ciao. Dimmi che tipo di enti cerchi e dove. Posso usare gli elenchi e i siti che conosco, oppure cercare sul web se non ne ho.",
      },
    ]);
  }, [chatEntries.length]);

  useEffect(() => {
    if (!active) return;
    const current = ++generation.current;
    setLoading(true);
    void listSearchLeads(filters, offset)
      .then((page) => {
        if (!mounted.current || current !== generation.current) return;
        setLeads(page.leads);
        setTotal(page.total);
        setHasLoaded(true);
      })
      .catch((error) => {
        if (mounted.current && current === generation.current) toast.error(String(error));
      })
      .finally(() => {
        if (mounted.current && current === generation.current) setLoading(false);
      });
  }, [active, filters, offset, refreshKey]);

  useEffect(() => {
    const chat = chatRef.current;
    if (chat) chat.scrollTop = chat.scrollHeight;
  }, [chatEntries.length, busy, progress]);

  async function refreshCoverage(region: string | null) {
    const rows = await listSubcategoryCoverage(region).catch(() => null);
    if (rows) setCoverage(rows);
    return rows ?? coverage;
  }

  function matchingSeedLists(
    category: string | null | undefined,
    subcategory: string | null | undefined,
  ) {
    if (!category || !subcategory) return [];
    return seedLists
      .filter(
        (list) =>
          list.list_name.startsWith("Base:") &&
          list.category === category &&
          list.subcategory === subcategory,
      )
      .map((list) => `${list.list_name} · ${list.total.toLocaleString("it-IT")} siti`);
  }

  function push(entry: ChatEntryInput) {
    const next = { ...entry, id: ++entryId.current } as ChatEntry;
    setChatEntries((previous) => [...previous, next]);
    return next;
  }

  async function planFor(query: string) {
    const trimmed = query.trim();
    if (!trimmed || busy !== null) {
      if (!trimmed) toast.error("Scrivi cosa vuoi trovare.");
      return;
    }
    setPhase("idle");
    setActivePlanId(null);
    push({ kind: "user", text: trimmed });
    setChatInput("");
    setBusy("Capisco la richiesta");
    try {
      const plan = await planLeadRequest(trimmed);
      if (!plan.category || !plan.subcategory) {
        push({
          kind: "error",
          text: "Non ho capito che tipo di ente cerchi. Sceglilo qui sotto, oppure scrivilo in modo più semplice.",
        });
        setManualOpen(true);
        return;
      }
      const rows = await listSubcategoryCoverage(plan.regione).catch(() => coverage);
      const current = rows.find(
        (row) => row.category === plan.category && row.subcategory === plan.subcategory,
      );
      const sourceNames = plan.source_ids
        .map((id) => directories.find((entry) => entry.id === id)?.name)
        .filter((name): name is string => Boolean(name));
      const seedListNames = matchingSeedLists(plan.category, plan.subcategory);
      const entry = push({
        kind: "plan",
        plan,
        query: trimmed,
        knownSites: current?.sites ?? 0,
        pending: current?.pending ?? 0,
        sourceNames,
        seedListNames,
      });
      setActivePlanId(entry.id);
      setPhase("confirm");
    } catch (error) {
      push({ kind: "error", text: String(error) });
      toast.error(String(error));
    } finally {
      setBusy(null);
    }
  }

  async function readAllSites(plan: LeadPlan): Promise<RunTotals> {
    if (!plan.category || !plan.subcategory) return { lead_count: 0, page_count: 0 };
    const { pagesPerSite, schoolPdfs } = loadExplorePrefs();
    const perSite = 1 + pagesPerSite + (plan.category === "Istruzione" ? schoolPdfs : 0);
    const cap = settings?.max_credits_per_run ?? 0;
    const limit =
      cap > 0
        ? Math.min(MAX_SITES_PER_RUN, Math.max(1, Math.floor(cap / perSite)))
        : MAX_SITES_PER_RUN;
    let totals: RunTotals = { lead_count: 0, page_count: 0 };
    let left = Number.POSITIVE_INFINITY;
    for (let index = 0; index < 50 && !stopped.current; index += 1) {
      let part: RunTotals | null = null;
      try {
        part = await exploreSeeds({
          listName: null,
          category: plan.category,
          subcategory: plan.subcategory,
          regione: plan.regione || null,
          limit,
          maxPages: pagesPerSite,
          maxPdfs: schoolPdfs,
          maxCredits: cap,
        });
      } catch (error) {
        if (String(error).includes("Nessun sito")) return totals;
        throw error;
      }
      totals = addTotals(totals, part);
      const rows = await listSubcategoryCoverage(plan.regione || null).catch(() => null);
      if (!rows) break;
      const now =
        rows.find((row) => row.category === plan.category && row.subcategory === plan.subcategory)
          ?.pending ?? 0;
      if (now === 0 || now >= left) break;
      left = now;
    }
    return totals;
  }

  async function explorePlanSources(plan: LeadPlan) {
    let leads = 0;
    let pages = 0;
    for (const sourceId of plan.source_ids) {
      if (stopped.current) break;
      try {
        const summary = await exploreDirectory({ sourceId });
        leads += summary.lead_count;
        pages += summary.page_count;
      } catch (error) {
        push({ kind: "error", text: String(error) });
      }
    }
    return { lead_count: leads, page_count: pages };
  }

  async function discoverWeb(plan: LeadPlan) {
    if (!plan.category || !plan.subcategory) return;
    const scope = {
      category: plan.category,
      subcategory: plan.subcategory,
      regione: plan.regione || null,
      maxCredits: settings?.max_credits_per_run ?? 0,
    };
    try {
      await discoverBySearch({
        ...scope,
        ...(plan.web_query.trim() ? { query: plan.web_query.trim() } : {}),
      });
    } catch (error) {
      push({ kind: "error", text: `Ricerca web: ${String(error)}` });
    }
    if (settings?.maps_enabled && !stopped.current) {
      try {
        await discoverByMaps(scope);
      } catch (error) {
        push({ kind: "error", text: `Google Maps: ${String(error)}` });
      }
    }
  }

  async function runPlan(plan: LeadPlan, query: string) {
    setBusy("Cerco i contatti");
    setPhase("running");
    setActivePlanId(null);
    stopped.current = false;
    runRef.current += 1;
    let totals: RunTotals = { lead_count: 0, page_count: 0 };
    let extra: RunTotals = { lead_count: 0, page_count: 0 };
    try {
      totals = await readAllSites(plan);
      if (!stopped.current && totals.lead_count === 0 && plan.source_ids.length > 0) {
        extra = await explorePlanSources(plan);
        if (!stopped.current) {
          totals = addTotals(totals, await readAllSites(plan));
        }
      }
      if (!stopped.current && totals.lead_count + extra.lead_count === 0) {
        await discoverWeb(plan);
        if (!stopped.current) {
          totals = addTotals(totals, await readAllSites(plan));
        }
      }
      const found = totals.lead_count + extra.lead_count;
      const pages = totals.page_count + extra.page_count;
      push({
        kind: "result",
        found,
        pages,
        cancelled: stopped.current,
      });
      setPhase("done");
      refresh();
      if (found === 0) {
        toast.warning(`Nessun nuovo indirizzo per «${query}».`);
      } else {
        toast.success(`${found.toLocaleString("it-IT")} indirizzi nuovi trovati.`);
      }
    } catch (error) {
      push({ kind: "error", text: String(error) });
      toast.error(String(error));
      setPhase("idle");
    } finally {
      setBusy(null);
      setProgress(null);
    }
  }

  async function confirmPlan(entry: ChatEntry) {
    if (entry.kind !== "plan" || busy !== null) return;
    await runPlan(entry.plan, entry.query);
  }

  async function manualSearch() {
    if (!target) {
      toast.error("Scegli il tipo di ente.");
      setManualOpen(true);
      return;
    }
    if (busy !== null) return;
    const sourceIds = directories
      .filter(
        (entry) =>
          entry.category === target.category &&
          entry.subcategory === target.subcategory &&
          (!regione || !entry.regions || entry.regions.includes(regione)),
      )
      .map((entry) => entry.id);
    const plan: LeadPlan = {
      ...emptyPlan(),
      category: target.category,
      subcategory: target.subcategory,
      regione: regione || null,
      source_ids: sourceIds,
    };
    const rows = await refreshCoverage(plan.regione);
    const current = rows.find(
      (row) => row.category === plan.category && row.subcategory === plan.subcategory,
    );
    const sourceNames = sourceIds
      .map((id) => directories.find((entry) => entry.id === id)?.name)
      .filter((name): name is string => Boolean(name));
    const seedListNames = matchingSeedLists(target.category, target.subcategory);
    push({ kind: "user", text: `Cerco ${target.subcategory} in ${regione || "tutta Italia"}` });
    const entry = push({
      kind: "plan",
      plan,
      query: target.subcategory,
      knownSites: current?.sites ?? 0,
      pending: current?.pending ?? 0,
      sourceNames,
      seedListNames,
    });
    setActivePlanId(entry.id);
    setPhase("confirm");
    setChatInput("");
  }

  function stop() {
    stopped.current = true;
    void cancelLeadCrawl();
  }

  function onSearchChange(value: string) {
    setSearchText(value);
    if (searchTimer.current) window.clearTimeout(searchTimer.current);
    searchTimer.current = window.setTimeout(() => {
      setFilters((previous) => ({ ...previous, query: value }));
    }, 300);
  }

  async function addToDatabase() {
    const confirmed = await confirmDialog({
      title: "Aggiungere i lead al database?",
      description: `${total.toLocaleString("it-IT")} indirizzi filtrati entrano in Contatti (PEC comprese, segnate come PEC). Gli indirizzi in blacklist sono saltati. I lead trasferiti escono da questa lista.`,
      actionLabel: "Aggiungi al database",
    });
    if (!confirmed) return;
    setPromoting(true);
    try {
      const report = await promoteSearchLeads(filters);
      if (!mounted.current) return;
      const parts = [
        `${report.added.toLocaleString("it-IT")} nuovi`,
        `${report.updated.toLocaleString("it-IT")} aggiornati`,
      ];
      if (report.skipped_blacklist > 0) {
        parts.push(`${report.skipped_blacklist.toLocaleString("it-IT")} in blacklist`);
      }
      if (report.unverified > 0) {
        parts.push(`${report.unverified.toLocaleString("it-IT")} in attesa di verifica`);
      }
      toast.success(`Lead aggiunti al database: ${parts.join(", ")}`);
      onContactsChanged();
      refresh();
    } catch (caught) {
      toast.error(String(caught));
    } finally {
      if (mounted.current) setPromoting(false);
    }
  }

  async function exportEmails() {
    try {
      const path = await platform.saveFile({
        defaultPath: `lead-${new Date().toISOString().slice(0, 10)}.txt`,
        filters: [{ name: "Testo", extensions: ["txt"] }],
      });
      if (!path) return;
      const report = await exportSearchLeadsTxt(filters, path);
      toast.success(`${report.rows_written.toLocaleString("it-IT")} indirizzi esportati`);
    } catch (caught) {
      toast.error(String(caught));
    }
  }

  function openManual() {
    setManualOpen(true);
  }

  const runLabels = useMemo(() => new Map(runs.map((run) => [run.id, run.label])), [runs]);
  const confirming = phase === "confirm" && busy === null;
  const working = busy !== null;
  const activeFilters = activeFilterCount(filters);

  if (!active) return null;

  if (view === "sources") {
    return (
      <SourcesPage
        active={active}
        databaseTotal={databaseTotal}
        onBack={() => setView("search")}
        onOpenContacts={onOpenContacts}
      />
    );
  }

  return (
    <section className="content-island" aria-label="Cerca lead">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Cerca lead</h1>
            <p className="topbar-description">
              Scrivi cosa cerchi: l'assistente sceglie dove guardare e ti mostra solo i contatti
              nuovi. La tabella resta qui, con i filtri di sempre.
            </p>
          </div>
          <div className="header-metrics">
            <div aria-live="polite">
              <span>Lead filtrati</span>
              <strong>{total.toLocaleString("it-IT")}</strong>
            </div>
            <Button type="button" variant="outline" size="sm" onClick={() => setView("sources")}>
              <Icon name="folder" size={16} className="size-4" />
              Da dove cerco
            </Button>
            <Button
              onClick={() => void addToDatabase()}
              disabled={working || promoting || total === 0}
            >
              <Icon name="plus" size={16} className="size-4" />
              {promoting ? "Aggiunta…" : "Aggiungi al database"}
            </Button>
          </div>
        </header>
      </div>

      <div className="search-layout">
        <aside className="search-chat" aria-label="Assistente">
          <header className="search-chat-head">
            <div>
              <strong>Assistente</strong>
              <span>{phase === "running" ? "sto cercando" : "pronto"}</span>
            </div>
            <Badge variant={phase === "running" ? "warning" : "default"}>
              {phase === "running" ? "Al lavoro" : "Pronto"}
            </Badge>
          </header>
          <div className="search-chat-body" ref={chatRef} aria-live="polite">
            {chatEntries.map((entry) => (
              <ChatBubble
                key={entry.id}
                entry={entry}
                activePlanId={activePlanId}
                confirming={confirming}
                onConfirm={(value) => void confirmPlan(value)}
                onManual={openManual}
                onAdd={() => void addToDatabase()}
                promoting={promoting}
              />
            ))}
            {working && (
              <Card className="search-chat-progress" role="status">
                <div className="search-chat-progress-head">
                  <strong>{busy}</strong>
                  <Button
                    type="button"
                    variant="destructive"
                    size="icon-sm"
                    aria-label="Ferma esplorazione"
                    title="Ferma esplorazione"
                    onClick={stop}
                  >
                    <Icon name="stop" />
                  </Button>
                </div>
                <span>
                  {progress
                    ? `${progress.done} di ${progress.total} siti, ${progress.leads.toLocaleString("it-IT")} lead${progress.host ? ` · ${progress.host}` : ""}`
                    : "In corso…"}
                </span>
                {progress && (
                  <Progress
                    value={(progress.done / Math.max(1, progress.total)) * 100}
                    className="w-full"
                  />
                )}
              </Card>
            )}
          </div>
          <div className="search-chat-composer">
            <Input
              value={chatInput}
              onChange={(event) => setChatInput(event.currentTarget.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && !event.nativeEvent.isComposing) {
                  void planFor(chatInput);
                }
              }}
              placeholder="Per esempio: pro loco in Lombardia"
              aria-label="Messaggio per l'assistente"
              disabled={working}
            />
            <Button
              type="button"
              onClick={() => void planFor(chatInput)}
              disabled={working || !chatInput.trim()}
            >
              Invia
            </Button>
          </div>
          <details
            className="search-manual"
            open={manualOpen}
            onToggle={(event) => setManualOpen(event.currentTarget.open)}
          >
            <summary>Preferisci scegliere tipo e regione?</summary>
            <div className="search-manual-body">
              <SingleSelect
                label="Tipo di ente"
                placeholder="Scegli il tipo di ente…"
                searchPlaceholder="Cerca un tipo di ente…"
                value={target ? `${target.category}|${target.subcategory}` : ""}
                onChange={(value) => {
                  if (!value) {
                    setTarget(null);
                    return;
                  }
                  const [category, subcategory] = value.split("|");
                  setTarget({ category, subcategory });
                }}
                disabled={working}
                options={coverage.map((row) => ({
                  value: `${row.category}|${row.subcategory}`,
                  label: row.subcategory,
                  count: row.sites,
                  group: row.category,
                }))}
              />
              <SingleSelect
                label="Regione"
                placeholder="Tutta Italia"
                searchPlaceholder="Cerca una regione…"
                value={regione}
                onChange={setRegione}
                disabled={working}
                options={[
                  { value: "", label: "Tutta Italia" },
                  ...REGIONI.map((name) => ({ value: name, label: name })),
                ]}
              />
              <Button
                type="button"
                size="sm"
                onClick={() => void manualSearch()}
                disabled={working || !target}
              >
                Cerca
              </Button>
            </div>
          </details>
        </aside>

        <div className="search-results" aria-label="Lead trovati">
          <div className="search-results-head">
            <div>
              <h2>Lead trovati</h2>
              <span>
                {total.toLocaleString("it-IT")} in area di prova
                {leads.length ? ` · ${offset + 1}–${Math.min(offset + leads.length, total)}` : ""}
              </span>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!total || working}
              title="Esporta solo mail ordinarie: PEC e indirizzi in blacklist restano fuori"
              onClick={() => void exportEmails()}
            >
              <Icon name="download" size={16} className="size-4 text-faint" />
              Esporta email
            </Button>
          </div>
          <div className="search-results-tools">
            <div className="search-field" role="search">
              <Icon name="search" size={16} className="search-field-icon" />
              <Input
                className="pl-9"
                value={searchText}
                onChange={(event) => onSearchChange(event.currentTarget.value)}
                placeholder="Cerca email, ente, persona, ruolo, località…"
                aria-label="Cerca nei lead"
              />
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => setFiltersOpen((value) => !value)}
            >
              Filtri{activeFilters > 0 ? ` (${activeFilters})` : ""}
            </Button>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() => {
                setSearchText("");
                setFilters(emptyLeadFilters());
              }}
            >
              Azzera
            </Button>
          </div>
          <div className={cn("search-results-filters", filtersOpen && "open")}>
            <MultiFilter
              label="Ricerca"
              options={options.run}
              value={filters.run}
              onChange={(run) => setFilters({ ...filters, run })}
              formatValue={(value) => runLabels.get(value) ?? value}
            />
            <MultiFilter
              label="Categoria"
              options={options.category}
              value={filters.category}
              onChange={(category) => setFilters({ ...filters, category })}
            />
            <MultiFilter
              label="Sottocategoria"
              options={options.subcategory}
              value={filters.subcategory}
              onChange={(subcategory) => setFilters({ ...filters, subcategory })}
            />
            <MultiFilter
              label="Regione"
              options={options.regione}
              value={filters.regione}
              onChange={(regioneValue) => setFilters({ ...filters, regione: regioneValue })}
            />
            <MultiFilter
              label="Provincia"
              options={options.provincia}
              value={filters.provincia}
              onChange={(provincia) => setFilters({ ...filters, provincia })}
            />
            <MultiFilter
              label="Metodo"
              options={options.method}
              value={filters.method}
              onChange={(method) => setFilters({ ...filters, method })}
              formatValue={formatMethod}
            />
            <MultiFilter
              label="PEC"
              options={options.pec}
              value={filters.pec}
              onChange={(pec) => setFilters({ ...filters, pec })}
              formatValue={(value) => (value === "pec" ? "PEC" : "Mail ordinaria (standard)")}
            />
            <MultiFilter
              label="Stato"
              options={options.stato}
              value={filters.stato}
              onChange={(stato) => setFilters({ ...filters, stato })}
              formatValue={formatStato}
            />
          </div>
          <div className="search-results-table">
            <div className="contacts-table-shell">
              <div className="contacts-table-wrap">
                <Table className="contacts-table" aria-label="Lead">
                  <TableHeader>
                    <TableRow>
                      {LEAD_COLUMNS.map((column) => (
                        <TableHead key={column}>{column}</TableHead>
                      ))}
                      <TableHead className="col-actions">azioni</TableHead>
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {leads.map((lead) => (
                      <LeadRow key={lead.id} lead={lead} onOpen={setSelected} />
                    ))}
                  </TableBody>
                </Table>
              </div>
            </div>
            {loading && (
              <p className="table-status" role="status">
                Caricamento lead…
              </p>
            )}
            {hasLoaded && !loading && leads.length === 0 && (
              <p className="table-empty-state">
                Scrivi cosa cerchi all'assistente per vedere i lead.
              </p>
            )}
          </div>
          <div className="search-results-foot">
            <div>
              <strong>Lead in area di prova</strong>
              <span>
                {total
                  ? `${offset + 1}–${Math.min(offset + leads.length, total)} di ${total.toLocaleString("it-IT")}`
                  : "Nessun risultato"}
              </span>
            </div>
            <div className="actions-row">
              <Button
                variant="outline"
                size="sm"
                onClick={() => setOffset((value) => Math.max(0, value - PAGE_SIZE))}
                disabled={loading || offset === 0}
              >
                Precedente
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() => setOffset((value) => value + PAGE_SIZE)}
                disabled={loading || offset + leads.length >= total}
              >
                Successiva
              </Button>
            </div>
          </div>
        </div>
      </div>

      <DetailsSheet
        title={selected?.email ?? null}
        description={
          selected ? [selected.category, selected.subcategory].filter(Boolean).join(" / ") : ""
        }
        sections={selected ? leadSections(selected) : []}
        onClose={() => setSelected(null)}
      />
    </section>
  );
}

const LeadRow = memo(function LeadRow({
  lead,
  onOpen,
}: {
  lead: SearchLeadView;
  onOpen: (lead: SearchLeadView) => void;
}) {
  return (
    <TableRow>
      <TableCell className="cell-primary">{lead.email}</TableCell>
      <TableCell>
        {[lead.organization, lead.department].filter(Boolean).join(" · ") ||
          lead.person_name ||
          "—"}
      </TableCell>
      <TableCell>{lead.category ?? "—"}</TableCell>
      <TableCell>{lead.subcategory ?? "—"}</TableCell>
      <TableCell>{lead.comune ?? "—"}</TableCell>
      <TableCell>{lead.provincia ?? "—"}</TableCell>
      <TableCell>{lead.regione ?? "—"}</TableCell>
      <TableCell>{lead.is_pec ? <Badge>PEC</Badge> : "—"}</TableCell>
      <TableCell className="cell-num">{lead.source_count}</TableCell>
      <TableCell>
        <span className={lead.stato === "completa" ? "cell-accent" : undefined}>
          {formatStato(lead.stato)}
        </span>
      </TableCell>
      <TableCell className="col-actions">
        <div className="row-actions">
          <Button
            variant="ghost"
            size="icon-sm"
            aria-label="Dettagli"
            title="Dettagli"
            onClick={() => onOpen(lead)}
          >
            <Icon name="view" size={16} className="size-4" />
          </Button>
        </div>
      </TableCell>
    </TableRow>
  );
});
