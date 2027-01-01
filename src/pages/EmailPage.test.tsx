import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { scoreReasons } from "../components/EmailPreview";
import type { CheckFinding, ContentCheck } from "../types";
import { EmailPage } from "./EmailPage";

const invoke = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({ invoke: (...args: unknown[]) => invoke(...args) }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn(), save: vi.fn() }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("../components/ui/confirm-dialog", () => ({ confirmDialog: async () => true }));
vi.mock("../features/htmlLayout", async (original) => ({
  ...(await original<object>()),
  readHtmlLayout: vi.fn(async (page: string) => ({
    page,
    html: '<section data-background="#003366"><h1>Proposta</h1></section><p>Testo della proposta</p>',
    title: "Concerto di Natale",
    previewText: "Vieni con noi",
  })),
}));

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
        contactKind: { include: [], exclude: [] },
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

const finding: CheckFinding = {
  ruleId: "spam-words",
  category: "content",
  severity: "warning",
  title: "Parole da spam",
  area: "Testo",
  fixable: true,
  hint: "Remove spammy wording",
};

function backend({
  withSender = true,
  checkError = null,
  findings = [],
}: { withSender?: boolean; checkError?: string | null; findings?: CheckFinding[] } = {}) {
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
      case "change_email_audience": {
        const input = args?.input as
          | { audience?: { list?: unknown; combine?: boolean } }
          | undefined;
        const list = input?.audience?.list;
        return {
          audience: {
            groups: plan.audience.groups.map((group) => ({
              ...group,
              macroarea: { include: [], exclude: ["Isole"] },
            })),
            ...(list ? { list, combine: input?.audience?.combine ?? true } : {}),
          },
          summary: "Parrocchie, tranne Isole",
        };
      }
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

function pending<T>() {
  let resolve: (value: T) => void = () => undefined;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve: (value: T) => resolve(value) };
}

async function prepare() {
  await userEvent.type(await screen.findByLabelText("A chi la mandi"), "parrocchie");
  await userEvent.type(screen.getByLabelText("Cosa vuoi dire"), "Nuovo spettacolo");
  await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
}

