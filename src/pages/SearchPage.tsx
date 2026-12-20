import { memo, useCallback, useEffect, useRef, useState } from "react";
import {
  cancelLeadCrawl,
  clearPausedSearch,
  discoverByMaps,
  discoverBySearch,
  exploreDirectory,
  exploreSeeds,
  exportSearchLeadsTxt,
  getContextdevSettings,
  getLeadFilterOptions,
  listLeadDirectories,
  listSearchLeads,
  listSeedLists,
  listSubcategoryCoverage,
  pauseSearch,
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
import { PageTabs } from "../components/PageTabs";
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
import { SourcesPage } from "./SourcesPage";
import { platform } from "../platform";
import { cn } from "../lib/utils";
import type {
  ContextDevSettings,
  CrawlProgress,
  FieldFilter,
  LeadFilterOptions,
  LeadFilters,
  LeadDirectory,
  LeadPlan,
  PausedSearch,
  PlanContext,
  SearchLeadView,
  SeedListView,
  SubcategoryCoverage,
} from "../types";

const PAGE_SIZE = 100;
const MAX_SITES_PER_RUN = 500;
const AI_LIMIT_STOP = "Ricerca fermata per limite OpenCode";
const RUN_STOPPED = "Ricerca fermata";

function throwIfAiStopped(summary: { errors?: string[] }) {
  const stop = summary.errors?.find((error) => error.startsWith(AI_LIMIT_STOP));
  if (stop) throw stop;
}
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

export const LEAD_COLUMNS = ["contatto", "categoria", "macroarea", "zona"] as const;

const emptyField = (): FieldFilter => ({ include: [], exclude: [] });
export const emptyLeadFilters = (): LeadFilters => ({
  query: "",
  kind: emptyField(),
  run: emptyField(),
  category: emptyField(),
  subcategory: emptyField(),
  regione: emptyField(),
  macroarea: emptyField(),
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
  macroarea: [],
  provincia: [],
  method: [],
  pec: [],
  stato: [],
});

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
      "Contatto",
      [
        ["Email", lead.email],
        ["PEC", yesNo(lead.is_pec)],
        ["Stato", formatStato(lead.stato)],
      ],
    ],
    [
      "Organizzazione",
      [
        ["Organizzazione", lead.organization],
        ["Ufficio o gruppo", lead.department],
        ["Persona", lead.person_name],
        ["Ruolo", lead.role],
        ["Sito web", lead.website],
      ],
    ],
    [
      "Categoria",
      [
        ["Categoria", lead.category],
        ["Sottocategoria", lead.subcategory],
      ],
    ],
    ["Macroarea", [["Macroarea", lead.macroarea]]],
    [
      "Zona",
      [
        ["Indirizzo", lead.address],
        ["CAP", lead.postal_code],
        ["Comune", lead.comune],
        ["Provincia", lead.provincia],
        ["Regione", lead.regione],
        ["Paese", lead.paese],
      ],
    ],
    ["Fonte", [["Pagina", lead.source_url]]],
  ];
}

type Target = { category: string; subcategory: string };

type RunTotals = { lead_count: number; new_count: number; page_count: number };

type ChatEntry =
  | { id: number; kind: "bot"; text: string }
  | { id: number; kind: "user"; text: string }
  | {
      id: number;
      kind: "plan";
      plan: LeadPlan;
      query: string;
      reply: string;
      knownSites: number;
      pending: number;
      sourceNames: string[];
      seedListNames: string[];
    }
  | {
      id: number;
      kind: "result";
      found: number;
      known: number;
      pages: number;
      cancelled: boolean;
    }
  | { id: number; kind: "error"; text: string };

type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;
type ChatEntryInput = DistributiveOmit<ChatEntry, "id">;

const addTotals = (total: RunTotals, part: RunTotals | null): RunTotals => ({
  lead_count: total.lead_count + (part?.lead_count ?? 0),
  new_count: total.new_count + (part?.new_count ?? 0),
  page_count: total.page_count + (part?.page_count ?? 0),
});

function emptyPlan(): LeadPlan {
  return {
    category: null,
    subcategory: null,
    subcategories: [],
    regione: null,
    source_ids: [],
    web_query: "",
    note: null,
  };
}

