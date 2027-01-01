export type Contact = {
  id: string;
  email: string;
  email_local_part: string;
  email_domain: string;
  email_tld: string;
  status: string;
  validation_notes: string[];
  source_file: string;
  category: string;
  subcategory: string | null;
  contact_kind: "istituzionale" | "personale" | "non_determinato";
  paese: "Italia" | "Svizzera";
  is_pec: boolean;
  comune: string | null;
  provincia: string | null;
  regione: string | null;
  macroarea: string | null;
  website: string | null;
  source_url: string | null;
  category_id: number | null;
  subcategory_id: number | null;
  classification_method: string;
  classification_confidence: number;
  classification_evidence: string[];
  needs_review: boolean;
  classification_hash: string | null;
  taxonomy_version_id: number | null;
  taxonomy_version: string | null;
  classification_state:
    | "unprocessed"
    | "classified"
    | "not_applicable"
    | "insufficient_evidence"
    | "conflicting"
    | "taxonomy_gap";
  classification_state_reason: string | null;
  raw_email: string | null;
  email_comparison_key: string | null;
  normalization_method: string;
  organization_id: string | null;
  organization_name: string | null;
  denomination: string | null;
  person_name: string | null;
  role: string | null;
  department: string | null;
  address: string | null;
  postal_code: string | null;
  official_code: string | null;
  routing_status: string | null;
  mailbox_status: string | null;
  suppression_status: string;
  first_seen_at: string | null;
  last_seen_at: string | null;
  last_confirmed_at: string | null;
  source_occurrence_count: number;
  independent_source_count: number;
  is_role_mailbox: boolean;
  is_disposable: boolean;
  is_placeholder: boolean;
  is_typo_suspected: boolean;
  quality_score: number | null;
};
export type ImportReport = {
  imported: number;
  candidate_occurrences: number;
  unique_normalized_addresses: number;
  new_canonical_contacts: number;
  existing_contacts_updated: number;
  source_occurrences_added: number;
  syntax_invalid_candidates: number;
  no_routing_candidates: number;
  temporary_dns_failures: number;
  suppressed_blacklisted_candidates: number;
  rows_without_address: number;
  malformed_rows: number;
  failed_sheets: number;
  files: Array<{
    name: string;
    parsed_rows: number;
    contacts_found: number;
    unique_normalized_addresses: number;
    new_canonical_contacts: number;
    existing_contacts_updated: number;
    source_occurrences_added: number;
    syntax_invalid_candidates: number;
    no_routing_candidates: number;
    temporary_dns_failures: number;
    suppressed_blacklisted_candidates: number;
    rows_without_address: number;
    malformed_rows: number;
    failed_sheets: number;
    warnings: string[];
  }>;
};
export type ContactList = {
  contacts: Contact[];
  total: number;
  limit: number;
  offset: number;
  has_previous: boolean;
  has_next: boolean;
};
export type SearchRunSummary = {
  run_id: string;
  lead_count: number;
  new_count: number;
  page_count: number;
  pdf_found: number;
  errors: string[];
};
export type SearchLeadView = {
  email: string;
  email_local_part: string;
  email_domain: string;
  email_tld: string;
  email_comparison_key: string;
  source_url: string | null;
  retrieved_at: string | null;
  is_pec: boolean;
  person_name: string | null;
  role: string | null;
  category: string | null;
  subcategory: string | null;
  organization: string | null;
  comune: string | null;
  provincia: string | null;
  regione: string | null;
  official_code: string | null;
  department: string | null;
  website: string | null;
  macroarea: string | null;
  id: string;
  run_id: string;
  run_label: string | null;
  address: string | null;
  postal_code: string | null;
  paese: string | null;
  method: string | null;
  source_count: number;
  in_database: boolean;
  stato: "nuovo" | "completa" | "nel_database";
};
export type LeadDirectory = {
  id: string;
  name: string;
  publisher: string;
  landing_url: string;
  category: string;
  subcategory: string;
  note: string;
  data_url?: string | null;
  prefix?: string | null;
  regions?: string[] | null;
};
export type LeadFilters = {
  query: string;
  kind: FieldFilter;
  run: FieldFilter;
  category: FieldFilter;
  subcategory: FieldFilter;
  regione: FieldFilter;
  macroarea: FieldFilter;
  provincia: FieldFilter;
  method: FieldFilter;
  pec: FieldFilter;
  stato: FieldFilter;
};
export type LeadFilterOptions = {
  run: FilterOption[];
  category: FilterOption[];
  subcategory: FilterOption[];
  regione: FilterOption[];
  macroarea: FilterOption[];
  provincia: FilterOption[];
  method: FilterOption[];
  pec: FilterOption[];
  stato: FilterOption[];
};
export type SourceTotals = {
  sites: number;
  pending: number;
  leads: number;
};
export type SourceStatus = {
  source_id: string;
  imported: number;
  archive: number;
  visited_pages: number;
  completed_at: string | null;
};
export type SeedListView = {
  list_name: string;
  total: number;
  pending: number;
  crawled: number;
  failed: number;
  without_site: number;
  to_verify: number;
  priority: number;
  category: string | null;
  subcategory: string | null;
};
export type SiteTask = {
  id: number;
  kind: "find" | "read";
  list_name: string | null;
  running: boolean;
  resume_at: number;
  note: string | null;
};
export type ContextDevMonitor = {
  directory_id: string;
  name: string;
  enabled: boolean;
  pending_pages: number;
  monthly_credits: number;
  last_error: string | null;
};
export type SubcategoryCoverage = {
  category: string;
  subcategory: string;
  sites: number;
  pending: number;
  crawled: number;
  failed: number;
  to_verify: number;
  leads: number;
  new_leads: number;
  credits: number;
};
export type ContextDevSettings = {
  concurrency: number;
  maps_enabled: boolean;
  reserve: number;
  max_credits_per_run: number;
  keyless_first: boolean;
};
export type ContextDevKeyless = {
  enabled: boolean;
  remaining: number;
  limit: number;
  reset_at: number | null;
};
export type ContextDevUsage = {
  usage: {
    credits_remaining: number;
    period?: { start: string; credits_used: number } | null;
    next_refill: { at: string; credits: number } | null;
    auto_topup: { enabled: boolean; monthly_budget_credits: number | null };
    plan?: { name: string; concurrent_requests: number | null } | null;
  } | null;
  problem: string | null;
  keyless: ContextDevKeyless;
};
export type ContextDevUsageBucket = {
  start: string;
  credits_used: number;
  request_count: number;
  groups: { value: string; credits_used: number; request_count: number }[];
};
export type ContextDevRunCost = {
  id: string;
  label: string;
  kind: string | null;
  created_at: string;
  credits_used: number;
  free_reads: number;
  lead_count: number;
};
export type ContextDevUsageHistory = {
  history: {
    data: ContextDevUsageBucket[];
    total_credits_used: number;
    total_request_count: number;
  } | null;
  problem: string | null;
  runs: ContextDevRunCost[];
};
export type DiscoveryReport = {
  found: number;
  known: number;
  rejected: number;
  accepted: number;
  to_verify: number;
  credits: number;
};
export type CrawlProgress = {
  run_id: string;
  label: string;
  done: number;
  total: number;
  leads: number;
  host: string;
  finished: boolean;
  credits_used: number;
  credits_remaining: number | null;
};
export type LeadPlan = {
  category: string | null;
  subcategory: string | null;
  subcategories?: string[];
  regione: string | null;
  source_ids: string[];
  web_query: string;
  note: string | null;
};
export type PlanContext = { previous: LeadPlan | null; history: string[] };
export type PauseReason = "free_reads" | "credits" | "ai_limit";
export type PausedSearch = {
  query: string;
  plan: LeadPlan;
  reason: PauseReason;
  resume_at: number;
  paused_at: number;
};
export type SearchLeadList = {
  leads: SearchLeadView[];
  total: number;
  limit: number;
  offset: number;
  has_previous: boolean;
  has_next: boolean;
};
export type FieldFilter = { include: string[]; exclude: string[] };
export type ContactSort = { column: string; direction: "asc" | "desc" };
export type Filters = {
  query: string;
  source_file: FieldFilter;
  category: FieldFilter;
  subcategory: FieldFilter;
  contact_kind: FieldFilter;
  paese: FieldFilter;
  macroarea: FieldFilter;
  regione: FieldFilter;
  provincia: FieldFilter;
  pec: FieldFilter;
  classification_method: FieldFilter;
  classification_confidence: FieldFilter;
  min_score: number | null;
  sort: ContactSort | null;
};
export type FilterOption = { value: string; count: number };
export type FilterOptions = {
  source_file: FilterOption[];
  category: FilterOption[];
  subcategory: FilterOption[];
  contact_kind: FilterOption[];
  paese: FilterOption[];
  macroarea: FilterOption[];
  regione: FilterOption[];
  provincia: FilterOption[];
  pec: FilterOption[];
  classification_method: FilterOption[];
  classification_confidence: FilterOption[];
};
export type ImportProgress = {
  phase: string;
  file: string | null;
  processed_files: number;
  total_files: number;
  imported: number;
};
export type AiProgress = {
  phase: string;
  processed: number;
  total: number;
  updated: number;
  skipped: number;
  error: string | null;
  message: string | null;
};
export type AiReport = {
  processed: number;
  updated: number;
  skipped: number;
  errors: string[];
  misclassified: string[];
};
export type AiStartRequest = {
  thinking?: boolean;
  contextSize?: number;
  timeoutSeconds?: number;
  force?: boolean;
  mode?: "fill" | "audit" | "geography" | "full" | "follow_up" | "deterministic_audit";
  provider?: "opencode" | "cascade";
  model?: string;
  effort?: string | null;
  escalationProvider?: "opencode";
  escalationModel?: string;
  escalationEffort?: string | null;
  decisionModel?: string;
  confidenceThreshold?: number;
  gapNoulThreshold?: number;
  subcategoryFloor?: number;
  cheapSkipSubAbove?: number;
};
export type AiRun = {
  id: string;
  model: string;
  profile: string;
  mode: "fill" | "audit" | "geography" | "full" | "deterministic_only";
  status:
    | "running"
    | "pausing"
    | "paused"
    | "completed"
    | "completed_with_errors"
    | "cancelled"
    | "failed";
  total: number;
  processed: number;
  updated: number;
  reviews_created: number;
  skipped: number;
  errors: number;
  interruption_reason: string | null;
  started_at?: string;
  provider: string;
  parent_run_id: string | null;
};
export type OpenCodeModelInfo = {
  id: string;
  variants: string[];
};
export type OpenCodeStatus = {
  available: boolean;
  installed: boolean;
  authenticated: boolean;
  models: OpenCodeModelInfo[];
  selected_model: string;
  selected_effort: string | null;
  version: string | null;
  error: string | null;
};
export type SubqStatus = {
  available: boolean;
  configured: boolean;
  model: string;
  error: string | null;
};
export type ApiKeyView = {
  configured: boolean;
  from_env: boolean;
};
export type Review = {
  id: string;
  contact_id: string;
  email: string;
  current_category: string;
  current_subcategory: string | null;
  proposed_category: string;
  proposed_subcategory: string | null;
  confidence: number;
  evidence?: string[];
  model: string;
  profile: string;
  status: string;
  outcome?: "proposal" | "conflict" | "taxonomy_gap" | "insufficient";

  candidates?: Record<string, unknown>[];
  summary: string | null;
  taxonomy_change: Record<string, unknown> | null;
};
export type BlacklistReport = {
  inserted: number;
  duplicates: number;
  invalid: number;
  removed_contacts: number;
  failed_files: string[];
  skipped_files: string[];
};
export type BlacklistEntry = {
  email: string;
  source_file: string;
  imported_at: string;
  note: string | null;
};
export type BlacklistList = {
  entries: BlacklistEntry[];
  total: number;
  limit: number;
  offset: number;
  has_previous: boolean;
  has_next: boolean;
};
export type ExportReport = { path: string; rows_written: number };
export type DatabaseBackupReport = {
  path: string;
  size_bytes: number;
  contact_count: number;
  blacklist_count: number;
};
export type DatabaseRestoreReport = {
  contact_count: number;
  blacklist_count: number;
  candidates_count: number;
};
export type DashboardData = {
  filtered: ContactList;
  database_total: number;
  filters: FilterOptions;
  blacklist_count: number;
  pending_review_count: number;
};
export type ReviewList = {
  reviews: Review[];
  total: number;
};
export type Page = "contacts" | "search" | "email" | "excluded" | "settings" | "setup";

