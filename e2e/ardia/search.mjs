const SHELL = "section[aria-label='Cerca lead']";

function assertEqual(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label}: atteso "${expected}", trovato "${actual}"`);
  }
}

await page.click('[aria-label="Cerca lead"]');
await page.wait({ text: "Cosa vuoi trovare?" });

assertEqual((await page.text(`${SHELL} h1`)).trim(), "Cerca lead", "titolo pagina");

const placeholder = await page.evaluate(
  () =>
    document
      .querySelector(
        "section[aria-label='Cerca lead'] input[aria-label='Descrizione della ricerca lead']",
      )
      ?.getAttribute("placeholder") ?? null,
);
assertEqual(
  placeholder,
  "Scrivi cosa cerchi, per esempio i direttori artistici dei teatri della Lombardia",
  "descrizione della ricerca",
);

const controls = await page.evaluate(() => ({
  cerca: [...document.querySelectorAll("section[aria-label='Cerca lead'] button")].some(
    (button) => button.textContent.trim() === "Cerca",
  ),
  tipoEnte: Boolean(
    document.querySelector("section[aria-label='Cerca lead'] button[aria-label='Tipo di ente']"),
  ),
  regione: Boolean(
    document.querySelector(
      "section[aria-label='Cerca lead'] button[aria-label='Regione da cercare']",
    ),
  ),
}));

if (!controls.cerca) throw new Error("manca il pulsante Cerca");
if (!controls.tipoEnte) throw new Error("manca il selettore Tipo di ente");
if (!controls.regione) throw new Error("manca il selettore Regione da cercare");

return { page: "search", controls };
