import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { EmailPage } from "./EmailPage";

const invoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));

const sender = { name: "Sergio Procopio", email: "info@sergioprocopio.it" };

function setup(withSender: boolean) {
  return {
    keyConfigured: true,
    keyFromEnv: true,
    workspaceName: "Prova",
    postalAddress: withSender ? "Via Roma 1, Milano" : null,
    domains: [{ name: "sergioprocopio.it", ready: true, sending: "verified" }],
    sender: withSender ? sender : null,
    ready: withSender,
    problem: withSender ? null : "Scegli il mittente",
  };
}

const plan = {
  audience: {
    category: { include: ["Parrocchie"], exclude: [] },
    subcategory: { include: [], exclude: [] },
    macroarea: { include: [], exclude: [] },
    regione: { include: [], exclude: [] },
    includeUnknownArea: false,
  },
  name: "La valigia di S. Francesco",
  subject: "Uno spettacolo per i giovani",
  previewText: "Una proposta per le feste",
  html: "<p>Ciao</p>",
  summary: "Parrocchie",
};

const finding = {
  ruleId: "spam-words",
  severity: "warning",
  title: "Parole da spam",
  fix: "Togli «gratis»",
  area: "Testo",
  fixable: true,
  hint: "Remove spammy wording",
};

function backend({
  withSender = true,
  checkError = null,
  findings = [],
}: { withSender?: boolean; checkError?: string | null; findings?: (typeof finding)[] } = {}) {
  invoke.mockImplementation(async (command: string) => {
    switch (command) {
      case "get_email_setup":
        return setup(withSender);
      case "get_sender_status":
        return {
          warmingUp: false,
          sent: 0,
          needed: 0,
          score: 90,
          grade: "A",
          estimate: null,
          dailyLimit: null,
          unlimited: true,
          perHour: null,
          standing: null,
          factors: [],
        };
      case "list_email_campaigns":
        return [];
      case "sync_email_suppressions":
        return { checked: 0, added: 0, pushed: 0 };
      case "preview_campaign_audience":
        return { total: 120, unknownArea: 0, byArea: [], sample: [], recentlyMailed: 0 };
      case "plan_email_campaign":
        return plan;
      case "save_email_draft":
        return { id: "c1", url: null, revision: 1, contentError: null };
      case "review_email_draft":
        return {
          html: "<p>Ciao</p>",
          text: "Ciao",
          checkError,
          check: checkError
            ? null
            : {
                score: 92,
                grade: "A",
                categories: [{ id: "content", label: "Contenuto", score: 70, weight: 30 }],
                findings,
              },
        };
      case "preview_email_clients":
        return [
          {
            client: "outlook-web",
            label: "Outlook",
            mobile: false,
            html: "<p>Ciao</p>",
            severity: "warning",
            notes: ["Angoli squadrati"],
            hints: ["Outlook does not support border-radius"],
          },
        ];
      case "revise_email_campaign":
        return { subject: "Nuovo", previewText: "Anteprima", html: "<p>Meglio</p>", changes: [] };
      default:
        return null;
    }
  });
}

async function prepare() {
  await userEvent.type(await screen.findByLabelText("A chi la mandi"), "parrocchie");
  await userEvent.type(screen.getByLabelText("Cosa vuoi dire"), "Nuovo spettacolo");
  await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
}

describe("EmailPage", () => {
  it("carica una proposta HTML e la usa come sorgente", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValue("proposta.html" as never);
    const original = invoke.getMockImplementation();
    let sentMessage: string | null = null;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "extract_email_document") {
        return {
          name: "proposta.html",
          kind: "html",
          content: "<h1>Proposta</h1><p>Testo della proposta</p>",
        };
      }
      if (command === "plan_email_campaign") {
        sentMessage = typeof args?.message === "string" ? args.message : "";
        return plan;
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.type(await screen.findByLabelText("A chi la mandi"), "parrocchie");
    await userEvent.click(await screen.findByRole("button", { name: "Carica proposta" }));
    expect(await screen.findByText("Proposta")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
    await waitFor(() => expect(sentMessage).toContain("Testo della proposta"));
    expect(sentMessage).not.toContain("Destinatari:");
  });

  beforeEach(() => {
    invoke.mockReset();
    localStorage.clear();
  });

  afterEach(cleanup);

  it("asks who signs the emails before composing", async () => {
    backend({ withSender: false });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    expect(await screen.findByRole("heading", { name: "Chi firma le email" })).toBeVisible();
    expect(screen.queryByLabelText("A chi la mandi")).not.toBeInTheDocument();
  });

  it("shows the Nightmail score once the draft is checked", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(await screen.findByRole("img", { name: "Voto Nightmail A, 92 su 100" })).toBeVisible();
    expect(await screen.findByText("Pronta da inviare.")).toBeVisible();
  });

  it("explains a failed check instead of waiting forever", async () => {
    backend({ checkError: "Manca il mittente: scegli chi firma le email." });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(await screen.findByText("Manca il mittente: scegli chi firma le email.")).toBeVisible();
    expect(screen.getByRole("img", { name: "Voto non disponibile" })).toBeVisible();
  });

  it("improves everything with a single Migliora button", async () => {
    backend({ findings: [{ ...finding, severity: "info", fixable: false }] });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByText("Pronta da inviare.");
    expect(screen.queryByRole("button", { name: /Sistema con/ })).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Vista")).not.toBeInTheDocument();
    expect(screen.getByRole("radiogroup", { name: "Schermo" })).toBeVisible();
    expect(screen.getByRole("radiogroup", { name: "Tema" })).toBeVisible();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_email_clients", {
        campaignId: "c1",
        dark: false,
      }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Migliora" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "revise_email_campaign",
        expect.objectContaining({
          input: expect.objectContaining({
            polish: true,
            problems: expect.arrayContaining([
              "Parole da spam: Remove spammy wording",
              "Voce «Contenuto» del voto: 70/100, da alzare",
              "Outlook does not support border-radius",
            ]),
          }),
        }),
      ),
    );
  });

  it("keeps the email open when switching page and back", async () => {
    backend();
    const { rerender } = render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByText("Pronta da inviare.");
    rerender(<EmailPage active={false} onContactsChanged={() => undefined} />);
    rerender(<EmailPage active onContactsChanged={() => undefined} />);
    expect(screen.getByRole("heading", { name: plan.name })).toBeVisible();
    expect(invoke.mock.calls.filter(([command]) => command === "discard_email_draft")).toHaveLength(
      0,
    );
  });

  it("restores the open email after the app restarts", async () => {
    backend();
    const first = render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByText("Pronta da inviare.");
    first.unmount();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    expect(await screen.findByRole("heading", { name: plan.name })).toBeVisible();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_draft", {
        draft: expect.objectContaining({ id: "c1" }),
      }),
    );
  });
});