export type EmailSelection = { include: string[]; exclude: string[] };

export type AudienceGroup = {
  category: EmailSelection;
  subcategory: EmailSelection;
  contactKind: EmailSelection;
  macroarea: EmailSelection;
  regione: EmailSelection;
  includeUnknownArea: boolean;
  excludeUnknownArea: boolean;
};

export type RecipientList = { id: string; name: string; skipRecent: boolean };

export type CampaignAudience = {
  groups: AudienceGroup[];
  list?: RecipientList;
  combine?: boolean;
  includePec?: boolean;
  includeRecent?: boolean;
};

export type AudienceChange = { audience: CampaignAudience; summary: string };

export type EmailSender = { email: string; name: string };

export type EmailSetup = {
  keyConfigured: boolean;
  keyFromEnv: boolean;
  workspaceName: string | null;
  postalAddress: string | null;
  domains: SenderDomain[];
  sender: EmailSender | null;
  ready: boolean;
  problem: string | null;
};

export type SenderDomain = {
  name: string;
  ready: boolean;
  sending: string;
  dmarc: DmarcStatus | null;
};

export type DmarcStatus = {
  status: string;
  record: string | null;
  source: string | null;
  alignmentDkim: boolean;
  alignmentSpf: boolean;
};

export type AudiencePreview = {
  total: number;
  byArea: { name: string; count: number }[];
  sample: string[];
  recentlyMailed: number;
  personal?: number;
  pec?: number;
  list?: {
    uploaded: number;
    blacklisted: number;
    pec: number;
    recent: number;
    inDatabase: number;
  };
};

