import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import type { Automation } from "../api/automations";
import { AutomationsTab } from "./AutomationsTab";

const api = vi.hoisted(() => ({
  listAutomations: vi.fn(),
  createAutomation: vi.fn(),
  updateAutomation: vi.fn(),
  deleteAutomation: vi.fn(),
  runAutomationNow: vi.fn(),
  getMcpCommand: vi.fn(),
}));

vi.mock("../api/automations", () => api);
vi.mock("../platform", () => ({
  platform: { listen: vi.fn(() => Promise.resolve(() => undefined)) },
}));
vi.mock("../components/ui/toast", () => ({
  toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn(), info: vi.fn() },
}));

const job: Automation = {
  id: "job-1",
  kind: "contact_search",
  label: "Cerca contatti: pro loco in Lombardia",
  request: "pro loco in Lombardia",
  reclassify_all: false,
  every_minutes: 1440,
  enabled: true,
  next_run_at: "2026-12-13T08:00:00Z",
  status: "idle",
  last_started_at: null,
  last_finished_at: "2026-12-12T08:05:00Z",
  last_outcome: "ok",
  last_summary: "12 indirizzi nuovi da 40 pagine",
  run_count: 1,
  created_by: "mcp",
};

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("AutomationsTab", () => {
  it("lists automations, creates a recurring search and shows the MCP command", async () => {
    api.listAutomations.mockResolvedValue([job]);
    api.getMcpCommand.mockResolvedValue('"C:\\App\\Database Contatti.exe" --mcp');
    api.createAutomation.mockResolvedValue(job);
    api.runAutomationNow.mockResolvedValue(job);
    render(<AutomationsTab active />);

    const table = await screen.findByRole("table", { name: "Elenco automazioni" });
    expect(within(table).getByText(job.label)).toBeInTheDocument();
    expect(within(table).getByText("da agente esterno")).toBeInTheDocument();
    expect(within(table).getByText("Ogni giorno")).toBeInTheDocument();
    expect(within(table).getByText(job.last_summary!)).toBeInTheDocument();
    expect(await screen.findByLabelText("Comando MCP")).toHaveTextContent("--mcp");

    await userEvent.type(screen.getByLabelText("Cosa cercare"), "teatri in Piemonte");
    await userEvent.click(screen.getByRole("button", { name: "Aggiungi" }));
    await waitFor(() =>
      expect(api.createAutomation).toHaveBeenCalledWith({
        kind: "contact_search",
        request: "teatri in Piemonte",
        reclassifyAll: false,
        everyMinutes: 1440,
      }),
    );

    await userEvent.click(within(table).getByRole("button", { name: "Avvia ora" }));
    expect(api.runAutomationNow).toHaveBeenCalledWith("job-1");
  });

  it("refuses an empty contact search", async () => {
    api.listAutomations.mockResolvedValue([]);
    api.getMcpCommand.mockResolvedValue("db --mcp");
    render(<AutomationsTab active />);
    expect(await screen.findByText("Nessuna automazione.")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Aggiungi" }));
    expect(api.createAutomation).not.toHaveBeenCalled();
  });
});
