import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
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
    groups: [
      {
        category: { include: ["Parrocchie"], exclude: [] },
        subcategory: { include: [], exclude: [] },
        macroarea: { include: [], exclude: [] },
        regione: { include: [], exclude: [] },
        includeUnknownArea: false,
        excludeUnknownArea: false,
      },
    ],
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
  invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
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
          target: null,
          dailyLimit: 100,
          unlimited: false,
          perHour: 100,
          standing: null,
          factors: [],
        };
      case "list_email_campaigns":
        return [];
      case "sync_email_suppressions":
        return { checked: 0, added: 0, pushed: 0 };
      case "preview_campaign_audience":
        return { total: 120, byArea: [], sample: [], recentlyMailed: 0 };
      case "plan_email_campaign":
        return plan;
      case "change_email_audience":
        return {
          audience: {
            groups: plan.audience.groups.map((group) => ({
              ...group,
              macroarea: { include: [], exclude: ["Isole"] },
            })),
          },
          summary: "Parrocchie, tranne Isole",
        };
      case "save_email_draft":
        return { id: "c1", url: null, revision: 1, contentError: null };
      case "save_email_profile": {
        const profile = args?.profile as
          | { senderName?: string; senderEmail?: string; postalAddress?: string }
          | undefined;
        return {
          ...setup(true),
          sender: {
            name: profile?.senderName ?? sender.name,
            email: profile?.senderEmail ?? sender.email,
          },
          postalAddress: profile?.postalAddress ?? "Via Roma 1, Milano",
        };
      }
      case "format_email_html":
        return typeof args?.html === "string" ? args.html : "";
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
      case "preview_email_client":
        return {
          client: "gmail-web",
          label: "Gmail",
          family: "Gmail",
          device: "desktop",
          theme: "light",
          mobile: false,
          html: "<p>Ciao</p>",
          severity: "warning",
          issues: ["css-border-radius"],
          notes: ["Angoli squadrati"],
          hints: ["Gmail does not support border-radius"],
        };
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

  it("keeps a DOCX layout and sends it to an uploaded list", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    const list = { id: "l1", name: "risposte.csv", skipRecent: true };
    const layout = '<h1 style="color:#c00000">Proposta</h1><p>Testo della proposta</p>';
    const original = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "extract_email_document") {
        return { name: "proposta.docx", kind: "layout", content: layout };
      }
      if (command === "load_email_recipients") return list;
      if (command === "plan_email_campaign") {
        return { ...plan, html: args?.message, audience: { ...plan.audience, list } };
      }
      if (command === "preview_campaign_audience") {
        return {
          total: 8,
          byArea: [],
          sample: [],
          recentlyMailed: 2,
          list: { uploaded: 11, blacklisted: 1, pec: 0, recent: 2, inDatabase: 3 },
        };
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    vi.mocked(open).mockResolvedValue(["risposte.csv"] as never);
    await userEvent.click(await screen.findByRole("button", { name: "Carica elenco" }));
    expect(await screen.findByText("risposte.csv")).toBeVisible();
    vi.mocked(open).mockResolvedValue("proposta.docx" as never);
    await userEvent.click(screen.getByRole("button", { name: "Carica proposta" }));
    expect(await screen.findByText("Testo della proposta")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "plan_email_campaign",
        expect.objectContaining({ message: layout, keepLayout: true, recipients: list }),
      ),
    );
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    expect(await screen.findByText(/11 indirizzi nell'elenco/)).toBeVisible();
    await userEvent.click(screen.getByRole("checkbox", { name: /Salta 2 già contattati/ }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_campaign_audience", {
        audience: expect.objectContaining({ list: { ...list, skipRecent: false } }),
      }),
    );
    await userEvent.click(await screen.findByRole("button", { name: "Togli elenco" }));
    expect(screen.getByText("Parrocchie")).toBeVisible();
  });

  beforeEach(() => {
    invoke.mockReset();
    localStorage.clear();
  });

  afterEach(cleanup);

  it("asks who signs the emails before composing", async () => {
    backend({ withSender: false });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    expect(await screen.findByRole("button", { name: "Apri Impostazioni" })).toBeVisible();
    expect(screen.queryByLabelText("A chi la mandi")).not.toBeInTheDocument();
  });

  it("shows the Nightmail score once the draft is checked", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(await screen.findByRole("img", { name: "Voto Nightmail A, 92 su 100" })).toBeVisible();
  });

  it("renames the campaign from the header", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    const name = screen.getByLabelText("Nome campagna");
    expect(name).toHaveValue(plan.name);
    await userEvent.clear(name);
    await userEvent.type(name, "Salesiani senza isole");
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_draft", {
        draft: expect.objectContaining({ name: "Salesiani senza isole" }),
      }),
    );
  });

  it("keeps the sender fixed and edits the postal address inline", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(screen.getByText("Sergio Procopio")).toBeVisible();
    expect(screen.queryByLabelText("Nome mittente")).not.toBeInTheDocument();
    const postal = screen.getByLabelText("Indirizzo postale");
    await userEvent.clear(postal);
    await userEvent.type(postal, "Via Verdi 2, Roma");
    await userEvent.tab();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_profile", {
        profile: expect.objectContaining({ postalAddress: "Via Verdi 2, Roma" }),
      }),
    );
  });

  it("explains a failed check instead of waiting forever", async () => {
    backend({ checkError: "Manca il mittente: scegli chi firma le email." });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(await screen.findByText("Manca il mittente: scegli chi firma le email.")).toBeVisible();
    expect(screen.getByRole("img", { name: "Voto non disponibile" })).toBeVisible();
  });

  it("has no improve-everything shortcut but keeps the AI edit bar", async () => {
    backend({ findings: [{ ...finding, severity: "warning", fixable: true }] });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByRole("img", { name: /Voto Nightmail/ });
    expect(screen.queryByRole("button", { name: /Sistema con/ })).not.toBeInTheDocument();
    expect(screen.queryByLabelText("Vista")).not.toBeInTheDocument();
    expect(screen.getByRole("radiogroup", { name: "Programma" })).toBeVisible();
    expect(screen.getByRole("radiogroup", { name: "Schermo" })).toBeVisible();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_email_client", {
        campaignId: "c1",
        client: "gmail-web",
        device: "desktop",
        theme: "light",
      }),
    );
    expect(screen.queryByRole("button", { name: "Migliora con l'IA" })).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Modifica da chiedere all'IA"), "accorcia");
    const apply = screen.getByRole("button", { name: "Applica" });
    await waitFor(() => expect(apply).toBeEnabled());
    await userEvent.click(apply);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "revise_email_campaign",
        expect.objectContaining({
          input: expect.objectContaining({ campaignId: "c1", instruction: "accorcia" }),
        }),
      ),
    );
  });

  it("shows gradual, custom and unlimited pacing with estimates", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    const gradual = screen.getByRole("radio", { name: /Graduale/ });
    expect(gradual).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText("100 email al giorno")).toBeVisible();
    expect(await screen.findByText("≈ 2 giorni")).toBeVisible();
    const speed = screen.getByRole("radiogroup", { name: "Velocità di invio" });
    expect(speed).toBeVisible();
    const custom = screen.getByRole("radio", { name: /Personalizzato/ });
    await userEvent.click(custom);
    expect(custom).toHaveAttribute("aria-checked", "true");
    const cap = screen.getByLabelText("Al giorno");
    expect(cap).toHaveValue(1000);
    await userEvent.clear(cap);
    await userEvent.type(cap, "500");
    expect(await screen.findByText("≈ 1 giorno")).toBeVisible();
    const unlimited = screen.getByRole("radio", { name: /Senza limiti/ });
    expect(unlimited).toHaveTextContent("Sconsigliato");
    expect(screen.getByText("≈ 2 ore")).toBeVisible();
    await userEvent.click(within(speed).getByRole("radio", { name: "Molto lenta" }));
    expect(await screen.findByText("≈ 6 ore")).toBeVisible();
    expect(screen.getByText("≈ 20 email all'ora")).toBeVisible();
  });

  it("puts Prova next to Invia and keeps Indietro on its own", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    const back = screen.getByRole("button", { name: "Indietro" });
    const prova = screen.getByRole("button", { name: "Prova" });
    const invia = screen.getByRole("button", { name: /Invia a/ });
    expect(back.closest(".email-studio-nav-left")).not.toBeNull();
    expect(back.querySelector("svg")).not.toBeNull();
    expect(prova.closest(".email-studio-nav-right")).not.toBeNull();
    expect(invia.closest(".email-studio-nav-right")).not.toBeNull();
  });

  it("changes the audience with a short instruction without rewriting the email", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    await userEvent.type(screen.getByLabelText("Cambia destinatari"), "niente isole");
    await userEvent.click(screen.getByRole("button", { name: "Cambia" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "change_email_audience",
        expect.objectContaining({
          input: expect.objectContaining({
            instruction: "niente isole",
            audience: plan.audience,
          }),
        }),
      ),
    );
    expect(await screen.findByText("Isole")).toBeVisible();
    expect(screen.getByText("tranne")).toBeVisible();
    expect(invoke.mock.calls.filter(([command]) => command === "plan_email_campaign")).toHaveLength(
      1,
    );
  });

  it("shows separate filter groups and explicit unknown-area chips", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    const original = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "change_email_audience") {
        return {
          audience: {
            groups: [
              {
                category: { include: [], exclude: [] },
                subcategory: { include: ["Salesiani"], exclude: [] },
                macroarea: { include: ["Nord"], exclude: [] },
                regione: { include: [], exclude: [] },
                includeUnknownArea: true,
                excludeUnknownArea: false,
              },
              {
                category: { include: [], exclude: [] },
                subcategory: { include: ["Primaria"], exclude: [] },
                macroarea: { include: [], exclude: [] },
                regione: { include: [], exclude: [] },
                includeUnknownArea: false,
                excludeUnknownArea: true,
              },
            ],
          },
          summary: "Salesiani · Nord + senza zona; Primaria, tranne senza zona",
        };
      }
      return original?.(command, args);
    });
    await userEvent.type(
      screen.getByLabelText("Cambia destinatari"),
      "salesiani del nord e primarie",
    );
    await userEvent.click(screen.getByRole("button", { name: "Cambia" }));
    expect(await screen.findByText("Gruppo 1")).toBeVisible();
    expect(screen.getByText("Gruppo 2")).toBeVisible();
    expect(screen.getByText("Salesiani")).toBeVisible();
    expect(screen.getByText("Primaria")).toBeVisible();
    expect(screen.getByText("Nord")).toBeVisible();
    expect(screen.getByText("Anche senza zona")).toBeVisible();
    expect(screen.getByText("Senza zona")).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Togli senza zona" }));
    expect(screen.queryByText("Senza zona")).not.toBeInTheDocument();
  });

  it("shows the negative outcomes of a sent campaign", async () => {
    backend();
    const original = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_email_campaigns") {
        return [
          {
            id: "c2",
            name: "Campagna inviata",
            state: "done",
            url: null,
            subject: "Oggetto",
            recipients: 10,
            counts: {
              delivered: 8,
              bounced: 1,
              complained: 1,
              delayed: 1,
              rejected: 1,
              suppressed: 1,
            },
            createdAt: null,
            finishAt: null,
            waiting: null,
            pauseReason: null,
            error: null,
            eligible: null,
            skipped: null,
            verdict: null,
            advice: null,
            planDays: null,
            pacing: null,
            stats: {
              accepted: 10,
              delivered: 8,
              bounced: 1,
              complained: 1,
              opened: 0,
              clicked: 0,
              tracking: true,
              deliveryRate: 0.8,
              bounceRate: 0.1,
              complaintRate: 0.1,
              openRate: 0,
              clickRate: 0,
            },
            heldBack: null,
            guard: null,
          },
        ];
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    expect(await screen.findByText(/Rimbalzate 1/)).toBeVisible();
    expect(screen.getByText(/Segnalate come spam 1/)).toBeVisible();
    expect(screen.getByText(/Rimandate 1/)).toBeVisible();
    expect(screen.getByText(/Rifiutate 1/)).toBeVisible();
    expect(screen.getByText(/Bloccate 1/)).toBeVisible();
  });

  it("opens the HTML in the preview instead of a hidden panel", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("button", { name: "HTML" }));
    expect(await screen.findByRole("group", { name: "Codice HTML" })).toBeVisible();
    expect(screen.getByRole("button", { name: "Formatta" })).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Anteprima" }));
    expect(await screen.findByRole("radiogroup", { name: "Programma" })).toBeVisible();
  });

  it("shows only the devices and themes a mail app supports", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByRole("img", { name: /Voto Nightmail/ });
    const screens = screen.getByRole("radiogroup", { name: "Schermo" });
    expect(within(screens).getByRole("radio", { name: "Computer" })).toBeVisible();
    expect(within(screens).getByRole("radio", { name: "Telefono" })).toBeVisible();
    expect(screen.queryByRole("radiogroup", { name: "Tema" })).not.toBeInTheDocument();
    await userEvent.click(within(screens).getByRole("radio", { name: "Telefono" }));
    expect(screen.getByRole("radiogroup", { name: "Tema" })).toBeVisible();
    await userEvent.click(screen.getByRole("radio", { name: "Samsung" }));
    expect(within(screens).getByRole("radio", { name: "Telefono" })).toBeVisible();
    expect(within(screens).queryByRole("radio", { name: "Computer" })).not.toBeInTheDocument();
    expect(screen.getByRole("radiogroup", { name: "Tema" })).toBeVisible();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_email_client", {
        campaignId: "c1",
        client: "samsung-email",
        device: "mobile",
        theme: "light",
      }),
    );
  });

  it("keeps the email open when switching page and back", async () => {
    backend();
    const { rerender } = render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByRole("img", { name: /Voto Nightmail/ });
    rerender(<EmailPage active={false} onContactsChanged={() => undefined} />);
    rerender(<EmailPage active onContactsChanged={() => undefined} />);
    expect(screen.getByLabelText("Nome campagna")).toHaveValue(plan.name);
    expect(invoke.mock.calls.filter(([command]) => command === "discard_email_draft")).toHaveLength(
      0,
    );
  });

  it("restores the open email after the app restarts", async () => {
    backend();
    const first = render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByRole("img", { name: /Voto Nightmail/ });
    first.unmount();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    expect(await screen.findByLabelText("Nome campagna")).toHaveValue(plan.name);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_draft", {
        draft: expect.objectContaining({ id: "c1" }),
      }),
    );
  });
});
