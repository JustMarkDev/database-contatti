import { invoke } from "@tauri-apps/api/core";
import { aiChoice } from "../features/opencodePrefs";
import type {
  ContextDevMonitor,
  ContextDevSettings,
  ContextDevUsage,
  ContextDevUsageHistory,
  DiscoveryReport,
  ExportReport,
  LeadFilterOptions,
  LeadFilters,
  LeadDirectory,
  LeadPlan,
  PausedSearch,
  PlanContext,
  SearchLeadList,
  SearchRunSummary,
  SeedListView,
  SiteTask,
  SourceStatus,
  SourceTotals,
  SubcategoryCoverage,
  ApiKeyView,
} from "../types";

export type ExploreRequest = {
  listName: string | null;
  category?: string | null;
  subcategory?: string | null;
  regione?: string | null;
  limit: number;
  maxPages: number;
  maxPdfs: number;
  maxCredits?: number;
};

export type DirectoryRequest = {
  sourceId?: string;
  url?: string;
  name?: string;
  category?: string | null;
  subcategory?: string | null;
  maxPages?: number;
};

export type PromoteSearchReport = {
  added: number;
  updated: number;
  skipped_blacklist: number;
  unverified: number;
};

export const listSearchLeads = (filters: LeadFilters, offset: number) =>
  invoke<SearchLeadList>("list_search_leads", { filters, limit: 100, offset });

export const getLeadFilterOptions = (kinds: string[]) =>
  invoke<LeadFilterOptions>("get_lead_filter_options", { kinds });

export const listLeadDirectories = () => invoke<LeadDirectory[]>("list_lead_directories");

export const listSeedLists = () => invoke<SeedListView[]>("list_seed_lists");

export const getSourceTotals = () => invoke<SourceTotals>("source_totals");

export const getSourceStatuses = () => invoke<SourceStatus[]>("source_statuses");

export const listSubcategoryCoverage = (regione: string | null) =>
  invoke<SubcategoryCoverage[]>("list_subcategory_coverage", { regione });

export const exploreSeeds = (request: ExploreRequest) =>
  invoke<SearchRunSummary>("explore_seeds", { request: { ...request, ...aiChoice() } });

export const exploreDirectory = (request: DirectoryRequest) =>
  invoke<SearchRunSummary>("explore_directory", { request: { ...request, ...aiChoice() } });

export const cancelLeadCrawl = () => invoke<void>("cancel_lead_crawl");

export const getContextdevApiKey = () => invoke<ApiKeyView>("get_contextdev_api_key");

export const setContextdevApiKey = (apiKey: string) =>
  invoke<ApiKeyView>("set_contextdev_api_key", { apiKey });

export type SearchDiscoveryRequest = {
  query?: string | null;
  category?: string | null;
  subcategory?: string | null;
  regione?: string | null;
  maxQueries?: number;
  maxCredits?: number;
};

export const discoverBySearch = (request: SearchDiscoveryRequest) =>
  invoke<DiscoveryReport>("discover_by_search", { request });

export const discoverByMaps = (request: SearchDiscoveryRequest) =>
  invoke<DiscoveryReport>("discover_by_maps", { request });

export const getContextdevSettings = () => invoke<ContextDevSettings>("get_contextdev_settings");

export const getContextdevUsage = () => invoke<ContextDevUsage>("get_contextdev_usage");

export const getContextdevUsageHistory = () =>
  invoke<ContextDevUsageHistory>("get_contextdev_usage_history", { days: 30 });

export const setContextdevSettings = (settings: ContextDevSettings) =>
  invoke<ContextDevSettings>("set_contextdev_settings", { settings });

export const listSiteTasks = () => invoke<SiteTask[]>("list_site_tasks");

export const queueSiteTask = (kind: SiteTask["kind"], listName: string | null) =>
  invoke<SiteTask[]>("queue_site_task", { kind, listName });

export const removeSiteTask = (id: number) => invoke<SiteTask[]>("remove_site_task", { id });

export const getContextdevMonitors = () => invoke<ContextDevMonitor[]>("get_contextdev_monitors");

export const readMonitorUpdates = () => invoke<ContextDevMonitor[]>("read_monitor_updates");

export const setContextdevMonitor = (directoryId: string, enabled: boolean) =>
  invoke<ContextDevMonitor[]>("set_contextdev_monitor", { directoryId, enabled });

export const addContactSeeds = (
  category: string | null,
  subcategory: string | null,
  regione: string | null,
  limit: number,
) => invoke<number>("add_contact_seeds", { category, subcategory, regione, limit });

export const exportSearchLeadsTxt = (filters: LeadFilters, path: string) =>
  invoke<ExportReport>("export_search_leads_txt", { filters, path });

export const promoteSearchLeads = (filters: LeadFilters) =>
  invoke<PromoteSearchReport>("promote_search_leads", { filters });

export const planLeadRequest = (request: string, context?: PlanContext) =>
  invoke<LeadPlan>("plan_lead_request", { request, context: context ?? null, ...aiChoice() });

export const pauseSearch = (query: string, plan: LeadPlan, message: string) =>
  invoke<PausedSearch | null>("pause_search", { query, plan, message });

export const getPausedSearch = () => invoke<PausedSearch | null>("get_paused_search");

export const clearPausedSearch = () => invoke<void>("clear_paused_search");
