import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LeadDirectory } from "../types";
import { SourcesPage } from "./SourcesPage";

const {
  addSeedUrls,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getCoverageReport,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  setContextdevSettings,
  getContextdevMonitors,
  readMonitorUpdates,
  setContextdevMonitor,
  syncContextdevMonitors,
  confirmDialog,
  toastSuccess,
} = vi.hoisted(() => ({
  addSeedUrls: vi.fn(),
  exploreDirectory: vi.fn(),
  exploreSeeds: vi.fn(),
  findSeedSites: vi.fn(),
  getContextdevSettings: vi.fn(),
  getCoverageReport: vi.fn(),
  getSourceStatuses: vi.fn(),
  getSourceTotals: vi.fn(),
  listLeadDirectories: vi.fn(),
  listSeedLists: vi.fn(),
  setContextdevSettings: vi.fn(),
  getContextdevMonitors: vi.fn(),
  readMonitorUpdates: vi.fn(),
  setContextdevMonitor: vi.fn(),
  syncContextdevMonitors: vi.fn(),
  confirmDialog: vi.fn(),
  toastSuccess: vi.fn(),
}));

vi.mock("../api/search", () => ({
  addSeedUrls,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getCoverageReport,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  setContextdevSettings,
  getContextdevMonitors,
  readMonitorUpdates,
  setContextdevMonitor,
  syncContextdevMonitors,
}));
vi.mock("../components/ui/confirm-dialog", () => ({ confirmDialog }));
vi.mock("../components/ui/toast", () => ({
  toast: { success: toastSuccess, error: vi.fn(), warning: vi.fn(), info: vi.fn() },
}));
vi.mock("../platform", () => ({
  platform: {
    listen: () => Promise.resolve(() => {}),
  },
}));

const directories: LeadDirectory[] = [
  {
    id: "dir-avis",
    name: "AVIS: tutte le sedi in Italia",
    publisher: "AVIS Nazionale",
    landing_url: "https://www.avis.test/sedi/",
    data_url: "https://www.avis.test/sedi.csv",
    category: "Associazioni",
    subcategory: "AVIS",
    note: "Elenco nazionale delle sedi AVIS.",
  },
  {
    id: "dir-cai",
    name: "CAI: sezioni e sottosezioni",
    publisher: "Club Alpino Italiano",
    landing_url: "https://www.cai.test/sezioni/",
    category: "Associazioni",
    subcategory: "CAI",
    note: "Elenco per regione.",
    regions: ["Lombardia"],
  },
  {
    id: "dir-caritas",
    name: "Caritas diocesane",
    publisher: "Caritas Italiana",
    landing_url: "https://www.caritas.test/",
    category: "Enti religiosi",
    subcategory: "Caritas",
    note: "Email e siti delle Caritas.",
  },
];

const settings = {
  concurrency: 2,
  maps_enabled: false,
  reserve: 100,
  max_credits_per_run: 500,
  keyless_first: true,
};

const monitor = {
  directory_id: "dir-cai",
  name: "CAI: sezioni e sottosezioni",
  url: "https://www.cai.test/sezioni/",
  score: 1.4,
  yield_per_credit: 3.5,
  changes_per_week: 0.5,
  recommended: true,
  enabled: true,
  override_enabled: null,
  monitor_id: "mon-1",
  frequency_hours: 72,
  checked_at: "2026-12-10T10:00:00Z",
  last_change_at: "2026-12-10T09:00:00Z",
  change_count: 2,
  pending_pages: 2,
  pending_summary: "Nuova sezione a Bergamo",
  status: "active",
  last_error: null,
  monthly_credits: 10,
};

const monitors = { monitors: [monitor], limit: 10, used: 1, monthly_credits: 10, problem: null };

beforeEach(() => {
  vi.clearAllMocks();
  listLeadDirectories.mockResolvedValue(directories);
  listSeedLists.mockResolvedValue([
    {
      list_name: "CAI: sezioni e sottosezioni",
      total: 10,
      pending: 4,
      crawled: 5,
      failed: 1,
      without_site: 3,
      to_verify: 0,
      category: "Associazioni",
      subcategory: "CAI",
    },
    {
      list_name: "Base: Comune",
      total: 120,
      pending: 100,
      crawled: 20,
      failed: 1,
      without_site: 0,
      to_verify: 0,
      category: "Pubblica amministrazione",
      subcategory: "Comune",
    },
  ]);
  getSourceTotals.mockResolvedValue({ sites: 10, pending: 4, leads: 8 });
  getCoverageReport.mockResolvedValue([
    {
      category: "Associazioni",
      subcategory: "CAI",
      contacts: 703,
      without_region: 0,
      sites: 251,
      pending: 251,
      catalog_lists: 1,
      seed_lists: 1,
      taxonomy_valid: true,
    },
    {
      category: "Sanità",
      subcategory: "ASL / ASST / Distretto sanitario",
      contacts: 22,
      without_region: 0,
      sites: 132,
      pending: 132,
      catalog_lists: 0,
      seed_lists: 1,
      taxonomy_valid: true,
    },
  ]);
  getSourceStatuses.mockResolvedValue([
    { source_id: "dir-avis", imported: 12, archive: 1200, visited_pages: 0, completed_at: null },
    { source_id: "dir-cai", imported: 0, archive: 340, visited_pages: 0, completed_at: null },
  ]);
  getContextdevSettings.mockResolvedValue(settings);
  getContextdevMonitors.mockResolvedValue(monitors);
  readMonitorUpdates.mockResolvedValue(monitors);
  setContextdevMonitor.mockResolvedValue({
    ...monitors,
    monitors: [{ ...monitor, enabled: false, monitor_id: null, pending_pages: 0 }],
    used: 0,
  });
  setContextdevSettings.mockResolvedValue({ ...settings, maps_enabled: true });
  exploreDirectory.mockResolvedValue({
    run_id: "run-1",
    lead_count: 12,
    page_count: 4,
    pdf_found: 0,
    errors: [],
  });
  exploreSeeds.mockResolvedValue({
    run_id: "run-2",
    lead_count: 6,
    page_count: 3,
    pdf_found: 0,
    errors: [],
  });
  findSeedSites.mockResolvedValue(3);
  addSeedUrls.mockResolvedValue(1);
  confirmDialog.mockResolvedValue(true);
});