function planTargets(plan: LeadPlan): string[] {
  if (plan.subcategories && plan.subcategories.length > 0) return plan.subcategories;
  return plan.subcategory ? [plan.subcategory] : [];
}

function nextSuggestions(plan: LeadPlan, targets: string[]): string[] {
  if (plan.category !== "Istruzione") return [];
  return ["Infanzia", "Primaria", "Secondaria di primo grado", "Secondaria di secondo grado"]
    .filter((value) => !targets.includes(value))
    .slice(0, 2);
}

function joinList(values: string[]): string {
  if (values.length <= 1) return values[0] ?? "";
  return `${values.slice(0, -1).join(", ")} e ${values[values.length - 1]}`;
}

function buildPlanReply(
  plan: LeadPlan,
  targets: string[],
  previous: LeadPlan | null,
  request: string,
): string {
  const previousTargets = previous ? planTargets(previous) : [];
  const added = targets.filter((value) => !previousTargets.includes(value));
  const place = plan.regione ? ` in ${plan.regione}` : " in tutta Italia";
  const intro =
    previous && added.length > 0
      ? `Aggiunte anche ${joinList(added)}.`
      : `Posso cercare ${joinList(targets)}${place}.`;
  const parts = [intro];
  if (/nord|sud|centro|italia/i.test(request) && plan.regione) {
    parts.push(`Per un'area più ampia posso partire da una regione alla volta.`);
  }
  if (plan.category === "Istruzione" && targets.includes("Istituto comprensivo")) {
    parts.push(
      "Non posso filtrare direttamente le insegnanti: il ruolo si legge nei siti degli istituti.",
    );
  }
  const suggestions = nextSuggestions(plan, targets);
  if (suggestions.length > 0) {
    parts.push(`Vuoi includere anche ${joinList(suggestions).toLowerCase()}?`);
  } else {
    parts.push("Vuoi avviare la ricerca?");
  }
  return parts.join(" ");
}

const PAUSE_CHECK_MS = 15_000;
const MAX_HISTORY = 6;

function isPausedSearch(value: unknown): value is PausedSearch {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as PausedSearch).resume_at === "number" &&
    typeof (value as PausedSearch).plan === "object"
  );
}

