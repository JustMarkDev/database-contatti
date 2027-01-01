import { invoke } from "@tauri-apps/api/core";
import { aiChoice } from "../features/opencodePrefs";
import type {
  AudienceChange,
  AudiencePreview,
  CampaignAudience,
  CampaignDetails,
  CampaignPlan,
  CampaignRecipientPage,
  CampaignSummary,
  ClientPreview,
  DraftReview,
  DraftState,
  EmailCheckStatus,
  EmailContent,
  EmailDocument,
  EmailImage,
  EmailPacing,
  EmailSetup,
  LoadedDraft,
  ProposalFile,
  RecipientList,
  Revision,
  SenderStatus,
} from "../types";

export const getEmailSetup = () => invoke<EmailSetup>("get_email_setup");
export const setNightmailApiKey = (apiKey: string) =>
  invoke<EmailSetup>("set_nightmail_api_key", { apiKey });
export const saveEmailProfile = (profile: {
  senderEmail: string;
  senderName: string;
  postalAddress?: string;
}) => invoke<EmailSetup>("save_email_profile", { profile });
export const getSenderStatus = () => invoke<SenderStatus>("get_sender_status");
export const previewCampaignAudience = (audience: CampaignAudience) =>
  invoke<AudiencePreview>("preview_campaign_audience", { audience });
export const planEmailCampaign = (input: {
  request: string;
  message: string | null;
  keepLayout: boolean;
  recipients: RecipientList | null;
  combine: boolean;
  audience?: CampaignAudience;
}) => invoke<CampaignPlan>("plan_email_campaign", { ...input, ...aiChoice() });
export const loadEmailRecipients = (paths: string[], base: RecipientList | null) =>
  invoke<RecipientList>("load_email_recipients", { paths, base });
export const changeEmailAudience = (input: {
  audience: CampaignAudience;
  summary: string;
  instruction: string;
}) => invoke<AudienceChange>("change_email_audience", { input, ...aiChoice() });
export const reviseEmailCampaign = (input: {
  campaignId: string | null;
  subject: string;
  previewText: string;
  html: string;
  images: { src: string; name: string }[];
  instruction: string;
  problems: string[];
  audience?: string;
  polish?: boolean;
}) => invoke<Revision>("revise_email_campaign", { input, ...aiChoice() });
export const saveEmailDraft = (draft: EmailContent & { id: string | null }) =>
  invoke<DraftState>("save_email_draft", { draft });
export const formatEmailHtml = (html: string) => invoke<string>("format_email_html", { html });
export const emailImageData = (attachmentIds: string[]) =>
  invoke<Record<string, string>>("email_image_data", { attachmentIds });
export const warmEmailAi = () => invoke("warm_email_ai");
export const loadEmailDraft = (campaignId: string) =>
  invoke<LoadedDraft>("load_email_draft", { campaignId });
export const reviewEmailDraft = (campaignId: string) =>
  invoke<DraftReview>("review_email_draft", { campaignId });
export const previewEmailClient = (
  campaignId: string,
  client: string,
  device: "desktop" | "mobile",
  theme: "light" | "dark",
) => invoke<ClientPreview>("preview_email_client", { campaignId, client, device, theme });
export const extractEmailDocument = (path: string) =>
  invoke<EmailDocument>("extract_email_document", { path });
export const readProposalFile = (path: string, folder: string | null, reference: string) =>
  invoke<ProposalFile | null>("read_proposal_file", { path, folder, reference });
export const uploadEmailImage = (path: string) =>
  invoke<EmailImage>("upload_email_image", { path });
export const fetchEmailImage = (url: string) => invoke<string>("fetch_email_image", { url });
export const importEmailImages = (html: string) =>
  invoke<{ html: string; images: EmailImage[]; dropped: number }>("import_email_images", { html });
export const attachEmailAudience = (campaignId: string, audience: CampaignAudience) =>
  invoke<CampaignSummary>("attach_email_audience", { campaignId, audience });
export const discardEmailDraft = (campaignId: string) =>
  invoke("discard_email_draft", { campaignId });
export const sendEmailCampaignTest = (campaignId: string, to: string) =>
  invoke("send_email_campaign_test", { campaignId, to });
export const launchEmailCampaign = (campaignId: string, pacing: EmailPacing) =>
  invoke<CampaignSummary>("launch_email_campaign", { campaignId, pacing });
export const setEmailCampaignPacing = (
  campaignId: string,
  update: { perDay?: number | null; rateShare?: number | null; autoPause?: boolean },
) => invoke<CampaignSummary>("set_email_campaign_pacing", { campaignId, update });
export const controlEmailCampaign = (campaignId: string, action: "pause" | "resume" | "cancel") =>
  invoke<CampaignSummary>("control_email_campaign", { campaignId, action });
export const listEmailCampaigns = () => invoke<CampaignSummary[]>("list_email_campaigns");
export const getCampaignDetails = (campaignId: string) =>
  invoke<CampaignDetails>("get_email_campaign_details", { campaignId });
export const listCampaignRecipients = (
  campaignId: string,
  status: string | null,
  cursor: string | null,
) =>
  invoke<CampaignRecipientPage>("list_email_campaign_recipients", { campaignId, status, cursor });
export const syncEmailSuppressions = () =>
  invoke<{ checked: number; added: number; pushed: number }>("sync_email_suppressions");
export const getEmailCheckStatus = () => invoke<EmailCheckStatus>("get_email_check_status");
export const setEmailChecksPaused = (paused: boolean) =>
  invoke<EmailCheckStatus>("set_email_checks_paused", { paused });