afterEach(cleanup);

async function renderPage() {
  render(<SourcesPage active={true} />);
  await screen.findByText("AVIS: tutte le sedi in Italia");
}

describe("SourcesPage", () => {
  it("renders nothing while inactive", () => {
    const { container } = render(<SourcesPage active={false} />);
    expect(container).toBeEmptyDOMElement();
    expect(listLeadDirectories).not.toHaveBeenCalled();
  });

  it("separates the archive, the catalog, and the reading queue", async () => {
    await renderPage();
    expect(screen.getByRole("heading", { level: 1, name: "Fonti" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("tab", { name: /Siti in coda/ }));
    expect(screen.getByText("Base: Comune")).toBeInTheDocument();
  });

  it("shows imported and archive counts per source", async () => {
    await renderPage();
    expect(screen.getByText(/Già importato · 12/)).toBeInTheDocument();
    expect(screen.getByText(/In archivio · 340/)).toBeInTheDocument();
  });

  it("shows coverage gaps by category", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("tab", { name: /Copertura/ }));
    expect(screen.getByText("Coperto")).toBeInTheDocument();
    expect(screen.getByText("Solo coda")).toBeInTheDocument();
    expect(screen.getByText("Sanità")).toBeInTheDocument();
    expect(screen.getByText("703")).toBeInTheDocument();
  });

  it("imports a structured directory without a confirmation", async () => {
    await renderPage();
    await userEvent.click(
      screen.getByRole("button", { name: "Importa AVIS: tutte le sedi in Italia" }),
    );
    await waitFor(() => expect(exploreDirectory).toHaveBeenCalledWith({ sourceId: "dir-avis" }));
    expect(toastSuccess).toHaveBeenCalledWith(
      "AVIS: tutte le sedi in Italia: 12 indirizzi importati",
    );
  });

  it("finds the sites of a seed list", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Trova i siti" }));
    await waitFor(() =>
      expect(findSeedSites).toHaveBeenCalledWith("CAI: sezioni e sottosezioni", 200),
    );
  });

  it("shows watched directories and reads only their changes", async () => {
    const user = userEvent.setup();
    confirmDialog.mockResolvedValue(true);
    render(<SourcesPage active />);
    expect(await screen.findByText(/Elenchi sorvegliati/)).toBeInTheDocument();
    expect(readMonitorUpdates).toHaveBeenCalled();
    expect(screen.getByText(/2 pagine cambiate/)).toBeInTheDocument();
    expect(screen.getByText(/Nuova sezione a Bergamo/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Leggi le novità" }));
    await waitFor(() => expect(exploreDirectory).toHaveBeenCalledWith({ sourceId: "dir-cai" }));
    await user.click(
      screen.getByRole("button", { name: "Smetti di sorvegliare CAI: sezioni e sottosezioni" }),
    );
    await waitFor(() => expect(setContextdevMonitor).toHaveBeenCalledWith("dir-cai", false));
    expect(await screen.findByText(/Non sorvegliato/)).toBeInTheDocument();
  });

  it("toggles Google Maps", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("tab", { name: /Siti in coda/ }));
    await userEvent.click(screen.getByRole("button", { name: "Attiva" }));
    await waitFor(() =>
      expect(setContextdevSettings).toHaveBeenCalledWith({
        ...settings,
        maps_enabled: true,
      }),
    );
  });

  it("adds a manual URL to the reading queue", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("tab", { name: /Siti in coda/ }));
    const input = await screen.findByLabelText("URL del nuovo sito");
    await userEvent.type(input, "https://www.example.test/elenco");
    await userEvent.click(screen.getByRole("button", { name: "Aggiungi" }));
    await waitFor(() =>
      expect(addSeedUrls).toHaveBeenCalledWith(
        "Siti aggiunti",
        ["https://www.example.test/elenco"],
        null,
        null,
      ),
    );
  });

  it("filters the explorable sources by text and category", async () => {
    await renderPage();
    await userEvent.type(screen.getByLabelText("Cerca un elenco"), "caritas");
    expect(screen.getByText("Caritas diocesane")).toBeInTheDocument();
    expect(screen.queryByText("CAI: sezioni e sottosezioni")).not.toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText("Cerca un elenco"));
    await userEvent.selectOptions(screen.getByLabelText("Categoria dell'elenco"), "Associazioni");
    expect(screen.getAllByText("CAI: sezioni e sottosezioni").length).toBeGreaterThan(0);
    expect(screen.queryByText("Caritas diocesane")).not.toBeInTheDocument();
  });
});
