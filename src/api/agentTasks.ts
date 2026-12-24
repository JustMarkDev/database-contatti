import { invoke } from "@tauri-apps/api/core";
import { loadExplorePrefs, restoreExplorePrefs } from "../features/explorePrefs";
import { loadOpenCodePrefs, restoreOpenCodePrefs } from "../features/opencodePrefs";

export const getMcpCommand = () => Promise.resolve(invoke<string>("mcp_command"));

export function syncAutomationPrefs() {
  const { model, effort } = loadOpenCodePrefs();
  const { pagesPerSite, pdfsPerSite } = loadExplorePrefs();
  return Promise.resolve(
    invoke("sync_automation_prefs", {
      prefs: { aiModel: model, aiEffort: effort, pagesPerSite, pdfsPerSite },
    }),
  ).catch(() => undefined);
}

type StoredPrefs = {
  aiModel: string | null;
  aiEffort: string | null;
  pagesPerSite: number | null;
  pdfsPerSite: number | null;
};

export async function restoreAutomationPrefs() {
  try {
    const stored = await invoke<StoredPrefs | null>("get_automation_prefs");
    if (stored) {
      restoreOpenCodePrefs({ model: stored.aiModel, effort: stored.aiEffort });
      restoreExplorePrefs(stored);
    }
  } catch {
    return;
  }
  await syncAutomationPrefs();
}
