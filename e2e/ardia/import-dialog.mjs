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

await openPage("Contatti");
await page.wait({ text: "La tua rubrica. Importa, cerca e tieni in ordine i contatti." });
await page.click("text=Aggiungi contatti");
await page.wait({ text: "Importa da file" });

const menu = await page.evaluate(() => {
  const element = document.querySelector("[role='menu'][aria-label='Come aggiungere contatti']");
  if (!element) return null;
  return {
    label: element.getAttribute("aria-label"),
    items: [...element.querySelectorAll("[role='menuitem']")].map((item) =>
      item.textContent.trim(),
    ),
  };
});

if (!menu) throw new Error("menu di aggiunta non aperto");
assertEqual(menu.label, "Come aggiungere contatti", "etichetta menu");
assertEqual(menu.items.length, 3, "numero voci menu");
assertEqual(menu.items[0], "Importa da file", "prima voce menu");
assertEqual(menu.items[1], "Importa da cartella", "seconda voce menu");
assertEqual(menu.items[2], "Cerca nuovi contatti", "terza voce menu");

return { page: "import-dialog", items: menu.items };
