import { invoke } from "@tauri-apps/api/core";
import { loadExplorePrefs } from "../features/explorePrefs";
import { loadOpenCodePrefs } from "../features/opencodePrefs";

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
