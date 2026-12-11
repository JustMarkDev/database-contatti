function assertEqual(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label}: atteso "${expected}", trovato "${actual}"`);
  }
}

async function openPage(label) {
  const inSidebar = await page.evaluate(
    (name) => Boolean(document.querySelector(`[aria-label="${name}"]`)),
    label,
  );
  if (!inSidebar) await page.click('[aria-label="Apri menu"]');
  await page.click(`[aria-label="${label}"]`);
}

await openPage("Contatti");
await page.wait({ text: "Indirizzi importati, deduplicati e classificati." });
await page.click("text=Importa contatti");
await page.wait({ text: "Seleziona file" });

const menu = await page.evaluate(() => {
  const element = document.querySelector("[role='menu'][aria-label='Tipo di importazione']");
  if (!element) return null;
  return {
    label: element.getAttribute("aria-label"),
    items: [...element.querySelectorAll("[role='menuitem']")].map((item) =>
      item.textContent.trim(),
    ),
  };
});

if (!menu) throw new Error("menu di importazione non aperto");
assertEqual(menu.label, "Tipo di importazione", "etichetta menu");
assertEqual(menu.items.length, 2, "numero voci menu");
assertEqual(menu.items[0], "Seleziona file", "prima voce menu");
assertEqual(menu.items[1], "Seleziona cartelle", "seconda voce menu");

return { page: "import-dialog", items: menu.items };
