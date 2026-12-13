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

await openPage("Cerca contatti");
await page.wait({ text: "Lead trovati" });

assertEqual((await page.text(`${SHELL} h1`)).trim(), "Cerca contatti", "titolo pagina");

const placeholder = await page.evaluate(
  () =>
    document
      .querySelector(
        "section[aria-label='Cerca contatti'] input[aria-label=\"Messaggio per l'assistente\"]",
      )
      ?.getAttribute("placeholder") ?? null,
);
assertEqual(placeholder, "Per esempio: pro loco in Lombardia", "messaggio per l'assistente");

const controls = await page.evaluate(() => {
  const shell = document.querySelector("section[aria-label='Cerca contatti']");
  const buttons = [...shell.querySelectorAll("button")].map((button) => button.textContent.trim());
  const manual = shell.querySelector("details.search-manual");
  if (manual) manual.open = true;
  return {
    invia: buttons.includes("Invia"),
    manuale: Boolean(manual),
    fonti: Boolean(document.querySelector('nav [aria-label="Fonti"], [aria-label="Fonti"]')),
  };
});

if (!controls.invia) throw new Error("manca il pulsante Invia");
if (!controls.manuale) throw new Error("manca la scelta manuale di tipo e regione");
if (!controls.fonti) throw new Error("manca la voce Fonti nel menu");

await page.wait({ text: "Tutta Italia" });

return { page: "search", controls };
