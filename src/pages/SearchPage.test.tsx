import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LeadDirectory, SearchLeadList, SearchLeadView } from "../types";
import { emptyLeadFilters, SearchPage } from "./SearchPage";

const {
  invoke,
  toastError,
  toastSuccess,
  toastWarning,
  onContactsChanged,
  confirmDialog,
  listeners,
} = vi.hoisted(() => ({
  invoke: vi.fn(),
  toastWarning: vi.fn(),
  toastError: vi.fn(),
  toastSuccess: vi.fn(),
  onContactsChanged: vi.fn(),
  confirmDialog: vi.fn(),
  listeners: new Map<string, (event: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../components/ui/toast", () => ({
  toast: { success: toastSuccess, error: toastError, warning: toastWarning, info: vi.fn() },
}));
vi.mock("../components/ui/confirm-dialog", () => ({ confirmDialog }));
vi.mock("../platform", () => ({
  platform: {
    listen: (event: string, callback: (event: { payload: unknown }) => void) => {
      listeners.set(event, callback);
      return Promise.resolve(() => listeners.delete(event));
    },
    saveFile: vi.fn(() => Promise.resolve("/tmp/lead.txt")),
    openFiles: vi.fn(),
    openExternal: vi.fn(() => Promise.resolve()),
  },
}));

type LeadOverrides = Partial<SearchLeadView>;

function makeLead(id: string, overrides: LeadOverrides = {}): SearchLeadView {
  return {
    email: `${id}@example.test`,
    email_local_part: id,
    email_domain: "example",
    email_tld: ".test",
    email_comparison_key: `${id}@example.test`,
    website: null,
    macroarea: null,
    source_url: `https://www.example.test/${id}`,
    retrieved_at: "2026-09-22T10:00:00Z",
    is_pec: false,
    person_name: null,
    role: null,
    category: null,
    subcategory: null,
    organization: null,
    comune: null,
    provincia: null,
    regione: null,
    official_code: null,
    department: null,
    id: `lead-${id}`,
    run_id: "run-1",
    run_label: "Fonte: test",
    address: null,
    postal_code: null,
    paese: null,
    method: "sito",
    source_count: 1,
    in_database: false,
    stato: "nuovo",
    ...overrides,
  };
}

function leadPage(leads: SearchLeadView[], total = leads.length, offset = 0): SearchLeadList {
  return {
    leads,
    total,
    limit: 100,
    offset,
    has_previous: offset > 0,
    has_next: offset + leads.length < total,
  };
}

const run = {
  run_id: "run-1",
  lead_count: 2,
  new_count: 2,
  page_count: 3,
  pdf_found: 0,
  errors: [],
};

const catalog: LeadDirectory[] = [
  {
    id: "dir-cai",
    name: "CAI sezioni",
    publisher: "Club Alpino Italiano",
    landing_url: "https://www.cai.example.test/sezioni/",
    category: "Associazioni",
    subcategory: "CAI",
    note: "Elenco per regione",
  },
];

const high = makeLead("high");
const low = makeLead("low");

function defaultInvoke(command: string): Promise<unknown> {
  switch (command) {
    case "plan_lead_request":
      return Promise.resolve({
        category: "Associazioni",
        subcategory: "CAI",
        regione: "Lombardia",
        source_ids: ["dir-web", "dir-archive"],
        web_query: "CAI Lombardia",
      });
    case "discover_by_search":
      return Promise.resolve({
        found: 2,
        known: 0,
        rejected: 0,
        accepted: 1,
        to_verify: 0,
        credits: 1,
      });
    case "discover_by_maps":
      return Promise.resolve({
        found: 2,
        known: 0,
        rejected: 0,
        accepted: 1,
        to_verify: 0,
        credits: 1,
      });
    case "get_contextdev_settings":
      return Promise.resolve({ concurrency: 2, maps_enabled: false });
    case "list_lead_directories":
      return Promise.resolve(catalog);
    case "list_seed_lists":
      return Promise.resolve([
        {
          list_name: "Base: CAI",
          total: 251,
          pending: 251,
          crawled: 0,
          failed: 0,
          without_site: 0,
          priority: 0,
          to_verify: 0,
          category: "Associazioni",
          subcategory: "CAI",
        },
      ]);
    case "source_totals":
      return Promise.resolve({ sites: 0, pending: 0, leads: 0 });
    case "source_statuses":
      return Promise.resolve([]);
    case "coverage_report":
      return Promise.resolve([]);
    case "list_search_runs":
      return Promise.resolve([
        {
          id: "run-1",
          label: "Fonte: test",
          kind: "source",
          status: "completed",
          lead_count: 2,
          page_count: 0,
          error: null,
          created_at: "2026-09-29T10:00:00Z",
        },
      ]);
    case "list_subcategory_coverage":
      return Promise.resolve([
        {
          category: "Associazioni",
          subcategory: "CAI",
          sites: 4,
          pending: 0,
          crawled: 4,
          failed: 0,
          to_verify: 0,
          leads: 9,
          new_leads: 6,
          credits: 12,
        },
      ]);
    case "get_lead_filter_options":
      return Promise.resolve({
        run: [{ value: "run-1", count: 2 }],
        category: [],
        subcategory: [],
        regione: [{ value: "Lombardia", count: 2 }],
        macroarea: [{ value: "Nord", count: 2 }],
        provincia: [],
        method: [],
        pec: [],
        stato: [],
      });
    case "explore_seeds":
      return Promise.resolve(run);
    case "explore_directory":
      return Promise.resolve(run);
    case "list_search_leads":
      return Promise.resolve(leadPage([high, low], 2));
    case "promote_search_leads":
      return Promise.resolve({ added: 2, updated: 0, skipped_blacklist: 1, unverified: 1 });
    case "cancel_lead_crawl":
      return Promise.resolve();
    default:
      return Promise.resolve({});
  }
}

async function renderPage() {
  render(<SearchPage active={true} onContactsChanged={onContactsChanged} />);
  await screen.findAllByText("high@example.test");
}

async function sendMessage(text: string) {
  const input = screen.getByLabelText("Messaggio per l'assistente");
  await userEvent.type(input, text);
  await userEvent.click(screen.getByRole("button", { name: "Invia" }));
}

afterEach(() => {
  cleanup();
  localStorage.clear();
});

beforeEach(() => {
  vi.clearAllMocks();
  invoke.mockImplementation(defaultInvoke);
  confirmDialog.mockResolvedValue(true);
});

describe("SearchPage", () => {
  it("renders nothing and performs no read while inactive", () => {
    const { container } = render(
      <SearchPage active={false} onContactsChanged={onContactsChanged} />,
    );
    expect(container).toBeEmptyDOMElement();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("lists the sandbox with the contact columns and opens the details", async () => {
    await renderPage();
    const table = screen.getByRole("table", { name: "Contatti trovati" });
    expect(
      within(table)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual(["Contatto", "Sottocategoria", "Macroarea", "Regione"]);
    await userEvent.click(screen.getAllByRole("row")[1]);
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByRole("heading", { name: "Contatto" })).toBeInTheDocument();
    expect(within(sheet).getByRole("heading", { name: "Organizzazione" })).toBeInTheDocument();
  });

  it("turns a free-form request into a plan and runs the known sites", async () => {
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    expect(await screen.findByText(/Posso cercare CAI in Lombardia/)).toBeInTheDocument();
    expect(screen.getByText(/CAI · Lombardia/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Avvia ricerca/ }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "explore_seeds",
        expect.objectContaining({
          request: expect.objectContaining({
            category: "Associazioni",
            subcategory: "CAI",
            regione: "Lombardia",
          }),
        }),
      ),
    );
    expect(await screen.findByText(/2 indirizzi nuovi/)).toBeInTheDocument();
    expect(toastSuccess).toHaveBeenCalledWith("2 indirizzi nuovi trovati.");
  });

  it("stops the whole search when OpenCode hits its limit", async () => {
    const stop =
      "Ricerca fermata per limite OpenCode: OpenCode ha rifiutato il modello gratuito per limite d'uso.";
    invoke.mockImplementation((command: string) => {
      if (command === "explore_seeds") {
        return Promise.resolve({
          run_id: "run-stop",
          lead_count: 0,
          new_count: 0,
          page_count: 3,
          pdf_found: 0,
          errors: [stop],
        });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    expect(await screen.findByText(stop)).toBeInTheDocument();
    expect(invoke.mock.calls.filter(([command]) => command === "explore_seeds")).toHaveLength(1);
    expect(invoke).not.toHaveBeenCalledWith("discover_by_search", expect.anything());
  });

  it("pauses a search that ran out of free reads and saves it to resume later", async () => {
    const message = "Ricerca fermata: letture gratuite di oggi esaurite";
    const resumeAt = Math.floor(Date.now() / 1000) + 3600;
    let paused: unknown = null;
    invoke.mockImplementation((command: string, args?: Record<string, unknown>) => {
      if (command === "explore_seeds") return Promise.reject(message);
      if (command === "pause_search") {
        paused = {
          query: args?.query,
          plan: args?.plan,
          reason: "free_reads",
          resume_at: resumeAt,
          paused_at: resumeAt - 3600,
        };
        return Promise.resolve(paused);
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    expect(await screen.findByText(/letture gratuite di oggi sono finite/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Riprendi ora" })).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledWith(
      "pause_search",
      expect.objectContaining({ query: "pro loco in Lombardia", message }),
    );
    expect(toastError).not.toHaveBeenCalled();
  });

  it("counts only addresses missing from the library and the blacklist as new", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "explore_seeds") {
        return Promise.resolve({ ...run, lead_count: 5, new_count: 1 });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    expect(await screen.findByText(/1 indirizzi nuovi/)).toBeInTheDocument();
    expect(screen.getByText(/4 erano già in libreria o negli esclusi/)).toBeInTheDocument();
  });

  it("reads the web sources, skips the open-data archives, then looks for new sites", async () => {
    const source = { ...catalog[0], data_url: undefined };
    invoke.mockImplementation((command: string) => {
      if (command === "list_lead_directories") {
        return Promise.resolve([
          { ...source, id: "dir-web" },
          { ...source, id: "dir-archive", data_url: "https://dati.test/lista.csv" },
        ]);
      }
      if (command === "explore_seeds" || command === "explore_directory") {
        return Promise.resolve({ ...run, lead_count: 5, new_count: 0 });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("discover_by_search", expect.anything()),
    );
    const read = invoke.mock.calls.filter(([command]) => command === "explore_directory");
    expect(read).toHaveLength(1);
    expect(read[0][1]).toEqual({ request: expect.objectContaining({ sourceId: "dir-web" }) });
  });

  it("pauses the search when credits are out", async () => {
    const resumeAt = Math.floor(Date.now() / 1000) + 3600;
    invoke.mockImplementation((command: string, args?: Record<string, unknown>) => {
      if (command === "explore_seeds") {
        return Promise.reject("Ricerca fermata: crediti context.dev esauriti: ricarica");
      }
      if (command === "pause_search") {
        return Promise.resolve({
          query: args?.query,
          plan: args?.plan,
          reason: "credits",
          resume_at: resumeAt,
          paused_at: resumeAt - 3600,
        });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    expect(await screen.findByText(/crediti context.dev sono finiti/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Riprendi ora" })).toBeInTheDocument();
    expect(invoke).not.toHaveBeenCalledWith("discover_by_search", expect.anything());
  });

  it("resumes a saved paused search on its own once the time has come", async () => {
    const plan = {
      category: "Associazioni",
      subcategory: "CAI",
      regione: "Lombardia",
      source_ids: [],
      web_query: "CAI Lombardia",
      note: null,
    };
    render(
      <SearchPage
        active={true}
        onContactsChanged={onContactsChanged}
        initialPaused={{
          query: "cai lombardia",
          plan,
          reason: "free_reads",
          resume_at: Math.floor(Date.now() / 1000) - 1,
          paused_at: Math.floor(Date.now() / 1000) - 3600,
        }}
      />,
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "explore_seeds",
        expect.objectContaining({
          request: expect.objectContaining({ category: "Associazioni", subcategory: "CAI" }),
        }),
      ),
    );
    expect(invoke).toHaveBeenCalledWith("clear_paused_search");
  });

  it("sends the earlier plan and messages so a follow-up edits the search", async () => {
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await screen.findByRole("button", { name: /Avvia ricerca/ });
    await sendMessage("anche in Veneto");
    await waitFor(() =>
      expect(invoke.mock.calls.filter(([command]) => command === "plan_lead_request")).toHaveLength(
        2,
      ),
    );
    const [, second] = invoke.mock.calls.filter(([command]) => command === "plan_lead_request");
    expect(second[1]).toMatchObject({
      request: "anche in Veneto",
      context: {
        history: ["pro loco in Lombardia"],
        previous: { category: "Associazioni", subcategory: "CAI", regione: "Lombardia" },
      },
    });
  });

  it("answers naturally and adds subcategories on a follow-up", async () => {
    let call = 0;
    invoke.mockImplementation((command: string) => {
      if (command === "plan_lead_request") {
        call += 1;
        return Promise.resolve({
          category: "Istruzione",
          subcategory: "Istituto comprensivo",
          subcategories:
            call === 1
              ? ["Istituto comprensivo", "Secondaria di secondo grado"]
              : ["Istituto comprensivo", "Secondaria di secondo grado", "Infanzia", "Primaria"],
          regione: "Lombardia",
          source_ids: [],
          web_query: "istituti comprensivi Lombardia",
          note: null,
        });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("insegnanti di cyberbullismo nel nord italia");
    expect(
      await screen.findByText(/Non posso filtrare direttamente le insegnanti/),
    ).toBeInTheDocument();
    expect(screen.getByText(/Vuoi includere anche infanzia e primaria/i)).toBeInTheDocument();
    await sendMessage("sì voglio anche infanzia e primarie");
    expect(await screen.findByText(/Aggiunte anche Infanzia e Primaria/)).toBeInTheDocument();
    expect(screen.getByText(/Infanzia, Primaria · Lombardia/)).toBeInTheDocument();
    expect(screen.getByText(/Vuoi includere anche secondaria di primo grado/i)).toBeInTheDocument();
  });

  it("searches the web when no known site exists", async () => {
    invoke.mockImplementation((command: string) => {
      if (command === "explore_seeds") {
        return Promise.reject("Nessun sito");
      }
      if (command === "plan_lead_request") {
        return Promise.resolve({
          category: "Associazioni",
          subcategory: "CAI",
          regione: "Lombardia",
          source_ids: [],
          web_query: "CAI Lombardia",
        });
      }
      if (command === "list_subcategory_coverage") {
        return Promise.resolve([
          {
            category: "Associazioni",
            subcategory: "CAI",
            sites: 0,
            pending: 0,
            crawled: 0,
            failed: 0,
            to_verify: 0,
            leads: 0,
            new_leads: 0,
            credits: 0,
          },
        ]);
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    expect(await screen.findByText(/Posso cercare CAI in Lombardia/)).toBeInTheDocument();
    expect(screen.getByText(/Ricerca web/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Avvia ricerca/ }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "discover_by_search",
        expect.objectContaining({
          request: expect.objectContaining({
            category: "Associazioni",
            subcategory: "CAI",
            regione: "Lombardia",
            query: "CAI Lombardia",
          }),
        }),
      ),
    );
    expect(await screen.findByText(/Non ho trovato nuovi indirizzi/i)).toBeInTheDocument();
  });

  it("lets the user pick type and region and starts the same flow", async () => {
    await renderPage();
    const manual = screen.getByText("Scegli tipo e regione").closest("details") as HTMLElement;
    await userEvent.click(within(manual).getByRole("button", { name: "Tipo di ente" }));
    await userEvent.click(await screen.findByRole("option", { name: /^CAI/ }));
    await userEvent.click(within(manual).getByRole("button", { name: "Regione" }));
    await userEvent.click(await screen.findByRole("option", { name: /^Lombardia/ }));
    await userEvent.click(within(manual).getByRole("button", { name: "Cerca" }));
    expect(await screen.findByRole("button", { name: /Avvia ricerca/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Avvia ricerca/ }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("explore_seeds", expect.anything()));
  });

  it("shows progress and cancels the crawl", async () => {
    let resolveRun: (value: unknown) => void = () => {};
    invoke.mockImplementation((command: string) => {
      if (command === "explore_seeds") {
        return new Promise((resolve) => {
          resolveRun = resolve;
        });
      }
      return defaultInvoke(command);
    });
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    await userEvent.click(await screen.findByRole("button", { name: /Avvia ricerca/ }));
    expect(await screen.findByText("Cerco i contatti")).toBeInTheDocument();
    act(() => {
      listeners.get("lead-crawl-progress")?.({
        payload: {
          run_id: "run-1",
          label: "Lettura",
          done: 1,
          total: 3,
          leads: 4,
          host: "example.test",
          finished: false,
          credits_used: 2,
          credits_remaining: 100,
        },
      });
    });
    expect(await screen.findByText(/1 di 3 siti, 4 contatti · example.test/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Ferma esplorazione" }));
    expect(invoke).toHaveBeenCalledWith("cancel_lead_crawl");
    act(() => resolveRun(run));
  });

  it("paginates in bounded 100-row pages", async () => {
    const many = Array.from({ length: 100 }, (_, index) => makeLead(`lead-${index}`));
    invoke.mockImplementation((command: string, args?: { offset?: number }) => {
      if (command === "list_search_leads") {
        const offset = args?.offset ?? 0;
        return Promise.resolve(leadPage(many, 250, offset));
      }
      return defaultInvoke(command);
    });
    render(<SearchPage active={true} onContactsChanged={onContactsChanged} />);
    await screen.findAllByText("lead-0@example.test");
    await userEvent.click(screen.getByRole("button", { name: "Successiva" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "list_search_leads",
        expect.objectContaining({ offset: 100 }),
      ),
    );
  });

  it("promotes the filtered leads after confirmation", async () => {
    await renderPage();
    await userEvent.click(screen.getByRole("button", { name: "Aggiungi al database" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("promote_search_leads", {
        filters: emptyLeadFilters(),
      }),
    );
    expect(toastSuccess).toHaveBeenCalledWith(
      "Contatti aggiunti al database: 2 nuovi, 0 aggiornati, 1 negli esclusi, 1 in attesa di verifica",
    );
    expect(onContactsChanged).toHaveBeenCalled();
  });
});