export type CampaignPlan = {
  audience: CampaignAudience;
  name: string;
  subject: string;
  previewText: string;
  html: string;
  summary: string;
};

export type CampaignSummary = {
  id: string;
  name: string;
  state: string;
  url: string | null;
  subject: string | null;
  recipients: number | null;
  counts: Record<string, number>;
  createdAt: string | null;
  finishAt: string | null;
  waiting: string | null;
  pauseReason: string | null;
  error: string | null;
  eligible: number | null;
  skipped: number | null;
  verdict: string | null;
  advice: string | null;
  planDays: number | null;
  pacing: CampaignPacingInfo | null;
  stats: CampaignStats | null;
  guard: string | null;
};

export type GroupCount = { name: string; count: number };

export type CampaignDetails = {
  subject: string;
  html: string;
  categories: GroupCount[];
  areas: GroupCount[];
};

export type RecipientStatus =
  | "queued"
  | "attempting"
  | "accepted"
  | "sent"
  | "delivered"
  | "bounced"
  | "complained"
  | "rejected"
  | "rendering_failed"
  | "delayed"
  | "suppressed"
  | "canceled"
  | "acceptance_unknown"
  | "simulated";

export type CampaignRecipient = { id: string; email: string; status: string };

export type CampaignRecipientPage = {
  recipients: CampaignRecipient[];
  nextCursor: string | null;
};

