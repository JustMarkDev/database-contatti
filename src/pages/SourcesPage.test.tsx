import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LeadDirectory } from "../types";
import { SourcesPage } from "./SourcesPage";

const {
  addContactSeeds,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
  confirmDialog,
  toastSuccess,
} = vi.hoisted(() => ({
  addContactSeeds: vi.fn(),
  exploreDirectory: vi.fn(),
  exploreSeeds: vi.fn(),
  findSeedSites: vi.fn(),
  getContextdevSettings: vi.fn(),
  getSourceStatuses: vi.fn(),
  getSourceTotals: vi.fn(),
  listLeadDirectories: vi.fn(),
  listSeedLists: vi.fn(),
  confirmDialog: vi.fn(),
  toastSuccess: vi.fn(),
}));

vi.mock("../api/search", () => ({
  addContactSeeds,
  exploreDirectory,
  exploreSeeds,
  findSeedSites,
  getContextdevSettings,
  getSourceStatuses,
  getSourceTotals,
  listLeadDirectories,
  listSeedLists,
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
      priority: 90000,
      category: "Associazioni",
      subcategory: "CAI",
    },
    {
      list_name: "Base: Comune",
      total: 120,
      pending: 100,
      crawled: 20,
      failed: 0,
      without_site: 2,
      to_verify: 0,
      priority: 99000,
      category: "Pubblica amministrazione",
      subcategory: "Comune",
    },
  ]);
  getSourceTotals.mockResolvedValue({ sites: 10, pending: 4, leads: 8 });
  getSourceStatuses.mockResolvedValue([
    { source_id: "dir-cai", imported: 5, archive: 340, visited_pages: 0, completed_at: null },
  ]);
  getContextdevSettings.mockResolvedValue({
    concurrency: 2,
    maps_enabled: true,
    reserve: 100,
    max_credits_per_run: 500,
    keyless_first: true,
  });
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
  addContactSeeds.mockResolvedValue(4);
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

  it("hides already used lists and shows them on request", async () => {
    await renderPage();
    expect(screen.getByText("Caritas diocesane")).toBeInTheDocument();
    expect(screen.queryByText("CAI: sezioni e sottosezioni")).not.toBeInTheDocument();
    await userEvent.click(screen.getByLabelText("Mostra elenchi già usati"));
    expect(screen.getByText("CAI: sezioni e sottosezioni")).toBeInTheDocument();
    expect(screen.getByText(/Già usato/)).toBeInTheDocument();
  });

  it("adds contacts from a list", async () => {
    await renderPage();
    await userEvent.click(
      screen.getByRole("button", { name: "Aggiungi contatti da AVIS: tutte le sedi in Italia" }),
    );
    await waitFor(() => expect(exploreDirectory).toHaveBeenCalledWith({ sourceId: "dir-avis" }));
    expect(toastSuccess).toHaveBeenCalledWith(
      "AVIS: tutte le sedi in Italia: 12 indirizzi, 4 pagine lette",
    );
  });

  it("notifies the host after a successful import", async () => {
    const onChanged = vi.fn();
    render(<SourcesPage active={true} embedded onChanged={onChanged} />);
    await screen.findByText("AVIS: tutte le sedi in Italia");
    await userEvent.click(
      screen.getByRole("button", { name: "Aggiungi contatti da AVIS: tutte le sedi in Italia" }),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalledTimes(1));
  });

  it("does not notify the host when the import fails", async () => {
    const onChanged = vi.fn();
    exploreDirectory.mockRejectedValueOnce("Elenco non raggiungibile");
    render(<SourcesPage active={true} embedded onChanged={onChanged} />);
    await screen.findByText("AVIS: tutte le sedi in Italia");
    await userEvent.click(
      screen.getByRole("button", { name: "Aggiungi contatti da AVIS: tutte le sedi in Italia" }),
    );
    await waitFor(() => expect(exploreDirectory).toHaveBeenCalled());
    expect(onChanged).not.toHaveBeenCalled();
  });

  it("offers direct contact import only for dataset lists", async () => {
    await renderPage();
    expect(
      screen.getByRole("button", { name: "Aggiungi contatti da AVIS: tutte le sedi in Italia" }),
    ).toBeVisible();
    expect(
      screen.queryByRole("button", { name: "Aggiungi contatti da Caritas diocesane" }),
    ).not.toBeInTheDocument();
    expect(screen.getByText("Fonte per l'assistente")).toBeVisible();
    await userEvent.click(screen.getByLabelText("Mostra elenchi già usati"));
    expect(
      screen.queryByRole("button", { name: "Aggiungi contatti da CAI: sezioni e sottosezioni" }),
    ).not.toBeInTheDocument();
  });

  it("sorts dataset lists first and then alphabetically", async () => {
    listLeadDirectories.mockResolvedValue([
      ...directories,
      {
        id: "dir-zeta",
        name: "Zeta: elenco CSV",
        publisher: "Zeta",
        landing_url: "https://zeta.test/",
        data_url: "https://zeta.test/lista.csv",
        category: "Associazioni",
        subcategory: "AVIS",
        note: "Elenco diretto.",
      },
    ]);
    const { container } = render(<SourcesPage active={true} />);
    await screen.findByText("AVIS: tutte le sedi in Italia");
    const titles = Array.from(container.querySelectorAll(".source-row strong")).map((node) =>
      node.textContent?.trim(),
    );
    expect(titles).toEqual([
      "AVIS: tutte le sedi in Italia",
      "Zeta: elenco CSV",
      "Caritas diocesane",
    ]);
  });

  it("filters the lists by text and category", async () => {
    await renderPage();
    await userEvent.type(screen.getByLabelText("Cerca un elenco"), "caritas");
    expect(screen.getByText("Caritas diocesane")).toBeInTheDocument();
    expect(screen.queryByText("AVIS: tutte le sedi in Italia")).not.toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText("Cerca un elenco"));
    await userEvent.selectOptions(screen.getByLabelText("Categoria dell'elenco"), "Associazioni");
    expect(screen.getByText("AVIS: tutte le sedi in Italia")).toBeInTheDocument();
    expect(screen.queryByText("Caritas diocesane")).not.toBeInTheDocument();
  });

  it("reads the queued sites and finds missing sites in separate sections", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("tab", { name: /Siti in coda/ }));
    expect(screen.getAllByText("Base: Comune")).toHaveLength(2);
    expect(screen.getByText("Enti senza sito da cercare · 2")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Leggi i siti in coda" }));
    await waitFor(() =>
      expect(exploreSeeds).toHaveBeenCalledWith(expect.objectContaining({ listName: null })),
    );
    await userEvent.click(screen.getByRole("button", { name: "Leggi" }));
    await waitFor(() =>
      expect(exploreSeeds).toHaveBeenCalledWith(
        expect.objectContaining({ listName: "Base: Comune", limit: 50 }),
      ),
    );
    await userEvent.click(screen.getByRole("button", { name: "Trova i siti" }));
    await waitFor(() => expect(findSeedSites).toHaveBeenCalledWith("Base: Comune", 200));
    await userEvent.click(screen.getByRole("button", { name: "Aggiungi dai contatti" }));
    await waitFor(() => expect(addContactSeeds).toHaveBeenCalledWith(null, null, null, 500));
    expect(toastSuccess).toHaveBeenCalledWith("4 siti aggiunti alla coda");
  });

  it("has no coverage, manual site or discovery tool sections", async () => {
    await renderPage();
    expect(screen.queryByRole("tab", { name: /Copertura/ })).not.toBeInTheDocument();
    expect(screen.queryByText("Aggiungi un sito")).not.toBeInTheDocument();
    expect(screen.queryByText("Come trova siti nuovi")).not.toBeInTheDocument();
    expect(screen.queryByText(/Google Maps/)).not.toBeInTheDocument();
  });
});
