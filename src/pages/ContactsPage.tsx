import { lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "../components/ui/toast";
import {
  controlImport,
  exportContactEmailsCsv,
  getFilterOptions,
  importContactPaths,
  listContacts,
  refreshDashboard,
} from "../api/contacts";
import { MultiFilter } from "../components/MultiFilter";
import { PageTabs } from "../components/PageTabs";
import { Icon } from "../components/Icon";
import { ScrollIndicators, useScrollActivity } from "../components/ScrollIndicators";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { Card } from "../components/ui/card";
import { Input } from "../components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "../components/ui/popover";
import { Progress } from "../components/ui/progress";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../components/ui/table";
import { contactCategories, emptyFilterOptions, emptyFilters } from "../features/filters";
import { formatContactKind } from "../features/contactFormat";
import { ContactDetailsSheet } from "../components/ContactDetailsSheet";
import { platform } from "../platform";
import type {
  Contact,
  ContactSort,
  ExportReport,
  FilterOptions,
  Filters,
  ImportProgress,
} from "../types";

const AiPage = lazy(async () => ({
  default: (await import("./AiPage")).AiPage,
}));

type ContactsView = "rubrica" | "completa";

type Props = {
  active: boolean;
  view: ContactsView;
  onViewChange: (view: ContactsView) => void;
  refreshKey: number;
  busy: boolean;
  setBusy: (value: string | false) => void;
  onSummary: (total: number, blacklist: number, reviewCount: number) => void;
  onExport: (report: ExportReport) => void;
  onContactsChanged: () => void;
  onReviewCount: (value: number) => void;
  onOpenSearch: () => void;
};

export const CONTACT_COLUMNS = ["contatto", "categoria", "macroarea", "zona"] as const;

const SORT_COLUMNS: Record<string, { key: string; first: "asc" | "desc" }> = {
  contatto: { key: "email", first: "asc" },
  categoria: { key: "subcategory", first: "asc" },
  zona: { key: "regione", first: "asc" },
};

const COLUMN_WIDTHS: Record<(typeof CONTACT_COLUMNS)[number], number> = {
  contatto: 380,
  categoria: 250,
  macroarea: 150,
  zona: 220,
};
const TABLE_WIDTH = Object.values(COLUMN_WIDTHS).reduce((sum, width) => sum + width, 0);

export function nextSort(current: ContactSort | null, label: string): ContactSort | null {
  const { key, first } = SORT_COLUMNS[label];
  if (current?.column !== key) return { column: key, direction: first };
  if (current.direction === first)
    return { column: key, direction: first === "asc" ? "desc" : "asc" };
  return null;
}

export function ContactsPage({
  active,
  view,
  onViewChange,
  refreshKey,
  busy,
  setBusy,
  onSummary,
  onExport,
  onContactsChanged,
  onReviewCount,
  onOpenSearch,
}: Props) {
  const [contacts, setContacts] = useState<Contact[]>([]);
  const [total, setTotal] = useState(0);
  const [databaseTotal, setDatabaseTotal] = useState(0);
  const [offset, setOffset] = useState(0);
  const [loading, setLoading] = useState(false);
  const [dataLoaded, setDataLoaded] = useState(false);
  const [filters, setFilters] = useState<Filters>(emptyFilters);
  const [options, setOptions] = useState<FilterOptions>(emptyFilterOptions);
  const [progress, setProgress] = useState<ImportProgress | null>(null);
  const [queuedBatches, setQueuedBatches] = useState(0);
  const [importPaused, setImportPaused] = useState(false);
  const [pauseToggleBusy, setPauseToggleBusy] = useState(false);
  const [importMenuOpen, setImportMenuOpen] = useState(false);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [reviewTotal, setReviewTotal] = useState(0);
  const generation = useRef(0);
  const mounted = useRef(true);
  const importQueue = useRef<string[][]>([]);
  const importing = useRef(false);
  const completedBatchesFiles = useRef(0);
  const pauseRequestId = useRef(0);
  const hasLoaded = useRef(false);
  const lastLoadedFilters = useRef<Filters | null>(null);
  const lastLoadedRefreshKey = useRef(refreshKey);
  const searchTimer = useRef<number | null>(null);
  const lastImportRefresh = useRef(0);
  const [searchText, setSearchText] = useState("");
  const scroll = useScrollActivity();
  const offsetRef = useRef(0);
  offsetRef.current = offset;

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      generation.current += 1;
    };
  }, []);
  const refresh = useCallback(
    async (mode: "reset" | "preserve" | "light" | "boot" | "filters" = "reset") => {
      const current = ++generation.current;
      setLoading(true);
      try {
        if (mode === "light" || mode === "filters") {
          const pageOffset = mode === "filters" ? 0 : offsetRef.current;
          if (mode === "filters") setOffset(0);
          const page = await listContacts(filters, pageOffset, true);
          if (!mounted.current || current !== generation.current) return;
          setContacts(page.contacts);
          setTotal(page.total);
          if (mode === "light") {
            setOffset((value) => Math.min(value, Math.max(0, page.total - 1)));
          }
          hasLoaded.current = true;
          setDataLoaded(true);
          if (mode === "filters") lastLoadedFilters.current = filters;
          return;
        }
        const withFacets = mode !== "boot";
        const result = await refreshDashboard(filters, withFacets);
        if (!mounted.current || current !== generation.current) return;
        let rows = result.filtered.contacts;
        let totalRows = result.filtered.total;
        if (mode === "preserve" && offsetRef.current > 0) {
          const page = await listContacts(filters, offsetRef.current, true);
          if (!mounted.current || current !== generation.current) return;
          rows = page.contacts;
          totalRows = page.total;
          setOffset((value) => Math.min(value, Math.max(0, totalRows - 1)));
        } else {
          setOffset(0);
        }
        setContacts(rows);
        setTotal(totalRows);
        if (withFacets) setOptions(result.filters);
        hasLoaded.current = true;
        setDataLoaded(true);
        lastLoadedFilters.current = filters;
        lastLoadedRefreshKey.current = refreshKey;
        setReviewTotal(result.pending_review_count);
        setDatabaseTotal(result.database_total);
        onSummary(result.database_total, result.blacklist_count, result.pending_review_count);
        if (!withFacets) {
          void getFilterOptions()
            .then((next) => {
              if (mounted.current && current === generation.current) setOptions(next);
            })
            .catch((error) => {
              if (mounted.current && current === generation.current) toast.error(String(error));
            });
        }
      } catch (error) {
        if (mounted.current && current === generation.current) toast.error(String(error));
      } finally {
        if (mounted.current && current === generation.current) setLoading(false);
      }
    },
    [filters, onSummary, refreshKey],
  );
  const handleReviewCount = useCallback(
    (value: number) => {
      setReviewTotal(value);
      onReviewCount(value);
    },
    [onReviewCount],
  );
  const [selected, setSelected] = useState<Contact | null>(null);
  useEffect(() => {
    if (!active) return;
    if (!hasLoaded.current) {
      void refresh("boot");
      return;
    }
    if (lastLoadedFilters.current !== filters) {
      void refresh("filters");
      return;
    }
    if (!busy && lastLoadedRefreshKey.current !== refreshKey) {
      void refresh("preserve");
    }
  }, [active, busy, filters, refresh, refreshKey]);
  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void platform
      .listen<ImportProgress>("import-progress", (event) => {
        if (!mounted.current) return;
        setProgress(event.payload);

        if (event.payload.phase === "saved") {
          const now = Date.now();
          if (now - lastImportRefresh.current >= 1_500) {
            lastImportRefresh.current = now;
            void refresh("light");
          }
        }
      })
      .then((cleanup) => {
        unlisten = cleanup;
      });
    return () => unlisten?.();
  }, [refresh]);
  useEffect(() => {
    setOffset(0);
  }, [filters]);
  useEffect(() => {
    if (!active || offset === 0) return;
    const current = ++generation.current;
    setLoading(true);
    void listContacts(filters, offset, false)
      .then((result) => {
        if (mounted.current && current === generation.current) {
          setContacts(result.contacts);
          setTotal((previous) => Math.max(previous, result.total));
          setDataLoaded(true);
        }
      })
      .catch((error) => {
        if (mounted.current && current === generation.current) toast.error(String(error));
      })
      .finally(() => {
        if (mounted.current && current === generation.current) setLoading(false);
      });
  }, [active, filters, offset]);

  async function drainImportQueue() {
    if (importing.current) return;
    importing.current = true;
    completedBatchesFiles.current = 0;
    setBusy("Importazione contatti in corso");
    try {
      while (importQueue.current.length > 0) {
        const paths = importQueue.current.shift() ?? [];
        setQueuedBatches(importQueue.current.length);
        setProgress((prev) => ({
          phase: "parsing",
          file: prev?.file ?? `${paths.length} elementi in coda`,
          processed_files: 0,
          total_files: prev?.total_files ?? 0,
          imported: prev?.imported ?? 0,
        }));
        try {
          const current = await importContactPaths(paths);
          completedBatchesFiles.current += current.files.length;
          await refresh();
          const skipped = current.files.filter((file) =>
            file.warnings.some((warning) => warning.startsWith("File già importato")),
          ).length;
          if (current.files.length > 0 && skipped === current.files.length) {
            toast.info("Nessun file nuovo da importare", {
              description: `${skipped.toLocaleString("it-IT")} file erano già stati importati con lo stesso contenuto: i loro contatti sono già nel database.`,
            });
          } else {
            toast.success("Importazione completata", {
              description: `${current.new_canonical_contacts.toLocaleString("it-IT")} nuovi contatti, ${current.existing_contacts_updated.toLocaleString("it-IT")} aggiornati; ${current.candidate_occurrences.toLocaleString("it-IT")} occorrenze candidate riconciliate da ${current.files.length - skipped} file${skipped > 0 ? ` (${skipped} già importati, saltati)` : ""}.`,
            });
          }
        } catch (error) {
          if (String(error).includes("Importazione annullata")) {
            importQueue.current = [];
            setQueuedBatches(0);
            await refresh();
            toast.info("Importazione interrotta", {
              description:
                "L'importazione è stata fermata. I contatti dei file già completati sono stati conservati.",
            });
            break;
          } else {
            toast.error(String(error));
          }
        }
      }
    } finally {
      completedBatchesFiles.current = 0;
      importing.current = false;
      setQueuedBatches(0);
      setBusy(false);
      setProgress(null);
      setImportPaused(false);
      setPauseToggleBusy(false);
    }
  }

  async function toggleImportPause() {
    if (pauseToggleBusy) return;
    const nextPaused = !importPaused;
    const requestId = ++pauseRequestId.current;
    setPauseToggleBusy(true);
    try {
      await controlImport(nextPaused ? "pause" : "resume");

      if (requestId === pauseRequestId.current) setImportPaused(nextPaused);
    } finally {
      if (requestId === pauseRequestId.current) setPauseToggleBusy(false);
    }
  }

  async function cancelImport() {
    importQueue.current = [];
    setQueuedBatches(0);
    try {
      await controlImport("cancel");
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function importContacts() {
    const selected = await platform.openFiles({
      multiple: true,
      filters: [
        {
          name: "Contatti",
          extensions: ["xlsx", "xlsm", "xlsb", "xla", "xlam", "ods", "odt", "csv", "txt", "tsv"],
        },
      ],
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    importQueue.current.push(paths);
    setQueuedBatches(importQueue.current.length);
    void drainImportQueue();
  }

  async function importFolders() {
    const selected = await platform.openFiles({ directory: true, multiple: true });
    if (!selected) return;
    importQueue.current.push(Array.isArray(selected) ? selected : [selected]);
    setQueuedBatches(importQueue.current.length);
    void drainImportQueue();
  }
  async function exportEmails() {
    try {
      const path = await platform.saveFile({
        defaultPath: `email-contatti-${new Date().toISOString().slice(0, 10)}.csv`,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (path) onExport(await exportContactEmailsCsv(filters, path, true));
    } catch (error) {
      toast.error(String(error));
    }
  }
  function onSearchChange(value: string) {
    setSearchText(value);
    if (searchTimer.current) window.clearTimeout(searchTimer.current);
    searchTimer.current = window.setTimeout(() => {
      setFilters((previous) => ({ ...previous, query: value }));
    }, 300);
  }

  function previousPage() {
    if (offset <= 100) loadContactPage(0);
    else setOffset((value) => Math.max(0, value - 100));
  }

  function loadContactPage(nextOffset: number) {
    const current = ++generation.current;
    setLoading(true);
    void listContacts(filters, nextOffset, nextOffset === 0)
      .then((result) => {
        if (mounted.current && current === generation.current) {
          setContacts(result.contacts);
          setTotal((previous) =>
            nextOffset === 0 ? result.total : Math.max(previous, result.total),
          );
          setDataLoaded(true);
          setOffset(nextOffset);
        }
      })
      .catch((error) => {
        if (mounted.current && current === generation.current) toast.error(String(error));
      })
      .finally(() => {
        if (mounted.current && current === generation.current) setLoading(false);
      });
  }
  const categoryOptions = useMemo(() => {
    const counts = new Map(options.category.map((option) => [option.value, option.count]));
    const canonical = contactCategories.map((value) => ({ value, count: counts.get(value) ?? 0 }));
    const legacy = options.category.filter((option) => !contactCategories.includes(option.value));
    return [...canonical, ...legacy];
  }, [options.category]);
  const activeFilters =
    [
      filters.category,
      filters.subcategory,
      filters.contact_kind,
      filters.paese,
      filters.macroarea,
      filters.regione,
      filters.provincia,
      filters.pec,
    ].filter((field) => field.include.length > 0 || field.exclude.length > 0).length +
    (filters.min_score ? 1 : 0);
  const resetFilters = () => {
    setSearchText("");
    setFilters({ ...emptyFilters(), sort: filters.sort });
  };
  if (!active) return null;
  return (
    <section className="content-island" aria-label="Contatti">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Contatti</h1>
            <p className="topbar-description">
              {view === "rubrica"
                ? "La tua rubrica. Importa, cerca e tieni in ordine i contatti."
                : "L'app completa categoria e località in background. Tu approvi solo i casi incerti."}
            </p>
          </div>
          <div className="header-metrics">
            <Popover open={importMenuOpen} onOpenChange={setImportMenuOpen}>
              <PopoverTrigger render={<Button />}>
                <Icon name="plus" size={16} className="size-4" />
                Aggiungi contatti
              </PopoverTrigger>
              <PopoverContent className="w-56 p-1" align="end">
                <div className="flex flex-col" role="menu" aria-label="Come aggiungere contatti">
                  <Button
                    variant="ghost"
                    className="justify-start text-foreground"
                    role="menuitem"
                    onClick={() => {
                      setImportMenuOpen(false);
                      void importContacts();
                    }}
                  >
                    <Icon name="file" size={16} className="size-4 text-faint" />
                    Importa da file
                  </Button>
                  <Button
                    variant="ghost"
                    className="justify-start text-foreground"
                    role="menuitem"
                    onClick={() => {
                      setImportMenuOpen(false);
                      void importFolders();
                    }}
                  >
                    <Icon name="folder" size={16} className="size-4 text-faint" />
                    Importa da cartella
                  </Button>
                  <Button
                    variant="ghost"
                    className="justify-start text-foreground"
                    role="menuitem"
                    onClick={() => {
                      setImportMenuOpen(false);
                      onOpenSearch();
                    }}
                  >
                    <Icon name="search" size={16} className="size-4 text-faint" />
                    Cerca nuovi contatti
                  </Button>
                </div>
              </PopoverContent>
            </Popover>
          </div>
        </header>
      </div>
      <PageTabs
        label="Sezioni dei contatti"
        value={view}
        onChange={onViewChange}
        tabs={[
          { value: "rubrica", label: "Rubrica", count: databaseTotal || undefined },
          { value: "completa", label: "Completa i dati", count: reviewTotal || undefined },
        ]}
      />
      {view === "completa" ? (
        <Suspense fallback={<div className="page-loading">Caricamento…</div>}>
          <AiPage
            active
            embedded
            onContactsChanged={onContactsChanged}
            onReviewCount={handleReviewCount}
            sharedDatabaseTotal={databaseTotal}
          />
        </Suspense>
      ) : (
        <>
          {progress &&
            (() => {
              const currentBatchProcessed = progress.processed_files;
              const currentBatchTotal = progress.total_files;
              const displayProcessed = completedBatchesFiles.current + currentBatchProcessed;
              const displayTotal = Math.max(1, completedBatchesFiles.current + currentBatchTotal);
              const progressPercent = Math.min(
                100,
                Math.max(0, (displayProcessed / displayTotal) * 100),
              );
              return (
                <div className="island-section">
                  <Card className="import-progress" role="status">
                    <strong>
                      {importPaused ? "Importazione in pausa" : "Importazione in corso"}
                    </strong>
                    <span>
                      {progress.phase === "finalizing"
                        ? "Aggiornamento conteggi e indici…"
                        : `${displayProcessed} di ${displayTotal} file`}
                      {queuedBatches > 0 ? ` (+${queuedBatches} in coda)` : ""}
                    </span>
                    <Progress value={progressPercent} className="col-span-full w-full" />
                    <div className="import-progress-actions">
                      <Button
                        variant="outline"
                        size="icon"
                        aria-label={
                          importPaused ? "Riprendi importazione" : "Metti in pausa importazione"
                        }
                        title={
                          importPaused ? "Riprendi importazione" : "Metti in pausa importazione"
                        }
                        onClick={() => void toggleImportPause()}
                        disabled={pauseToggleBusy}
                      >
                        <Icon name={importPaused ? "play" : "pause"} />
                        <span className="sr-only">
                          {importPaused ? "Riprendi" : "Metti in pausa"}
                        </span>
                      </Button>
                      <Button
                        variant="destructive"
                        size="icon"
                        aria-label="Ferma importazione"
                        title="Ferma importazione"
                        onClick={() => void cancelImport()}
                      >
                        <Icon name="stop" />
                        <span className="sr-only">Ferma importazione</span>
                      </Button>
                    </div>
                  </Card>
                </div>
              );
            })()}
          <div className="island-section">
            <div className="filter-bar-row">
              <div className="search-field" role="search">
                <Icon name="search" size={16} className="search-field-icon" />
                <Input
                  className="search-wide pl-9"
                  value={searchText}
                  onChange={(e) => onSearchChange(e.currentTarget.value)}
                  placeholder="Cerca per email, ente, categoria o località…"
                  aria-label="Cerca nei contatti"
                />
              </div>
              <div className="actions-row">
                <Button
                  variant="outline"
                  onClick={() => setFiltersOpen((value) => !value)}
                  aria-expanded={filtersOpen}
                >
                  <Icon name="filter" size={16} className="size-4 text-faint" />
                  Filtri{activeFilters > 0 ? ` (${activeFilters})` : ""}
                </Button>
                <Button variant="outline" disabled={!total} onClick={() => void exportEmails()}>
                  <Icon name="download" size={16} className="size-4 text-faint" />
                  Esporta email
                </Button>
                {(activeFilters > 0 || searchText) && (
                  <Button variant="ghost" onClick={resetFilters}>
                    Azzera
                  </Button>
                )}
              </div>
            </div>
            <div className="advanced-filters-grid">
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
                onChange={(regione) => setFilters({ ...filters, regione })}
              />
              <MultiFilter
                label="PEC"
                options={options.pec}
                value={filters.pec}
                onChange={(pec) => setFilters({ ...filters, pec })}
                formatValue={(value) => (value === "pec" ? "PEC" : "Email ordinaria")}
              />
            </div>
            {filtersOpen && (
              <div className="advanced-filters-grid advanced-filters-extra">
                <MultiFilter
                  label="Categoria"
                  options={categoryOptions}
                  value={filters.category}
                  onChange={(category) => setFilters({ ...filters, category })}
                />
                <MultiFilter
                  label="Tipo contatto"
                  options={options.contact_kind}
                  value={filters.contact_kind}
                  onChange={(contact_kind) => setFilters({ ...filters, contact_kind })}
                  formatValue={formatContactKind}
                />
                <MultiFilter
                  label="Paese"
                  options={options.paese}
                  value={filters.paese}
                  onChange={(paese) => setFilters({ ...filters, paese })}
                />
                <MultiFilter
                  label="Provincia"
                  options={options.provincia}
                  value={filters.provincia}
                  onChange={(provincia) => setFilters({ ...filters, provincia })}
                />
                <div className="score-filter-row">
                  <label htmlFor="contact-score-threshold">Punteggio minimo</label>
                  <input
                    id="contact-score-threshold"
                    type="range"
                    min={0}
                    max={100}
                    step={5}
                    value={filters.min_score ?? 0}
                    onChange={(event) => {
                      const value = Number(event.currentTarget.value);
                      setFilters({ ...filters, min_score: value === 0 ? null : value });
                    }}
                  />
                  <output aria-hidden="true">{filters.min_score ?? 0}</output>
                </div>
              </div>
            )}
          </div>
          <div className="island-section island-section-flush">
            <div className="contacts-table-shell">
              <div ref={scroll.ref} className="contacts-table-wrap" onScroll={scroll.onScroll}>
                <Table
                  className="contacts-table contacts-table-fixed"
                  style={{ width: "100%", minWidth: TABLE_WIDTH }}
                >
                  <colgroup>
                    {CONTACT_COLUMNS.map((h) => (
                      <col key={h} style={{ width: COLUMN_WIDTHS[h] }} />
                    ))}
                  </colgroup>
                  <TableHeader>
                    <TableRow>
                      {CONTACT_COLUMNS.map((h) => {
                        const sortable = SORT_COLUMNS[h];
                        const active =
                          sortable && filters.sort?.column === sortable.key ? filters.sort : null;
                        const label =
                          h === "contatto"
                            ? "Contatto"
                            : h === "categoria"
                              ? "Sottocategoria"
                              : h === "macroarea"
                                ? "Macroarea"
                                : "Regione";
                        return (
                          <TableHead
                            key={h}
                            aria-sort={
                              active
                                ? active.direction === "asc"
                                  ? "ascending"
                                  : "descending"
                                : undefined
                            }
                          >
                            {sortable ? (
                              <button
                                type="button"
                                className="sort-header"
                                data-direction={active?.direction}
                                onClick={() =>
                                  setFilters({ ...filters, sort: nextSort(filters.sort, h) })
                                }
                              >
                                {label}
                              </button>
                            ) : (
                              label
                            )}
                          </TableHead>
                        );
                      })}
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {contacts.map((c) => (
                      <ContactRow key={c.id} contact={c} onOpen={setSelected} />
                    ))}
                  </TableBody>
                </Table>
              </div>
              <ScrollIndicators activity={scroll} />
            </div>
            {loading && (
              <p className="table-status" role="status">
                Caricamento contatti…
              </p>
            )}
            {dataLoaded && !loading && contacts.length === 0 && (
              <p className="table-empty-state">
                {activeFilters > 0 || searchText
                  ? "Nessun contatto corrisponde ai filtri."
                  : "Nessun contatto. Aggiungi un file o cerca nuovi contatti."}
              </p>
            )}
            <div className="table-toolbar">
              <span aria-live="polite">
                {total
                  ? `${offset + 1}–${Math.min(offset + contacts.length, total)} di ${total.toLocaleString("it-IT")}`
                  : "Nessun risultato"}
              </span>
              <div className="actions-row">
                <Button variant="outline" onClick={previousPage} disabled={loading || !offset}>
                  <Icon name="collapse" size={16} className="size-4" />
                  Precedente
                </Button>
                <Button
                  variant="outline"
                  onClick={() => setOffset((v) => v + 100)}
                  disabled={loading || offset + contacts.length >= total}
                >
                  Successiva
                  <Icon name="expand" size={16} className="size-4" />
                </Button>
              </div>
            </div>
          </div>
        </>
      )}
      <ContactDetailsSheet contact={selected} onClose={() => setSelected(null)} />
    </section>
  );
}

const ContactRow = memo(function ContactRow({
  contact: c,
  onOpen,
}: {
  contact: Contact;
  onOpen: (contact: Contact) => void;
}) {
  const organization = [c.organization_name ?? c.denomination, c.person_name]
    .filter(Boolean)
    .join(" · ");
  const area = c.regione ?? c.comune ?? c.provincia ?? "—";
  const areaDetail = [c.comune, c.provincia].filter(Boolean).join(" · ");
  return (
    <TableRow
      className="contact-row"
      tabIndex={0}
      onClick={() => onOpen(c)}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onOpen(c);
        }
      }}
    >
      <TableCell className="contact-cell">
        <div className="contact-line">
          <span className="cell-primary" title={c.email}>
            {c.email}
          </span>
          {c.is_pec && <Badge>PEC</Badge>}
        </div>
        <span className="cell-sub">{organization || "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{c.subcategory ?? c.category}</span>
        <span className="cell-sub">{c.subcategory ? c.category : "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{c.macroarea ?? "—"}</span>
      </TableCell>
      <TableCell className="contact-cell">
        <span className="cell-primary">{area}</span>
        <span className="cell-sub">{areaDetail || "—"}</span>
      </TableCell>
    </TableRow>
  );
});