function resumeLabel(resumeAt: number) {
  return new Date(resumeAt * 1000).toLocaleString("it-IT", {
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function pauseText(paused: PausedSearch) {
  const when = resumeLabel(paused.resume_at);
  if (paused.reason === "free_reads") {
    return `Le letture gratuite di oggi sono finite. Riprendo da sola il ${when}: i siti già letti non vengono riletti.`;
  }
  if (paused.reason === "ai_limit") {
    return `OpenCode ha raggiunto il limite. Riprovo da sola il ${when}: i siti già letti non vengono riletti.`;
  }
  return `I crediti context.dev sono finiti. Ricontrollo da sola il ${when}: i siti già letti non vengono riletti.`;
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
    filters.macroarea,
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
    const target = [planTargets(entry.plan).join(", "), entry.plan.regione || "tutta Italia"].join(
      " · ",
    );
    const sources = [
      entry.knownSites > 0 ? "Siti già noti" : null,
      entry.sourceNames.length > 0 || entry.seedListNames.length > 0 ? "Elenchi" : null,
      "Ricerca web",
    ].filter(Boolean);
    return (
      <div className="search-chat-bubble bot">
        {entry.reply && <p className="search-chat-message">{entry.reply}</p>}
        <div className="search-chat-plan">
          <div>
            <span>Cerco</span>
            <b>{target}</b>
          </div>
          <div>
            <span>Da</span>
            <b>{sources.join(", ")}</b>
          </div>
        </div>
        {confirming && activePlanId === entry.id && (
          <div className="search-chat-actions">
            <Button type="button" size="sm" onClick={() => onConfirm(entry)} disabled={promoting}>
              <Icon name="sparkle" size={16} className="size-4" />
              Avvia ricerca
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
            {entry.pages.toLocaleString("it-IT")} pagine lette{entry.cancelled ? " · fermata" : ""}
            {entry.known > 0
              ? ` · ${entry.known.toLocaleString("it-IT")} erano già in libreria o negli esclusi`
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
          {entry.cancelled && (
            <p className="search-chat-meta">I contatti trovati finora sono salvati.</p>
          )}
          {entry.known > 0 && (
            <p className="search-chat-meta">
              {entry.known.toLocaleString("it-IT")} indirizzi trovati erano già in libreria o in
              blacklist.
            </p>
          )}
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
  onContactsChanged: () => void;
  initialPaused?: PausedSearch | null;
};

export function SearchPage({ active, onContactsChanged, initialPaused = null }: Props) {
  const [view, setView] = useState<"assistente" | "fonti">("assistente");
  const [filters, setFilters] = useState<LeadFilters>(emptyLeadFilters);
  const [searchText, setSearchText] = useState("");
  const [options, setOptions] = useState<LeadFilterOptions>(emptyOptions);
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

  const [chatInput, setChatInput] = useState("");
  const [chatEntries, setChatEntries] = useState<ChatEntry[]>([]);
  const [phase, setPhase] = useState<"idle" | "confirm" | "running" | "done">("idle");
  const [activePlanId, setActivePlanId] = useState<number | null>(null);
  const [manualOpen, setManualOpen] = useState(false);
  const [paused, setPaused] = useState<PausedSearch | null>(initialPaused);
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
  const resumeRef = useRef<() => void>(() => undefined);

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
    if (initialPaused) setPaused((current) => current ?? initialPaused);
  }, [initialPaused]);

  useEffect(() => {
    if (!paused) return;
    const check = () => {
      if (Date.now() >= paused.resume_at * 1000) resumeRef.current();
    };
    check();
    const timer = window.setInterval(check, PAUSE_CHECK_MS);
    return () => window.clearInterval(timer);
  }, [paused]);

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
    ])
      .then(([nextDirectories, nextSeedLists, nextCoverage, nextSettings]) => {
        if (!mounted.current) return;
        setDirectories(nextDirectories);
        setSeedLists(nextSeedLists);
        setCoverage(nextCoverage);
        setSettings(nextSettings);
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
        text: "Che enti cerchi, e dove?",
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

  function matchingSeedLists(category: string | null | undefined, subcategories: string[]) {
    if (!category || subcategories.length === 0) return [];
    return seedLists
      .filter(
        (list) =>
          list.list_name.startsWith("Base:") &&
          list.category === category &&
          list.subcategory !== null &&
          subcategories.includes(list.subcategory),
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
    const lastPlan = [...chatEntries]
      .reverse()
      .find(
        (entry): entry is Extract<ChatEntry, { kind: "plan" }> =>
          entry.kind === "plan" && entry.plan.category !== null,
      );
    const context: PlanContext = {
      previous: lastPlan?.plan ?? null,
      history: chatEntries
        .flatMap((entry) => (entry.kind === "user" ? [entry.text] : []))
        .slice(-MAX_HISTORY),
    };
    push({ kind: "user", text: trimmed });
    setChatInput("");
    setBusy("Capisco la richiesta");
    try {
      const plan = await planLeadRequest(trimmed, context);
      const targets = planTargets(plan);
      if (!plan.category || targets.length === 0) {
        push(
          plan.note
            ? { kind: "bot", text: plan.note }
            : { kind: "error", text: "Non ho capito il tipo di ente. Sceglilo qui sotto." },
        );
        setManualOpen(true);
        return;
      }
      const rows = await listSubcategoryCoverage(plan.regione).catch(() => coverage);
      const currentRows = targets
        .map((subcategory) =>
          rows.find((row) => row.category === plan.category && row.subcategory === subcategory),
        )
        .filter((row): row is NonNullable<typeof row> => Boolean(row));
      const sourceNames = plan.source_ids
        .map((id) => directories.find((entry) => entry.id === id)?.name)
        .filter((name): name is string => Boolean(name));
      const seedListNames = matchingSeedLists(plan.category, targets);
      const entry = push({
        kind: "plan",
        plan,
        query: trimmed,
        reply: plan.note?.trim() || buildPlanReply(plan, targets, lastPlan?.plan ?? null, trimmed),
        knownSites: currentRows.reduce((sum, row) => sum + row.sites, 0),
        pending: currentRows.reduce((sum, row) => sum + row.pending, 0),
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

  async function readAllSites(plan: LeadPlan, subcategory: string): Promise<RunTotals> {
    if (!plan.category) return { lead_count: 0, new_count: 0, page_count: 0 };
    const { pagesPerSite, pdfsPerSite } = loadExplorePrefs();
    const perSite = 1 + pagesPerSite;
    const cap = settings?.max_credits_per_run ?? 0;
    const limit =
      cap > 0
        ? Math.min(MAX_SITES_PER_RUN, Math.max(1, Math.floor(cap / perSite)))
        : MAX_SITES_PER_RUN;
    let totals: RunTotals = { lead_count: 0, new_count: 0, page_count: 0 };
    let left = Number.POSITIVE_INFINITY;
    for (let index = 0; index < 50 && !stopped.current; index += 1) {
      let part: RunTotals & { errors?: string[] };
      try {
        part = await exploreSeeds({
          listName: null,
          category: plan.category,
          subcategory,
          regione: plan.regione || null,
          limit,
          maxPages: pagesPerSite,
          maxPdfs: pdfsPerSite,
          maxCredits: cap,
        });
      } catch (error) {
        if (String(error).includes("Nessun sito")) return totals;
        throw error;
      }
      throwIfAiStopped(part);
      totals = addTotals(totals, part);
      const rows = await listSubcategoryCoverage(plan.regione || null).catch(() => null);
      if (!rows) break;
      const now =
        rows.find((row) => row.category === plan.category && row.subcategory === subcategory)
          ?.pending ?? 0;
      if (now === 0 || now >= left) break;
      left = now;
    }
    return totals;
  }

  async function explorePlanSources(plan: LeadPlan) {
    let leads = 0;
    let fresh = 0;
    let pages = 0;
    for (const sourceId of plan.source_ids) {
      if (stopped.current) break;
      try {
        const summary = await exploreDirectory({ sourceId });
        throwIfAiStopped(summary);
        leads += summary.lead_count;
        fresh += summary.new_count;
        pages += summary.page_count;
      } catch (error) {
        if (String(error).startsWith(RUN_STOPPED)) throw error;
        push({ kind: "error", text: String(error) });
      }
    }
    return { lead_count: leads, new_count: fresh, page_count: pages };
  }

  async function discoverWeb(plan: LeadPlan, subcategory: string) {
    if (!plan.category) return;
    const scope = {
      category: plan.category,
      subcategory,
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
    setPaused(null);
    void Promise.resolve(clearPausedSearch()).catch(() => undefined);
    stopped.current = false;
    runRef.current += 1;
    const none: RunTotals = { lead_count: 0, new_count: 0, page_count: 0 };
    let totals = none;
    let extra = none;
    const state: { pause: PausedSearch | null } = { pause: null };
    const guarded = async <T,>(work: () => Promise<T>, fallback: T): Promise<T> => {
      try {
        return await work();
      } catch (error) {
        const message = String(error);
        if (state.pause) {
          if (message.startsWith(RUN_STOPPED)) return fallback;
          throw error;
        }
        const saved = await Promise.resolve(pauseSearch(query, plan, message)).catch(() => null);
        if (!isPausedSearch(saved)) throw error;
        state.pause = saved;
        return fallback;
      }
    };
    try {
      const targets = planTargets(plan);
      for (const subcategory of targets) {
        if (stopped.current || state.pause) break;
        totals = addTotals(totals, await guarded(() => readAllSites(plan, subcategory), none));
      }
      if (!stopped.current && totals.lead_count === 0 && plan.source_ids.length > 0) {
        extra = await guarded(() => explorePlanSources(plan), none);
        if (!stopped.current && !state.pause) {
          for (const subcategory of targets) {
            if (stopped.current || state.pause) break;
            totals = addTotals(totals, await guarded(() => readAllSites(plan, subcategory), none));
          }
        }
      }
      if (!stopped.current && !state.pause && totals.lead_count + extra.lead_count === 0) {
        for (const subcategory of targets) {
          if (stopped.current || state.pause) break;
          await discoverWeb(plan, subcategory);
        }
        if (!stopped.current) {
          for (const subcategory of targets) {
            if (stopped.current || state.pause) break;
            totals = addTotals(totals, await guarded(() => readAllSites(plan, subcategory), none));
          }
        }
      }
      const found = totals.new_count + extra.new_count;
      const known = totals.lead_count + extra.lead_count - found;
      const pages = totals.page_count + extra.page_count;
      if (found > 0 || !state.pause) {
        push({
          kind: "result",
          found,
          known,
          pages,
          cancelled: stopped.current,
        });
      }
      refresh();
      if (state.pause) {
        setPaused(state.pause);
        push({ kind: "bot", text: pauseText(state.pause) });
        toast.info("Ricerca in pausa, riprende da sola.");
        setPhase("idle");
      } else {
        setPhase("done");
        if (found === 0) {
          toast.warning(`Nessun nuovo indirizzo per «${query}».`);
        } else {
          toast.success(`${found.toLocaleString("it-IT")} indirizzi nuovi trovati.`);
        }
      }
    } catch (error) {
      const message = String(error);
      push({ kind: "error", text: message });
      toast.error(message);
      setPhase("idle");
    } finally {
      setBusy(null);
      setProgress(null);
    }
  }

  async function resumePaused() {
    if (!paused || busy !== null) return;
    const current = paused;
    push({ kind: "bot", text: "Riprendo la ricerca da dove si era fermata." });
    await runPlan(current.plan, current.query);
  }
  resumeRef.current = () => void resumePaused();

  async function cancelPaused() {
    setPaused(null);
    await Promise.resolve(clearPausedSearch()).catch(() => undefined);
    push({ kind: "bot", text: "Ricerca in pausa annullata." });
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
      subcategories: [target.subcategory],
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
    const seedListNames = matchingSeedLists(target.category, [target.subcategory]);
    push({ kind: "user", text: `Cerco ${target.subcategory} in ${regione || "tutta Italia"}` });
    const entry = push({
      kind: "plan",
      plan,
      query: target.subcategory,
      reply: buildPlanReply(plan, [target.subcategory], null, target.subcategory),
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
      title: "Aggiungere i contatti al database?",
      description: `${total.toLocaleString("it-IT")} indirizzi filtrati passano in Contatti. Quelli negli esclusi vengono saltati.`,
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
        parts.push(`${report.skipped_blacklist.toLocaleString("it-IT")} negli esclusi`);
      }
      if (report.unverified > 0) {
        parts.push(`${report.unverified.toLocaleString("it-IT")} in attesa di verifica`);
      }
      toast.success(`Contatti aggiunti al database: ${parts.join(", ")}`);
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
        defaultPath: `contatti-trovati-${new Date().toISOString().slice(0, 10)}.txt`,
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

  const confirming = phase === "confirm" && busy === null;
  const working = busy !== null;
  const activeFilters = activeFilterCount(filters);

  if (!active) return null;

  return (
    <section
      className={cn("content-island", view === "assistente" && "content-island-fill")}
      aria-label="Cerca contatti"
    >
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Cerca contatti</h1>
            <p className="topbar-description">
              Scrivi chi cerchi: l'app trova i contatti, tu controlli e li aggiungi.
            </p>
          </div>
          {view === "assistente" && (
            <div className="header-metrics">
              <Button
                onClick={() => void addToDatabase()}
                disabled={working || promoting || total === 0}
              >
                <Icon name="plus" size={16} className="size-4" />
                {promoting ? "Aggiunta…" : "Aggiungi al database"}
              </Button>
            </div>
          )}
        </header>
      </div>

      <PageTabs
        label="Sezioni della ricerca"
        value={view}
        onChange={setView}
        tabs={[
          { value: "assistente", label: "Assistente" },
          { value: "fonti", label: "Fonti" },
        ]}
      />

      {view === "fonti" ? (
        <SourcesPage active={active} embedded onChanged={refresh} />
      ) : (
        <div className="search-layout">
          <aside className="search-chat" aria-label="Assistente">
            <header className="search-chat-head">
              <strong>Assistente</strong>
              {phase === "running" && <Badge variant="warning">Al lavoro</Badge>}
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
              {paused && !working && (
                <Card className="search-chat-progress" role="status">
                  <div className="search-chat-progress-head">
                    <strong>In pausa: {paused.query}</strong>
                  </div>
                  <span>Riprende da sola il {resumeLabel(paused.resume_at)}.</span>
                  <div className="search-chat-actions">
                    <Button type="button" size="sm" onClick={() => void resumePaused()}>
                      Riprendi ora
                    </Button>
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      onClick={() => void cancelPaused()}
                    >
                      Annulla
                    </Button>
                  </div>
                </Card>
              )}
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
                      ? `${progress.done} di ${progress.total} siti, ${progress.leads.toLocaleString("it-IT")} contatti${progress.host ? ` · ${progress.host}` : ""}`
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
                placeholder="Scrivi chi cerchi o rispondi…"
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
              <summary>Scegli tipo e regione</summary>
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

          <div className="search-results" aria-label="Contatti trovati">
            <div className="search-results-head">
              <h2 aria-live="polite">
                Contatti trovati <span>{total.toLocaleString("it-IT")}</span>
              </h2>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={!total || working}
                title="Esporta solo mail ordinarie: PEC e indirizzi esclusi restano fuori"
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
                  aria-label="Cerca nei contatti trovati"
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
                label="Sottocategoria"
                options={options.subcategory}
                value={filters.subcategory}
                onChange={(subcategory) => setFilters({ ...filters, subcategory })}
              />
              <MultiFilter
                label="Macroarea"
                options={options.macroarea}
                value={filters.macroarea}
                onChange={(macroarea) => setFilters({ ...filters, macroarea })}
              />
              <MultiFilter
                label="Regione"
                options={options.regione}
                value={filters.regione}
                onChange={(regioneValue) => setFilters({ ...filters, regione: regioneValue })}
              />
              <MultiFilter
                label="PEC"
                options={options.pec}
                value={filters.pec}
                onChange={(pec) => setFilters({ ...filters, pec })}
                formatValue={(value) => (value === "pec" ? "PEC" : "Email ordinaria")}
              />
              <details className="search-extra-filters">
                <summary>Altri filtri</summary>
                <div className="advanced-filters-grid">
                  <MultiFilter
                    label="Categoria"
                    options={options.category}
                    value={filters.category}
                    onChange={(category) => setFilters({ ...filters, category })}
                  />
                  <MultiFilter
                    label="Provincia"
                    options={options.provincia}
                    value={filters.provincia}
                    onChange={(provincia) => setFilters({ ...filters, provincia })}
                  />
                  <MultiFilter
                    label="Stato"
                    options={options.stato}
                    value={filters.stato}
                    onChange={(stato) => setFilters({ ...filters, stato })}
                    formatValue={formatStato}
                  />
                </div>
              </details>
            </div>
            <div className="search-results-table">
              <div className="contacts-table-shell">
                <div className="contacts-table-wrap">
                  <Table className="contacts-table" aria-label="Contatti trovati">
                    <TableHeader>
                      <TableRow>
                        {LEAD_COLUMNS.map((column) => (
                          <TableHead key={column}>
                            {column === "contatto"
                              ? "Contatto"
                              : column === "categoria"
                                ? "Sottocategoria"
                                : column === "macroarea"
                                  ? "Macroarea"
                                  : "Regione"}
                          </TableHead>
                        ))}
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
                  Caricamento contatti…
                </p>
              )}
              {hasLoaded && !loading && leads.length === 0 && (
                <p className="table-empty-state">Nessun contatto. Chiedi all'assistente.</p>
              )}
            </div>
            <div className="search-results-foot">
              <span>
                {total
                  ? `${offset + 1}–${Math.min(offset + leads.length, total)} di ${total.toLocaleString("it-IT")}`
                  : "Nessun risultato"}
              </span>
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
      )}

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
  const organization =
    [lead.organization, lead.department].filter(Boolean).join(" · ") || lead.person_name;
  const area = lead.regione ?? lead.comune ?? lead.provincia ?? "—";
  const areaDetail = [lead.comune, lead.provincia].filter(Boolean).join(" · ");
  return (
    <TableRow
      className="contact-row"
      tabIndex={0}
      onClick={() => onOpen(lead)}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onOpen(lead);
        }
      }}
    >
      <TableCell className="contact-cell">
        <div className="contact-line">
          <span className="cell-primary">{lead.email}</span>
          {lead.is_pec && <Badge>PEC</Badge>}
          {lead.stato === "nel_database" && <Badge variant="outline">Nel database</Badge>}
        </div>
        <span className="cell-sub">{organization || "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{lead.subcategory ?? lead.category ?? "—"}</span>
        <span className="cell-sub">{lead.subcategory ? (lead.category ?? "—") : "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{lead.macroarea ?? "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{area}</span>
        <span className="cell-sub">{areaDetail || "—"}</span>
      </TableCell>
    </TableRow>
  );
});
