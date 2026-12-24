import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AiPage } from "./AiPage";

const { detectOpencode, detectSubq } = vi.hoisted(() => ({
  detectOpencode: vi.fn(),
  detectSubq: vi.fn(),
}));

vi.mock("../api/ai", () => ({
  approveReview: vi.fn(),
  cancelAiClassification: vi.fn(),
  detectOpencode,
  detectSubq,
  getResumableAiRun: vi.fn(() => Promise.resolve(null)),
  listAiRuns: vi.fn(() => Promise.resolve([])),
  listPendingReviews: vi.fn(() => Promise.resolve({ reviews: [], total: 0 })),
  pauseAiClassification: vi.fn(),
  rejectReview: vi.fn(),
  resumeAiClassification: vi.fn(),
  startAiClassification: vi.fn(),
}));
vi.mock("../platform", () => ({
  platform: { listen: vi.fn(() => Promise.resolve(() => {})) },
}));

function opencode(available: boolean) {
  return {
    available,
    installed: true,
    authenticated: available,
    models: [],
    selected_model: "",
    selected_effort: null,
    version: null,
    error: null,
  };
}

function page(active = true) {
  return (
    <AiPage
      active={active}
      onContactsChanged={() => {}}
      onReviewCount={() => {}}
      sharedDatabaseTotal={0}
    />
  );
}

const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(() => {
  vi.useFakeTimers();
  detectSubq.mockResolvedValue({ available: true, configured: true, model: "", error: null });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("AiPage availability checks", () => {
  it("never starts a second OpenCode check while one is running", async () => {
    detectOpencode.mockReturnValue(new Promise(() => {}));
    render(page());
    await advance(60_000);
    window.dispatchEvent(new Event("focus"));
    expect(detectOpencode).toHaveBeenCalledTimes(1);
    expect(detectSubq.mock.calls.length).toBeGreaterThan(10);
  });

  it("retries every 15 seconds until OpenCode is ready, then every 5 minutes", async () => {
    detectOpencode.mockResolvedValue(opencode(false));
    render(page());
    await advance(14_000);
    expect(detectOpencode).toHaveBeenCalledTimes(1);
    detectOpencode.mockResolvedValue(opencode(true));
    await advance(1_000);
    expect(detectOpencode).toHaveBeenCalledTimes(2);
    await advance(4 * 60_000);
    expect(detectOpencode).toHaveBeenCalledTimes(2);
    await advance(65_000);
    expect(detectOpencode).toHaveBeenCalledTimes(3);
  });

  it("checks again when the window regains focus and stops when the page is inactive", async () => {
    detectOpencode.mockResolvedValue(opencode(true));
    const view = render(page());
    await advance(1_000);
    window.dispatchEvent(new Event("focus"));
    await advance(0);
    expect(detectOpencode).toHaveBeenCalledTimes(2);
    view.rerender(page(false));
    window.dispatchEvent(new Event("focus"));
    await advance(10 * 60_000);
    expect(detectOpencode).toHaveBeenCalledTimes(2);
  });
});
