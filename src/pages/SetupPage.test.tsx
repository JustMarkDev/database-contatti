import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { SetupPage } from "./SetupPage";

const {
  detectOpencode,
  detectTypesafe,
  getTypesafeApiKey,
  setTypesafeApiKey,
  getContextdevApiKey,
  setContextdevApiKey,
  openExternal,
  onNavigate,
} = vi.hoisted(() => ({
  detectOpencode: vi.fn(),
  detectTypesafe: vi.fn(),
  getTypesafeApiKey: vi.fn(),
  setTypesafeApiKey: vi.fn(),
  getContextdevApiKey: vi.fn(),
  setContextdevApiKey: vi.fn(),
  openExternal: vi.fn(() => Promise.resolve()),
  onNavigate: vi.fn(),
}));

vi.mock("../api/ai", () => ({
  detectOpencode,
  detectTypesafe,
  getTypesafeApiKey,
  setTypesafeApiKey,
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
  detectTypesafe.mockResolvedValue({
    available: false,
    configured: false,
    model: "jev",
    error: null,
  });
  getTypesafeApiKey.mockResolvedValue(key(false));
  getContextdevApiKey.mockResolvedValue(key(false));
  setTypesafeApiKey.mockResolvedValue(key(true));
  setContextdevApiKey.mockResolvedValue(key(true));
});

afterEach(cleanup);

describe("SetupPage", () => {
  it("saves the TypeSafe key and moves to the OpenCode step", async () => {
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    const input = await screen.findByLabelText("Chiave API TypeSafe");
    await userEvent.type(input, "jev_test_key");
    await userEvent.click(screen.getByRole("button", { name: "Salva e continua" }));
    await waitFor(() => expect(setTypesafeApiKey).toHaveBeenCalledWith("jev_test_key"));
    expect(await screen.findByText("Passo 2 di 3")).toBeInTheDocument();
  });

  it("opens the official OpenCode installation page", async () => {
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    await screen.findByLabelText("Chiave API TypeSafe");
    await userEvent.click(screen.getByRole("button", { name: "Salta per ora" }));
    expect(await screen.findByText("Passo 2 di 3")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Apri l'installazione" }));
    expect(openExternal).toHaveBeenCalledWith("https://opencode.ai/v2/install");
  });

  it("shows the completed state and opens Cerca lead", async () => {
    detectOpencode.mockResolvedValue(
      status({
        available: true,
        installed: true,
        authenticated: false,
        version: "2.4.5",
        models: [{ id: "opencode/big-pickle-free", variants: [] }],
      }),
    );
    detectTypesafe.mockResolvedValue({
      available: true,
      configured: true,
      model: "jev",
      error: null,
    });
    getTypesafeApiKey.mockResolvedValue(key(true));
    getContextdevApiKey.mockResolvedValue(key(true));
    render(<SetupPage active={true} onNavigate={onNavigate} />);
    expect(await screen.findByText("Puoi iniziare")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Apri Cerca lead" }));
    expect(onNavigate).toHaveBeenCalledWith("search");
  });
});
