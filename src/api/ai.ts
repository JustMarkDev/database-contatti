import { invoke } from "@tauri-apps/api/core";
import type {
  AiReport,
  AiRun,
  AiStartRequest,
  OpenCodeStatus,
  ReviewList,
  SubqStatus,
  ApiKeyView,
} from "../types";

export const detectOpencode = () => invoke<OpenCodeStatus>("detect_opencode");
export const detectSubq = () => invoke<SubqStatus>("detect_subq");
export const getSubqApiKey = () => invoke<ApiKeyView>("get_subq_api_key");
export const setSubqApiKey = (apiKey: string) => invoke<ApiKeyView>("set_subq_api_key", { apiKey });
export const listAiRuns = () => invoke<AiRun[]>("list_ai_runs", { limit: 20 });
export const getResumableAiRun = () => invoke<AiRun | null>("get_resumable_ai_run");
export const startAiClassification = (request: AiStartRequest) =>
  invoke<AiReport>("start_ai_classification", { request });
export const pauseAiClassification = (runId: string) =>
  invoke("pause_ai_classification", { runId });
export const resumeAiClassification = (runId: string) =>
  invoke("resume_ai_classification", { runId });
export const cancelAiClassification = (runId: string) =>
  invoke("cancel_ai_classification", { runId });
export const listPendingReviews = () =>
  invoke<ReviewList>("list_classification_reviews", { status: "pending" });
export const approveReview = (reviewId: string) =>
  invoke("approve_classification_review", { reviewId });
export const rejectReview = (reviewId: string) =>
  invoke("reject_classification_review", { reviewId });
