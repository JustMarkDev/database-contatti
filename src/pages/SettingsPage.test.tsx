import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { detectOpencode } from "../api/ai";
import { loadOpenCodePrefs, saveOpenCodePrefs } from "../features/opencodePrefs";
import { SettingsPage } from "./SettingsPage";

const { appVersion } = vi.hoisted(() => ({ appVersion: vi.fn() }));

vi.mock("../platform", () => ({
  platform: {
    appVersion,
    saveFile: vi.fn(),
    openFiles: vi.fn(),
  },
}));

vi.mock("../api/ai", () => ({
  detectOpencode: vi.fn(() => Promise.resolve(null)),
  detectSubq: vi.fn(() => Promise.resolve(null)),
  getSubqApiKey: vi.fn(() => Promise.resolve(null)),
  setSubqApiKey: vi.fn(),
}));
vi.mock("../api/backup", () => ({
  exportDatabaseBackup: vi.fn(),
  importDatabaseBackup: vi.fn(),
}));
vi.mock("../api/blacklist", () => ({ clearBlacklist: vi.fn() }));
vi.mock("../api/agentTasks", () => ({
  getMcpCommand: vi.fn(() => Promise.resolve('"C:\\App\\Database Contatti.exe" --mcp')),
  syncAutomationPrefs: vi.fn(() => Promise.resolve()),
}));
vi.mock("../api/contacts", () => ({
  clearContacts: vi.fn(),
  refreshDashboard: vi.fn(),
}));
vi.mock("../api/search", () => ({
  getContextdevApiKey: vi.fn(() => Promise.resolve(null)),
  getContextdevUsageHistory: vi.fn(() => Promise.resolve(null)),
  getContextdevSettings: vi.fn(() => Promise.resolve(null)),
  getContextdevUsage: vi.fn(() => Promise.resolve(null)),
  setContextdevApiKey: vi.fn(),
  setContextdevSettings: vi.fn(),
}));
vi.mock("../api/email", () => ({
  getEmailSetup: vi.fn(() =>
    Promise.resolve({
      keyConfigured: true,
      keyFromEnv: false,
      workspaceName: "Prova",
      postalAddress: "Via Roma 1, Milano",
      domains: [{ name: "sergioprocopio.it", ready: true, sending: "verified", dmarc: null }],
      sender: { name: "Sergio Procopio", email: "info@sergioprocopio.it" },
      ready: true,
      problem: null,
    }),
  ),
  setNightmailApiKey: vi.fn(),
  saveEmailProfile: vi.fn(),
}));

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  appVersion.mockResolvedValue("1.2.3");
});

describe("SettingsPage", () => {
  it("shows the running application version in the header", async () => {
    render(
      <SettingsPage
        active
        busy={false}
        setBusy={vi.fn()}
        onSummary={vi.fn()}
        onBlacklistCount={vi.fn()}
      />,
    );

    expect(await screen.findByText("v1.2.3")).toBeInTheDocument();
    expect(await screen.findByLabelText("Comando MCP")).toHaveTextContent(
      '"C:\\App\\Database Contatti.exe" --mcp',
    );
    expect(screen.queryByRole("tab", { name: "Automazioni" })).not.toBeInTheDocument();
    expect(screen.getByLabelText("Versione applicazione 1.2.3")).toBeInTheDocument();
  });

  it("keeps the chosen model and effort when the model is not listed", async () => {
    const chosen = { model: "opencode-go/deepseek-v4.1-flash", effort: "max" };
    saveOpenCodePrefs(chosen);
    vi.mocked(detectOpencode).mockResolvedValueOnce({
      available: true,
      installed: true,
      authenticated: false,
      models: [{ id: "opencode/altro", variants: ["low"] }],
      selected_model: "opencode/altro",
      selected_effort: null,
      version: "2.0.18",
      error: null,
    });
    render(
      <SettingsPage
        active
        busy={false}
        setBusy={vi.fn()}
        onSummary={vi.fn()}
        onBlacklistCount={vi.fn()}
      />,
    );
    expect(await screen.findByText(/deepseek-v4\.1-flash/)).toBeInTheDocument();
    expect(loadOpenCodePrefs()).toEqual(chosen);
    localStorage.clear();
  });

  it("shows Nightmail and the default sender in settings", async () => {
    render(
      <SettingsPage
        active
        busy={false}
        setBusy={vi.fn()}
        onSummary={vi.fn()}
        onBlacklistCount={vi.fn()}
      />,
    );

    expect(await screen.findByRole("group", { name: "Nightmail" })).toBeVisible();
    expect(await screen.findByLabelText("Email mittente")).toHaveValue("info@sergioprocopio.it");
    expect(screen.getByRole("button", { name: "Salva mittente" })).toBeVisible();
    expect(screen.getByText(/risposte tornano allo stesso indirizzo/)).toBeVisible();
  });
});
