const SHELL = "section[aria-label='Contatti']";
const CONTACT_COLUMNS = ["Contatto", "Sottocategoria", "Macroarea", "Regione"];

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

await page.wait({ text: "La tua rubrica. Importa, cerca e tieni in ordine i contatti." });

assertEqual((await page.text(`${SHELL} h1`)).trim(), "Contatti", "titolo pagina");
assertEqual(
  (await page.text(`${SHELL} .topbar-description`)).trim(),
  "La tua rubrica. Importa, cerca e tieni in ordine i contatti.",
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

const add = await page.evaluate(() => {
  const texts = [...document.querySelectorAll("section[aria-label='Contatti'] button")].map(
    (candidate) => candidate.textContent.trim(),
  );
  return { add: texts.includes("Aggiungi contatti"), export: texts.includes("Esporta email") };
});
if (!add.add) throw new Error("manca il pulsante Aggiungi contatti");
if (!add.export) throw new Error("manca il pulsante Esporta email");

const placeholder = await page.evaluate(
  () =>
    document
      .querySelector("section[aria-label='Contatti'] input[placeholder^='Cerca per']")
      ?.getAttribute("placeholder") ?? null,
);
assertEqual(placeholder, "Cerca per email, ente, categoria o località…", "campo di ricerca");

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
