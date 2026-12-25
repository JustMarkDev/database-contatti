import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { connect, sleep, until } from "./cdp.mjs";
import { cases, pictures } from "./fixtures.mjs";
import { startNightmail } from "./nightmail.mjs";

const EMAIL_LIMIT = 25 * 1024 * 1024;
const binary = resolve(process.env.E2E_APP ?? "src-tauri/target/debug/database-contatti.exe");
const only = process.argv.slice(2).filter((name) => !name.includes("="));
const own = process.argv.slice(2).flatMap((name) => {
  const [path, expected] = name.split("=");
  return expected
    ? [{ name: basename(path), path: resolve(path), expected: Number(expected), folder: null }]
    : [];
});
const real = process.env.NIGHTMAIL_CODE
  ? await import(pathToFileURL(resolve(process.env.NIGHTMAIL_CODE)).href)
  : undefined;
const shards = Number(process.env.E2E_SHARDS ?? 3);
const root = mkdtempSync(join(tmpdir(), "proposte-e2e-"));
const shots = process.env.E2E_SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const recipients = join(root, "destinatari.csv");
writeFileSync(recipients, "email\nmario.rossi@example.org\n");
const files = new Map();

async function launch(index) {
  const nightmail = await startNightmail(files, real);
  const port = 9400 + index;
  const child = spawn(binary, [], {
    stdio: "ignore",
    env: {
      ...process.env,
      NIGHTMAIL_API_KEY: "e2e",
      NIGHTMAIL_BASE_URL: nightmail.url,
      WEBVIEW2_USER_DATA_FOLDER: join(root, `webview-${index}`),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-allow-origins=*`,
    },
  });
  const app = await connect(port);
  const state = { pick: null };
  app.onPaused(({ requestId, request }) => {
    const dialog = request.method === "POST";
    const planner = request.url.includes("plan_email_campaign");
    void app.send("Fetch.fulfillRequest", {
      requestId,
      responseCode: 200,
      responseHeaders: [
        { name: "Access-Control-Allow-Origin", value: "*" },
        { name: "Access-Control-Allow-Headers", value: "*" },
        { name: "Access-Control-Expose-Headers", value: "*" },
        { name: "Content-Type", value: "application/json" },
        { name: "Tauri-Response", value: planner ? "error" : "ok" },
      ],
      body: Buffer.from(
        dialog ? JSON.stringify(planner ? "IA esclusa dall'e2e" : state.pick) : "",
      ).toString("base64"),
    });
  });
  await app.send("Page.enable");
  await app.send("Fetch.enable", {
    patterns: ["*plugin*dialog*open*", "*plan_email_campaign*"].map((urlPattern) => ({
      urlPattern,
    })),
  });
  const press = (text) =>
    until(`pulsante «${text}»`, () =>
      app.evaluate((label) => {
        const button = [...document.querySelectorAll("button, a")].find(
          (node) =>
            !node.disabled &&
            node.offsetParent !== null &&
            (node.textContent.trim() === label || node.getAttribute("aria-label") === label),
        );
        button?.click();
        return Boolean(button);
      }, text),
    );
  await until("comandi dell'app", () =>
    app.evaluate(() =>
      window.__TAURI_INTERNALS__
        .invoke("save_email_profile", {
          profile: { senderEmail: "info@example.org", senderName: "E2E" },
        })
        .then(() => true),
    ),
  );
  return { app, child, nightmail, state, press };
}

async function photograph(app, name) {
  if (!shots) return;
  await app.send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 1700,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await sleep(400);
  const { data } = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(shots, `${name}.png`), Buffer.from(data, "base64"));
}

const radios = (app, group) =>
  app.evaluate(
    (label) =>
      [...document.querySelectorAll(`[aria-label="${label}"] [role="radio"]`)].map((node) =>
        node.textContent.trim(),
      ),
    group,
  );

async function choose(app, group, label) {
  await app.evaluate(
    ([name, text]) =>
      [...document.querySelectorAll(`[aria-label="${name}"] [role="radio"]`)]
        .find((node) => node.textContent.trim() === text)
        .click(),
    [group, label],
  );
  await sleep(60);
}

async function viewsWithoutImages(app, name, expected) {
  const wrong = [];
  let views = 0;
  for (const program of await radios(app, "Programma")) {
    await choose(app, "Programma", program);
    for (const screen of await radios(app, "Schermo")) {
      await choose(app, "Schermo", screen);
      const themes = await radios(app, "Tema");
      for (const theme of themes.length ? themes : ["Chiaro"]) {
        if (themes.length) await choose(app, "Tema", theme);
        const view = `${program} ${screen} ${theme}`;
        const ready = await until(view, () =>
          app.evaluate(() => {
            const page = document.querySelector('[title="Anteprima dell\'email"]')?.srcdoc;
            return page ? { images: (page.match(/<img[^>]+src="data:image/g) ?? []).length } : null;
          }),
        ).catch(() => ({ images: 0 }));
        views += 1;
        if (ready.images !== expected) wrong.push(`${view}: ${ready.images}`);
        if (process.env.E2E_VIEWS) await photograph(app, `${name}-${view.replaceAll(" ", "-")}`);
      }
    }
  }
  return { views, wrong };
}

async function check({ app, nightmail, state, press }, { name, expected, path, folder }) {
  nightmail.reset();
  await app.evaluate(() => localStorage.clear());
  await app.send("Page.reload");
  await sleep(300);
  await press("Email");
  state.pick = [recipients];
  await press("Carica elenco");
  await press("Aggiungi elenco").then(() => sleep(50));
  await until("elenco caricato", () =>
    app.evaluate(() => Boolean(document.querySelector('[aria-label="Togli elenco"]'))),
  );
  state.pick = path;
  await press("Carica proposta");
  await until(
    "proposta letta",
    () =>
      app.evaluate(() => {
        const editor = document.querySelector('[aria-label="Cosa vuoi dire"]');
        return (
          document.querySelector('[aria-label="Togli proposta"]') !== null ||
          Boolean(editor?.textContent.trim() || editor?.querySelector("img"))
        );
      }),
    45_000,
  );
  if (folder) {
    state.pick = folder;
    await photograph(app, `${name}-avviso`);
    await press("Scegli la cartella");
    await until("immagini ritrovate", () =>
      app.evaluate(() => document.querySelector(".email-missing") === null),
    );
  }
  const shown = await app.evaluate(() => {
    const frame = document.querySelector('[title="Anteprima della proposta"]');
    const page = frame
      ? new DOMParser().parseFromString(frame.srcdoc, "text/html")
      : document.querySelector('[aria-label="Cosa vuoi dire"]');
    return page.querySelectorAll('img[src^="data:"]').length;
  });
  await press("Prepara l'email");
  await until(
    "bozza salvata",
    () => nightmail.campaigns.size > 0 || nightmail.refused.length,
    45_000,
  );
  await sleep(700);
  const [campaign] = [...nightmail.campaigns.values()];
  const draft = campaign?.draft ?? { html: "", attachments: [] };
  const cids = [...draft.html.matchAll(/<img[^>]+src="cid:([^"]+)"/g)].map((match) => match[1]);
  const bytes = nightmail.emailBytes(draft.attachments);
  const visible = campaign
    ? await until("anteprima", () =>
        app.evaluate(() => {
          const frames = [...document.querySelectorAll("iframe")].map((frame) => frame.srcdoc);
          const page = frames.find(Boolean);
          if (!page) return null;
          return {
            ready: (page.match(/<img[^>]+src="data:image/g) ?? []).length,
            raw: (page.match(/cid:/g) ?? []).length,
          };
        }),
      ).catch(() => ({ ready: 0, raw: 0 }))
    : { ready: 0, raw: 0 };
  await photograph(app, name);
  if (shots && campaign) writeFileSync(join(shots, `${name}.html`), nightmail.page(draft));
  const { views, wrong } = campaign
    ? await viewsWithoutImages(app, name, expected)
    : { views: 0, wrong: [] };
  const ok =
    views > 0 &&
    wrong.length === 0 &&
    cids.length === expected &&
    visible.ready === expected &&
    bytes <= EMAIL_LIMIT &&
    nightmail.refused.length === 0;
  const toasts = await app.evaluate(() =>
    [...document.querySelectorAll('[data-sonner-toast], [role="status"], [role="alert"]')]
      .map((node) => node.textContent.trim())
      .filter((text) => /immagin|foto|Nightmail/i.test(text)),
  );
  return {
    name,
    ok,
    expected,
    shown,
    sent: cids.length,
    preview: visible.ready,
    views: `${views - wrong.length}/${views}`,
    mib: +(bytes / 1048576).toFixed(1),
    notes: [...new Set([...nightmail.refused, ...wrong, ...toasts])].join(" · "),
  };
}

const started = Date.now();
const sessions = [await launch(0)];
let failures = 0;
try {
  const art = await pictures(sessions[0].app);
  files.set("foto.jpg", art.jpg);
  const all = [
    ...own,
    ...cases(root, art, sessions[0].nightmail.url).filter(({ name }) =>
      only.length === 0 ? own.length === 0 : only.includes(name),
    ),
  ];
  const others = Math.min(shards, all.length) - 1;
  sessions.push(
    ...(await Promise.all(Array.from({ length: Math.max(0, others) }, (_, i) => launch(i + 1)))),
  );
  const queue = [...all];
  await Promise.all(
    sessions.map(async (session) => {
      for (let item = queue.shift(); item; item = queue.shift()) {
        const result = await check(session, item).catch((error) => ({
          name: item.name,
          ok: false,
          expected: item.expected,
          notes: error.message,
        }));
        if (!result.ok) failures += 1;
        console.log(
          `${result.ok ? "ok  " : "NO  "} ${result.name.padEnd(26)} attese ${result.expected} · lette ${result.shown ?? "-"} · inviate ${result.sent ?? "-"} · in anteprima ${result.preview ?? "-"} · viste ${result.views ?? "-"} · ${result.mib ?? "-"} MiB ${result.notes}`,
        );
      }
    }),
  );
  console.log(
    `${all.length - failures}/${all.length} in ${Math.round((Date.now() - started) / 1000)} s`,
  );
} finally {
  for (const { app, child, nightmail } of sessions) {
    app.close();
    nightmail.close();
    child.kill();
  }
  await sleep(1000);
  await rm(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
process.exit(failures === 0 ? 0 : 1);
