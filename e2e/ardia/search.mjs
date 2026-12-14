const SHELL = "section[aria-label='Cerca contatti']";

function assertEqual(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label}: atteso "${expected}", trovato "${actual}"`);
  }
}

async function openPage(label) {
  const target = `[aria-label="${label}"]`;
  if (await page.evaluate((sel) => Boolean(document.querySelector(sel)), target)) {
    await page.click(target);
    return;
  }
  try {
    await page.click('[aria-label="Apri menu"]');
  } catch {}
  await page.click(target);
}

await openPage("Cerca");
await page.wait({ text: "Contatti trovati" });

assertEqual((await page.text(`${SHELL} h1`)).trim(), "Cerca contatti", "titolo pagina");

const placeholder = await page.evaluate(
  () =>
    document
      .querySelector(
        "section[aria-label='Cerca contatti'] input[aria-label=\"Messaggio per l'assistente\"]",
      )
      ?.getAttribute("placeholder") ?? null,
);
assertEqual(placeholder, "Scrivi chi cerchi o rispondi…", "messaggio per l'assistente");

const controls = await page.evaluate(() => {
  const shell = document.querySelector("section[aria-label='Cerca contatti']");
  const buttons = [...shell.querySelectorAll("button")].map((button) => button.textContent.trim());
  const tabs = [...shell.querySelectorAll("[role='tab']")].map((tab) => tab.textContent.trim());
  const manual = shell.querySelector("details.search-manual");
  if (manual) manual.open = true;
  return {
    invia: buttons.includes("Invia"),
    manuale: Boolean(manual),
    assistente: tabs.some((tab) => tab.startsWith("Assistente")),
    fonti: tabs.some((tab) => tab.startsWith("Fonti")),
  };
});

if (!controls.invia) throw new Error("manca il pulsante Invia");
if (!controls.manuale) throw new Error("manca la scelta manuale di tipo e regione");
if (!controls.assistente || !controls.fonti)
  throw new Error("mancano le schede Assistente e Fonti");

await page.wait({ text: "Tutta Italia" });

return { page: "search", controls };
