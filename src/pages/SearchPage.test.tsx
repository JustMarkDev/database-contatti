import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { LeadDirectory, SearchLeadList, SearchLeadView } from "../types";
import { emptyLeadFilters, formatMethod, LEAD_COLUMNS, SearchPage } from "./SearchPage";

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

let coveragePending = 0;

function defaultInvoke(command: string): Promise<unknown> {
  switch (command) {
    case "plan_lead_request":
      return Promise.resolve({
        category: "Associazioni",
        subcategory: "CAI",
        regione: "Lombardia",
        source_ids: ["dir-cai"],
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
          pending: coveragePending,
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
        provincia: [],
        method: [],
        pec: [],
        stato: [],
      });
    case "explore_seeds":
      coveragePending = 0;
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
  coveragePending = 0;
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
    const table = screen.getByRole("table", { name: "Lead" });
    expect(
      within(table)
        .getAllByRole("columnheader")
        .map((header) => header.textContent),
    ).toEqual([...LEAD_COLUMNS, "azioni"]);
    await userEvent.click(screen.getAllByRole("button", { name: "Dettagli" })[0]);
    expect(await screen.findByText("Chiave confronto")).toBeInTheDocument();
  });

  it("turns a free-form request into a plan and runs the known sites", async () => {
    await renderPage();
    await sendMessage("pro loco in Lombardia");
    expect(await screen.findByText(/CAI sezioni/)).toBeInTheDocument();
    expect(screen.getByText(/Base: CAI · 251 siti/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Sì, procedi/ }));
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
    await userEvent.click(await screen.findByRole("button", { name: /Sì, procedi/ }));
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
    await userEvent.click(await screen.findByRole("button", { name: /Sì, procedi/ }));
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
    await userEvent.click(await screen.findByRole("button", { name: /Sì, procedi/ }));
    expect(await screen.findByText(/1 indirizzi nuovi/)).toBeInTheDocument();
    expect(screen.getByText(/4 erano già in libreria o in blacklist/)).toBeInTheDocument();
  });

  it("still imports the free open-data source when credits are out, then pauses", async () => {
    const resumeAt = Math.floor(Date.now() / 1000) + 3600;
    invoke.mockImplementation((command: string, args?: Record<string, unknown>) => {
      if (command === "explore_seeds") {
        return Promise.reject("Ricerca fermata: crediti context.dev esauriti: ricarica");
      }
      if (command === "explore_directory") {
        return Promise.resolve({ ...run, lead_count: 7, new_count: 7, page_count: 1 });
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
    await userEvent.click(await screen.findByRole("button", { name: /Sì, procedi/ }));
    expect(await screen.findByText(/7 indirizzi nuovi/)).toBeInTheDocument();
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
    await screen.findByRole("button", { name: /Sì, procedi/ });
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

  it("searches the web when no known site exists", async () => {
    coveragePending = 0;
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
    expect(await screen.findByText(/^ricerca web/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Sì, procedi/ }));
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
    expect(await screen.findByRole("button", { name: /Sì, procedi/ })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Sì, procedi/ }));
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
    await userEvent.click(await screen.findByRole("button", { name: /Sì, procedi/ }));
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
    expect(await screen.findByText(/1 di 3 siti, 4 lead · example.test/)).toBeInTheDocument();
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
      "Lead aggiunti al database: 2 nuovi, 0 aggiornati, 1 in blacklist, 1 in attesa di verifica",
    );
    expect(onContactsChanged).toHaveBeenCalled();
  });

  it("formats extraction methods in words", () => {
    expect(formatMethod("contextdev+ia")).toBe("Sito web (context.dev) + IA");
    expect(formatMethod("open_data")).toBe("Dati aperti");
    expect(formatMethod(null)).toBe("—");
  });
});