export type CampaignPacingInfo = {
  perDay: number | null;
  rateShare: number | null;
  windowExpanded: number;
  nextWindowAt: string | null;
  planDays: number | null;
};

export type EmailCheckStatus = {
  total: number;
  checked: number;
  valid: number;
  missing: number;
  uncertain: number;
  state: "running" | "paused" | "blocked";
};

export type EmailPacing = {
  mode: "recommended" | "perDay";
  perDay: number | null;
  rateShare: number;
};

export type CampaignStats = {
  accepted: number;
  delivered: number;
  bounced: number;
  complained: number;
  opened: number;
  clicked: number;
  tracking: boolean;
  deliveryRate: number | null;
  bounceRate: number | null;
  complaintRate: number | null;
  openRate: number | null;
  clickRate: number | null;
};

export type DraftState = {
  id: string | null;
  url: string | null;
  revision: number | null;
  contentError: string | null;
};

export type EmailContent = {
  name: string;
  subject: string;
  previewText: string;
  html: string;
  attachments: string[];
};

export type LoadedDraft = EmailContent & { revision: number | null };

export type EmailImage = { attachmentId: string; src: string; name: string };

export type EmailDocument = {
  name: string;
  kind: "html" | "text" | "layout";
  content: string;
  skipped?: number;
};

export type ProposalFile = { kind: "image" | "style"; content: string };

export type Revision = {
  subject: string;
  previewText: string;
  html: string;
  changes: string[];
  images?: EmailImage[];
};

export type CheckFinding = {
  ruleId: string;
  category: string;
  severity: "info" | "warning" | "error";
  title: string;
  area: string;
  fixable: boolean;
  hint: string;
};

export type ContentCheck = {
  score: number;
  grade: string;
  categories: { id: string; label: string; score: number; weight: number }[];
  findings: CheckFinding[];
};

export type DraftReview = {
  html: string;
  text: string;
  check: ContentCheck | null;
  checkError: string | null;
};

export type ClientPreview = {
  client: string;
  label: string;
  family: string;
  device: "desktop" | "mobile";
  theme: "light" | "dark";
  mobile: boolean;
  html: string;
  severity: "error" | "warning" | null;
  issues: string[];
  notes: string[];
  hints: string[];
};

export type SenderStatus = {
  warmingUp: boolean;
  sent: number;
  needed: number;
  score: number | null;
  grade: string | null;
  estimate: number | null;
  target: number | null;
  dailyLimit: number | null;
  unlimited: boolean;
  perHour: number | null;
  standing: string | null;
  factors: {
    key: string;
    label: string;
    score: number | null;
    weight: number;
    measured: boolean;
  }[];
};