describe("EmailPage", () => {
  it("shows an HTML proposal as it is and opens it without waiting for the AI", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValue("proposta.html" as never);
    const original = invoke.getMockImplementation();
    const answer = pending<typeof plan>();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "extract_email_document") {
        return {
          name: "proposta.html",
          kind: "html",
          content:
            '<style>h1{color:#fff}</style><script>alert(1)</script><h1>Proposta</h1><img src="https://a.test/logo.png"><div style="width:300px;height:120px;background-image:url(https://a.test/sfondo.png)" aria-label="Sfondo"></div>',
        };
      }
      if (command === "fetch_email_image") return "data:image/png;base64,AAAA";
      if (command === "import_email_images") return { html: args?.html, images: [], dropped: 0 };
      if (command === "plan_email_campaign") return answer.promise;
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.type(await screen.findByLabelText("A chi la mandi"), "parrocchie");
    await userEvent.click(await screen.findByRole("button", { name: "Carica proposta" }));
    const page = await screen.findByTitle("Anteprima della proposta");
    expect(page).toHaveAttribute("sandbox", "");
    expect(page.getAttribute("srcdoc")).toContain("h1{color:#fff}");
    expect(page.getAttribute("srcdoc")).toContain("data:image/png;base64,AAAA");
    expect(page.getAttribute("srcdoc")).toMatch(
      /background-image:url\((?:&quot;|")?data:image\/png;base64,AAAA/,
    );
    expect(page.getAttribute("srcdoc")).not.toContain("alert(1)");
    expect(invoke).toHaveBeenCalledWith("fetch_email_image", { url: "https://a.test/sfondo.png" });

    await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
    expect(await screen.findByText(/L'IA sta scrivendo l'oggetto/)).toBeVisible();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "change_email_audience",
        expect.objectContaining({
          input: expect.objectContaining({ instruction: "parrocchie" }),
        }),
      ),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "plan_email_campaign",
        expect.objectContaining({
          audience: expect.objectContaining({
            groups: [expect.objectContaining({ macroarea: { include: [], exclude: ["Isole"] } })],
          }),
        }),
      ),
    );
    const subject = screen.getByLabelText("Oggetto");
    expect(subject).not.toHaveValue("");
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_draft", {
        draft: expect.objectContaining({
          html: expect.stringContaining('data-background="#003366"'),
        }),
      }),
    );
    await userEvent.clear(subject);
    await userEvent.type(subject, "Scritto a mano");

    answer.resolve({ ...plan, html: "<p>Riscritta</p>" });
    await waitFor(() => expect(screen.getByLabelText("Nome campagna")).toHaveValue(plan.name));
    expect(screen.queryByText(/L'IA sta scrivendo l'oggetto/)).not.toBeInTheDocument();
    expect(subject).toHaveValue("Scritto a mano");
    const drafts = invoke.mock.calls.filter(([command]) => command === "save_email_draft");
    expect(JSON.stringify(drafts)).not.toContain("Riscritta");
    await userEvent.click(screen.getByRole("tab", { name: /Invia/ }));
    expect(await screen.findByText("Parrocchie")).toBeVisible();
  });

  it("asks for the folder when the photos of a proposal are missing", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValueOnce("C:/a/proposta.html" as never);
    vi.mocked(open).mockResolvedValueOnce("C:/foto" as never);
    const original = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "extract_email_document") {
        return {
          name: "proposta.html",
          kind: "html",
          content: '<h1>Ciao</h1><img src="../f.jpg">',
        };
      }
      if (command === "read_proposal_file") {
        return args?.folder === "C:/foto"
          ? { kind: "image", content: "data:image/png;base64,AAAA" }
          : null;
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.click(await screen.findByRole("button", { name: "Carica proposta" }));
    expect(await screen.findByText(/Manca 1 immagine: f\.jpg/)).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Scegli la cartella" }));
    await waitFor(() => expect(screen.queryByText(/Manca 1 immagine/)).not.toBeInTheDocument());
    expect(screen.getByTitle("Anteprima della proposta").getAttribute("srcdoc")).toContain(
      "data:image/png;base64,AAAA",
    );
  });

  it("drops a late AI answer once the draft is thrown away", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValue("proposta.docx" as never);
    const original = invoke.getMockImplementation();
    const answer = pending<typeof plan>();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "extract_email_document") {
        return { name: "proposta.docx", kind: "layout", content: "<h1>Proposta</h1>" };
      }
      if (command === "plan_email_campaign") return answer.promise;
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.type(await screen.findByLabelText("A chi la mandi"), "parrocchie");
    await userEvent.click(await screen.findByRole("button", { name: "Carica proposta" }));
    await screen.findByText("Proposta");
    await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
    await userEvent.click(await screen.findByRole("button", { name: "Elimina bozza" }));
    expect(await screen.findByLabelText("A chi la mandi")).toBeVisible();
    answer.resolve(plan);
    await answer.promise;
    expect(screen.queryByLabelText("Nome campagna")).not.toBeInTheDocument();
  });

  it("puts several lists and the database together from the first screen", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValue(["a.csv"] as never);
    const original = invoke.getMockImplementation();
    const first = { id: "l1", name: "a.csv", skipRecent: true };
    const both = { id: "l2", name: "a.csv + b.csv", skipRecent: true };
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "load_email_recipients") return args?.base ? both : first;
      if (command === "plan_email_campaign") {
        return { ...plan, audience: { ...plan.audience, list: both, combine: true } };
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.click(await screen.findByRole("button", { name: "Carica elenco" }));
    await userEvent.click(await screen.findByRole("button", { name: "Aggiungi elenco" }));
    expect(await screen.findByText("a.csv + b.csv")).toBeVisible();
    expect(invoke).toHaveBeenCalledWith("load_email_recipients", {
      paths: ["a.csv"],
      base: first,
    });
    await prepare();
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "plan_email_campaign",
        expect.objectContaining({ recipients: both, combine: true }),
      ),
    );
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    expect(await screen.findByText("Parrocchie")).toBeVisible();
    expect(screen.getByRole("button", { name: "Aggiungi elenco" })).toBeVisible();
    await userEvent.click(screen.getByRole("button", { name: "Togli elenco" }));
    expect(screen.getByText("Parrocchie")).toBeVisible();
  });

  it("adds personal contacts and parishes from the first screen next to an uploaded list", async () => {
    backend();
    const { open } = await import("@tauri-apps/plugin-dialog");
    vi.mocked(open).mockResolvedValue(["a.csv"] as never);
    const list = { id: "l1", name: "a.csv", skipRecent: true };
    const [group] = plan.audience.groups;
    const personal = {
      ...group,
      category: { include: [], exclude: [] },
      contactKind: { include: ["personale"], exclude: [] },
    };
    const parishes = {
      ...group,
      contactKind: { include: [], exclude: [] },
      macroarea: { include: ["Nord"], exclude: [] },
    };
    const original = invoke.getMockImplementation();
    const seen: string[] = [];
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "load_email_recipients") return list;
      if (command === "change_email_audience") {
        const input = args?.input as {
          instruction: string;
          audience: { groups: unknown[]; list?: unknown; combine?: boolean };
        };
        seen.push(input.instruction);
        return {
          audience: {
            groups: input.instruction.includes("parrocchie") ? [personal, parishes] : [personal],
            list,
            combine: true,
          },
          summary: input.instruction.includes("parrocchie")
            ? "Elenco caricato: a.csv; Contatti personali; Parrocchie · Nord"
            : "Elenco caricato: a.csv; Contatti personali",
        };
      }
      if (command === "plan_email_campaign") {
        return { ...plan, audience: args?.audience ?? plan.audience };
      }
      if (command === "preview_campaign_audience") {
        return { total: 70, byArea: [], sample: [], recentlyMailed: 0, personal: 11 };
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await userEvent.click(await screen.findByRole("button", { name: "Carica elenco" }));
    expect(screen.queryByRole("button", { name: "+ Contatti personali" })).not.toBeInTheDocument();
    const who = screen.getByLabelText("A chi la mandi");
    const add = screen.getByRole("button", { name: "Aggiungi" });
    expect(add).toBeDisabled();
    await userEvent.type(who, "aggiungi contatti personali");
    await userEvent.click(add);
    expect(await screen.findByRole("button", { name: "Togli Contatto personale" })).toBeVisible();
    expect(who).toHaveValue("");
    await userEvent.type(who, "aggiungi le parrocchie del nord{Enter}");
    expect(await screen.findByRole("button", { name: "Togli Nord" })).toBeVisible();
    expect(seen).toEqual(["aggiungi contatti personali", "aggiungi le parrocchie del nord"]);
    await userEvent.type(screen.getByLabelText("Cosa vuoi dire"), "Nuovo spettacolo");
    await userEvent.click(screen.getByRole("button", { name: "Prepara l'email" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "plan_email_campaign",
        expect.objectContaining({
          recipients: list,
          combine: true,
          audience: { groups: [personal, parishes], list, combine: true },
        }),
      ),
    );
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    expect(await screen.findByText("Contatto personale")).toBeVisible();
    expect(await screen.findByText(/confermi di poter scrivere/)).toBeVisible();
  });

  it("lets a new proposal reach people mailed in the last month", async () => {
    backend();
    const original = invoke.getMockImplementation();
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
      command === "preview_campaign_audience"
        ? { total: 70, byArea: [], sample: [], recentlyMailed: 204 }
        : original?.(command, args),
    );
    render(<EmailPage active onContactsChanged={vi.fn()} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    const skip = await screen.findByRole("checkbox", { name: /Salta 204 già contattati/ });
    expect(skip).toBeChecked();
    await userEvent.click(skip);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_campaign_audience", {
        audience: expect.objectContaining({ includeRecent: true }),
      }),
    );
    expect(
      await screen.findByRole("checkbox", { name: /Salta 204 già contattati/ }),
    ).not.toBeChecked();
  });

  it("explains the score when hovering the badge", async () => {
    backend({ findings: [finding] });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.hover(await screen.findByRole("button", { name: /Voto Nightmail/ }));
    expect(await screen.findByText("Parole da spam")).toBeVisible();
    expect(screen.getByText("−30")).toBeVisible();
  });

  it("retouches content and rendering with a single button", async () => {
    backend({ findings: [finding, { ...finding, title: "Link sospetto", fixable: false }] });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.hover(await screen.findByRole("button", { name: /Voto Nightmail/ }));
    await screen.findByText("Link sospetto");
    await userEvent.click(screen.getByRole("button", { name: "Migliora contenuto e resa" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith(
        "revise_email_campaign",
        expect.objectContaining({
          input: expect.objectContaining({ problems: [finding.hint], instruction: "" }),
        }),
      ),
    );
    expect(await screen.findByLabelText("Oggetto")).toHaveValue("Nuovo");
  });

  it("collects every fixable problem of the score", () => {
    const check: ContentCheck = {
      score: 89,
      grade: "B",
      categories: [
        { id: "content", label: "Contenuto", score: 80, weight: 25 },
        { id: "size", label: "Peso", score: 100, weight: 45 },
        { id: "rendering", label: "Resa", score: 80, weight: 20 },
      ],
      findings: [
        finding,
        {
          ...finding,
          title: "Resa diversa",
          category: "rendering",
          severity: "info",
          hint: "Radius",
        },
      ],
    };
    const rows = scoreReasons(check);
    expect(rows.map((row) => row.id)).toEqual(["content", "rendering"]);
    expect(rows.flatMap((row) => row.problems)).toEqual([finding.hint, "Radius"]);
    expect(rows[0].reasons).toEqual([finding.title]);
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
    expect(screen.getByText("Nessun destinatario scelto.")).toBeVisible();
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
    expect(
      await screen.findByRole("button", { name: "Voto Nightmail A, 92 su 100" }),
    ).toBeVisible();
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
    expect(screen.getByRole("button", { name: "Voto non disponibile" })).toBeVisible();
  });

  it("has no improve-everything shortcut but keeps the AI edit bar", async () => {
    backend({ findings: [{ ...finding, severity: "warning", fixable: true }] });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await screen.findByRole("button", { name: /Voto Nightmail/ });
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

  it("shows automatic and custom pacing with estimates", async () => {
    backend();
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await prepare();
    await userEvent.click(await screen.findByRole("tab", { name: /Invia/ }));
    const gradual = screen.getByRole("radio", { name: /Automatico/ });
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
    expect(screen.queryByRole("radio", { name: /Senza limiti/ })).not.toBeInTheDocument();
    await userEvent.click(within(speed).getByRole("radio", { name: "Molto lenta" }));
    expect(await screen.findByText("≈ 20 email all'ora")).toBeVisible();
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
                contactKind: { include: [], exclude: [] },
                macroarea: { include: ["Nord"], exclude: [] },
                regione: { include: [], exclude: [] },
                includeUnknownArea: true,
                excludeUnknownArea: false,
              },
              {
                category: { include: [], exclude: [] },
                subcategory: { include: ["Primaria"], exclude: [] },
                contactKind: { include: [], exclude: [] },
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

  it("shows the mailbox checks and pauses them", async () => {
    backend();
    const original = invoke.getMockImplementation();
    const status = { total: 20000, checked: 12000, valid: 9000, missing: 1000, uncertain: 2000 };
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "get_email_check_status") return { ...status, state: "running" };
      if (command === "set_email_checks_paused") return { ...status, state: "paused" };
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    const strip = await screen.findByRole("region", { name: "Verifica caselle" });
    expect(strip).toHaveTextContent("In corso · 12.000/20.000 · 9000 valide · 1000 inesistenti");
    await userEvent.click(within(strip).getByRole("button", { name: "Pausa" }));
    expect(invoke).toHaveBeenCalledWith("set_email_checks_paused", { paused: true });
    expect(await within(strip).findByRole("button", { name: "Riprendi" })).toBeVisible();
  });

  it("opens a past campaign and duplicates it with its recipients", async () => {
    backend();
    const original = invoke.getMockImplementation();
    window.localStorage.setItem(
      "email.audiences.v1",
      JSON.stringify({ old: { audience: plan.audience, summary: "Parrocchie" } }),
    );
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === "list_email_campaigns") {
        return [
          {
            id: "old",
            name: "Concerto di maggio",
            state: "paused",
            recipients: 480,
            counts: { delivered: 100 },
            createdAt: "2026-12-30T10:00:00Z",
            pacing: null,
            stats: null,
          },
        ];
      }
      if (command === "get_email_campaign_details") {
        return {
          subject: "Vi aspettiamo",
          html: "<p>Ciao</p>",
          categories: [{ name: "Enti religiosi › Parrocchie", count: 480 }],
          areas: [{ name: "Lombardia", count: 300 }],
        };
      }
      if (command === "list_email_campaign_recipients") {
        return args?.cursor
          ? {
              recipients: [{ id: "e2", email: "b@example.it", status: "bounced" }],
              nextCursor: null,
            }
          : {
              recipients: [{ id: "e1", email: "a@example.it", status: "delivered" }],
              nextCursor: "n",
            };
      }
      if (command === "load_email_draft") {
        return {
          revision: 3,
          name: "Concerto di maggio",
          subject: "Vi aspettiamo",
          previewText: "",
          html: "<p>Ciao</p>",
          attachments: [],
        };
      }
      return original?.(command, args);
    });
    render(<EmailPage active onContactsChanged={() => undefined} />);
    await userEvent.click(await screen.findByRole("button", { name: "Dettagli" }));
    const sheet = within(await screen.findByRole("dialog"));
    expect(await sheet.findByText("Enti religiosi › Parrocchie")).toBeVisible();
    expect(sheet.getByText("Vi aspettiamo")).toBeVisible();
    expect(sheet.getByText("380")).toBeVisible();
    expect(
      within(sheet.getByRole("region", { name: "Filtri" })).getByText("Parrocchie"),
    ).toBeVisible();
    await userEvent.click(await sheet.findByRole("button", { name: "Altri" }));
    expect(await sheet.findByText("b@example.it")).toBeVisible();
    expect(sheet.getByText("a@example.it")).toBeVisible();
    await userEvent.click(sheet.getByRole("button", { name: "Duplica" }));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("save_email_draft", {
        draft: expect.objectContaining({ id: null, subject: "Vi aspettiamo" }),
      }),
    );
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("preview_campaign_audience", { audience: plan.audience }),
    );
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
    await screen.findByRole("button", { name: /Voto Nightmail/ });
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
    await screen.findByRole("button", { name: /Voto Nightmail/ });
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
    await screen.findByRole("button", { name: /Voto Nightmail/ });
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
