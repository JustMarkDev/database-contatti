import { invoke } from "@tauri-apps/api/core";
import { loadExplorePrefs } from "../features/explorePrefs";
import { loadOpenCodePrefs } from "../features/opencodePrefs";

export type AutomationKind = "contact_search" | "ai_enrichment";

export type Automation = {
  id: string;
  kind: AutomationKind;
  label: string;
  request: string;
  reclassify_all: boolean;
  every_minutes: number | null;
  enabled: boolean;
  next_run_at: string | null;
  status: "idle" | "running";
  last_started_at: string | null;
  last_finished_at: string | null;
  last_outcome: "ok" | "error" | null;
  last_summary: string | null;
  run_count: number;
  created_by: string;
};

export type NewAutomation = {
  kind: AutomationKind;
  request?: string;
  reclassifyAll?: boolean;
  everyMinutes?: number | null;
};

export const listAutomations = () => invoke<Automation[]>("list_automations");

export const createAutomation = (job: NewAutomation) =>
  invoke<Automation>("create_automation", { job });

export const updateAutomation = (
  id: string,
  patch: { enabled?: boolean; everyMinutes?: number; request?: string },
) => invoke<Automation>("update_automation", { id, patch });

export const deleteAutomation = (id: string) => invoke<void>("delete_automation", { id });

export const runAutomationNow = (id: string) => invoke<Automation>("run_automation_now", { id });

export const getMcpCommand = () => invoke<string>("mcp_command");

export function syncAutomationPrefs() {
  const { model, effort } = loadOpenCodePrefs();
  const { pagesPerSite, schoolPdfs } = loadExplorePrefs();
  return Promise.resolve(
    invoke("sync_automation_prefs", {
      prefs: { aiModel: model, aiEffort: effort, pagesPerSite, schoolPdfs },
    }),
  ).catch(() => undefined);
}
