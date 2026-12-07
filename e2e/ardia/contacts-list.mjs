const SHELL = "section[aria-label='Contatti']";
const CONTACT_COLUMNS = [
  "email",
  "ente",
  "categoria",
  "sottocategoria",
  "comune",
  "provincia",
  "regione",
  "pec",
  "fonti",
  "punteggio",
  "classificazione",
];

function assertEqual(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label}: atteso "${expected}", trovato "${actual}"`);
  }
}

function assertIncludes(values, expected, label) {
  if (!values.includes(expected)) {
    throw new Error(`${label}: manca "${expected}" in [${values.join(", ")}]`);
  }
}

await page.wait({ text: "Indirizzi importati, deduplicati e classificati." });

assertEqual((await page.text(`${SHELL} h1`)).trim(), "Contatti", "titolo pagina");
assertEqual(
  (await page.text(`${SHELL} .topbar-description`)).trim(),
  "Indirizzi importati, deduplicati e classificati.",
  "descrizione pagina",
);

const headers = await page.evaluate(() =>
  [...document.querySelectorAll("section[aria-label='Contatti'] thead th")].map((header) =>
    header.textContent.trim(),
  ),
);
for (const column of CONTACT_COLUMNS) {
  assertIncludes(headers, column, "intestazioni tabella");
}

const imported = await page.evaluate(() => {
  const button = [...document.querySelectorAll("section[aria-label='Contatti'] button")].find(
    (candidate) => candidate.textContent.trim() === "Importa contatti",
  );
  return button ? button.textContent.trim() : null;
});
assertEqual(imported, "Importa contatti", "pulsante importazione");

const placeholder = await page.evaluate(
  () =>
    document
      .querySelector("section[aria-label='Contatti'] input[placeholder^='Cerca email']")
      ?.getAttribute("placeholder") ?? null,
);
assertEqual(placeholder, "Cerca email, file, categoria, località…", "campo di ricerca contatti");

const rows = await page.count("section[aria-label='Contatti'] tbody tr");
if (rows > 0) {
  const firstEmail = await page.text(
    "section[aria-label='Contatti'] tbody tr:first-child td:first-child",
  );
  if (!firstEmail.includes("@")) {
    throw new Error(`prima riga senza email: "${firstEmail.trim()}"`);
  }
}

return { page: "contacts", headers, rows };
