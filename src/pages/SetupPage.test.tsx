import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { SetupPage } from "./SetupPage";

const {
  detectOpencode,
  detectSubq,
  getSubqApiKey,
  setSubqApiKey,
  getContextdevApiKey,
  setContextdevApiKey,
  openExternal,
  onNavigate,
} = vi.hoisted(() => ({
  detectOpencode: vi.fn(),
  detectSubq: vi.fn(),
  getSubqApiKey: vi.fn(),
  setSubqApiKey: vi.fn(),
  getContextdevApiKey: vi.fn(),
  setContextdevApiKey: vi.fn(),
  openExternal: vi.fn(() => Promise.resolve()),
  onNavigate: vi.fn(),
}));

vi.mock("../api/ai", () => ({
  detectOpencode,
  detectSubq,
  getSubqApiKey,
  setSubqApiKey,
}));
vi.mock("../api/search", () => ({
  getContextdevApiKey,
  setContextdevApiKey,
}));
vi.mock("../platform", () => ({
  platform: { openExternal },
}));
vi.mock("../components/ui/toast", () => ({
  toast: { success: vi.fn(), error: vi.fn(), warning: vi.fn(), info: vi.fn() },
}));

function status(overrides: Record<string, unknown> = {}) {
  return {
    available: false,
    installed: false,
    authenticated: false,
    models: [],
    selected_model: "",
    selected_effort: null,
    version: null,
    error: null,
    ...overrides,
  };
}

function key(configured: boolean) {
  return { configured, from_env: false };
}

beforeEach(() => {
  vi.clearAllMocks();
  detectOpencode.mockResolvedValue(status());
  detectSubq.mockResolvedValue({
    available: false,
    configured: false,
    model: "subq-snap-1.3",
    error: null,
  });
  getSubqApiKey.mockResolvedValue(key(false));
  getContextdevApiKey.mockResolvedValue(key(false));
  setSubqApiKey.mockResolvedValue(key(true));
  setContextdevApiKey.mockResolvedValue(key(true));
});

afterEach(cleanup);

describe("SetupPage", () => {
  it("saves the SubQ key and moves to the OpenCode step", async () => {
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    const input = await screen.findByLabelText("Chiave API SubQ");
    await userEvent.type(input, "subq_test_key");
    await userEvent.click(screen.getByRole("button", { name: "Salva e continua" }));
    await waitFor(() => expect(setSubqApiKey).toHaveBeenCalledWith("subq_test_key"));
    expect(await screen.findByText("Passo 2 di 3")).toBeInTheDocument();
  });

  it("opens the official OpenCode installation page", async () => {
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    await screen.findByLabelText("Chiave API SubQ");
    await userEvent.click(screen.getByRole("button", { name: "Salta per ora" }));
    expect(await screen.findByText("Passo 2 di 3")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Apri l'installazione" }));
    expect(openExternal).toHaveBeenCalledWith("https://opencode.ai/v2/install");
  });

  it("shows the completed state and opens Cerca contatti", async () => {
    detectOpencode.mockResolvedValue(
      status({
        available: true,
        installed: true,
        authenticated: false,
        version: "2.4.5",
        models: [{ id: "opencode/big-pickle-free", variants: [] }],
      }),
    );
    detectSubq.mockResolvedValue({
      available: true,
      configured: true,
      model: "subq-snap-1.3",
      error: null,
    });
    getSubqApiKey.mockResolvedValue(key(true));
    getContextdevApiKey.mockResolvedValue(key(true));
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    expect(await screen.findByText("Puoi iniziare")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Apri Cerca contatti" }));
    expect(onNavigate).toHaveBeenCalledWith("search");
  });

  it("lets the context.dev step continue with free reads", async () => {
    detectOpencode.mockResolvedValue(status({ available: true, installed: true }));
    getSubqApiKey.mockResolvedValue(key(true));
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    expect(await screen.findByText(/200 letture gratuite al giorno/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Continua senza chiave" }));
    expect(await screen.findByText("Puoi iniziare")).toBeInTheDocument();
  });
});
