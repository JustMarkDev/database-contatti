import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "../components/ui/toast";
import {
  approveReview,
  cancelAiClassification,
  detectOpencode,
  detectSubq,
  getResumableAiRun,
  listAiRuns,
  listPendingReviews,
  pauseAiClassification,
  rejectReview,
  resumeAiClassification,
  startAiClassification,
} from "../api/ai";
import { platform } from "../platform";
import { Button } from "../components/ui/button";
import { Card, CardContent } from "../components/ui/card";
import { Icon } from "../components/Icon";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { withOpenCodePrefs } from "../features/opencodePrefs";
import { Progress } from "../components/ui/progress";
import type {
  AiProgress,
  AiRun,
  AiStartRequest,
  OpenCodeStatus,
  Review,
  SubqStatus,
} from "../types";

const CASCADE_REQUEST: AiStartRequest = {
  thinking: true,
  contextSize: 4096,
  timeoutSeconds: 600,
  force: false,
  mode: "full",
  provider: "cascade",
  model: "subq-snap-1.3",
  decisionModel: "subq-snap-1.3",
  escalationProvider: "opencode",
  confidenceThreshold: 0.6,
  gapNoulThreshold: 0.55,
  subcategoryFloor: 0.5,
  cheapSkipSubAbove: 0.88,
};

const SUBQ_CHECK_MS = 5_000;
const OPENCODE_RETRY_MS = 15_000;
const OPENCODE_READY_RECHECK_MS = 5 * 60_000;

type Props = {
  active: boolean;
  onContactsChanged: () => void;
  onReviewCount: (value: number) => void;
  sharedDatabaseTotal: number;
  embedded?: boolean;
};

export function AiPage({
  active,
  onContactsChanged,
  onReviewCount,
  sharedDatabaseTotal,
  embedded = false,
}: Props) {
  const [opencode, setOpencode] = useState<OpenCodeStatus | null>(null);
  const [subq, setSubq] = useState<SubqStatus | null>(null);
  const [availabilityLoading, setAvailabilityLoading] = useState(true);
  const [progress, setProgress] = useState<AiProgress | null>(null);
  const [run, setRun] = useState<AiRun | null>(null);
  const [reviews, setReviews] = useState<Review[]>([]);
  const [reviewTotal, setReviewTotal] = useState(0);
  const [pendingAction, setPendingAction] = useState<"start" | "pause" | "resume" | "stop" | null>(
    null,
  );
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const mounted = useRef(true);
  const autoResumeStarted = useRef(false);
  const pendingProgressRef = useRef<AiProgress | null>(null);
  const progressFrameRef = useRef(0);
  const lifecycleTimerRef = useRef(0);
  const lastRunStatus = useRef<string | undefined>(undefined);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      if (progressFrameRef.current) cancelAnimationFrame(progressFrameRef.current);
      if (lifecycleTimerRef.current) window.clearTimeout(lifecycleTimerRef.current);
    };
  }, []);

  const refresh = useCallback(async () => {
    const pending = await listPendingReviews();
    if (!mounted.current) return;
    setReviews(pending.reviews);
    setReviewTotal(pending.total);
    onReviewCount(pending.total);
  }, [onReviewCount]);

  const refreshLifecycle = useCallback(async () => {
    const all = (await listAiRuns()) ?? [];
    const latest = all[0] ?? null;
    if (!mounted.current) return;
    setRun(latest);
    setPendingAction((action) => {
      if (!latest) return action;
      if (["start", "resume"].includes(action ?? "") && latest.status === "running") {
        setActionMessage(null);
        return null;
      }
      if (action === "pause" && ["pausing", "paused"].includes(latest.status)) return null;
      if (action === "stop" && latest.status === "cancelled") return null;
      return action;
    });
    return latest;
  }, []);

  const scheduleLifecycleRefresh = useCallback(() => {
    if (lifecycleTimerRef.current) return;
    lifecycleTimerRef.current = window.setTimeout(() => {
      lifecycleTimerRef.current = 0;
      void refreshLifecycle();
    }, 1_500);
  }, [refreshLifecycle]);

  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    let opencodePending = false;
    let opencodeReady = false;
    let opencodeCheckedAt = 0;
    setAvailabilityLoading(true);
    const checkSubq = () =>
      detectSubq()
        .then((value) => {
          if (!cancelled) setSubq(value);
        })
        .catch(() => {});
    const checkOpencode = async () => {
      if (opencodePending) return;
      opencodePending = true;
      try {
        const value = await detectOpencode();
        opencodeReady = value.available;
        if (!cancelled) setOpencode(value);
      } catch {
        opencodeReady = false;
      } finally {
        opencodePending = false;
        opencodeCheckedAt = Date.now();
      }
    };
    const tick = () => {
      void checkSubq();
      const wait = opencodeReady ? OPENCODE_READY_RECHECK_MS : OPENCODE_RETRY_MS;
      if (Date.now() - opencodeCheckedAt >= wait) void checkOpencode();
    };
    const onFocus = () => void checkOpencode();
    void Promise.all([checkSubq(), checkOpencode()]).then(() => {
      if (!cancelled) setAvailabilityLoading(false);
    });
    const interval = window.setInterval(tick, SUBQ_CHECK_MS);
    window.addEventListener("focus", onFocus);
    return () => {
      cancelled = true;
      window.clearInterval(interval);
      window.removeEventListener("focus", onFocus);
    };
  }, [active]);

  const providerAvailable = (subq?.available ?? false) && (opencode?.available ?? false);

  useEffect(() => {
    const previous = lastRunStatus.current;
    lastRunStatus.current = run?.status;
    const wasActive = previous === "running" || previous === "pausing";
    const isActive = run?.status === "running" || run?.status === "pausing";
    if (wasActive && !isActive) onContactsChanged();
  }, [onContactsChanged, run?.status]);

  useEffect(() => {
    let cleanup: (() => void) | undefined;
    void platform
      .listen<AiProgress>("ai-progress", (event) => {
        pendingProgressRef.current = event.payload;
        if (!progressFrameRef.current) {
          progressFrameRef.current = requestAnimationFrame(() => {
            progressFrameRef.current = 0;
            const latest = pendingProgressRef.current;
            if (latest) setProgress(latest);
          });
        }
        scheduleLifecycleRefresh();
      })
      .then((fn) => {
        cleanup = fn;
      });
    return () => cleanup?.();
  }, [scheduleLifecycleRefresh]);

  useEffect(() => {
    if (!active) return;
    void getResumableAiRun()
      .then((value) => {
        if (value) setRun(value);
        return Promise.all([refreshLifecycle(), refresh()]);
      })
      .catch((error) => toast.error(String(error)));
  }, [active, getResumableAiRun, refresh, refreshLifecycle]);

  useEffect(() => {
    if (!active || !providerAvailable || autoResumeStarted.current) return;
    autoResumeStarted.current = true;
    void getResumableAiRun()
      .then((value) => {
        if (!value || value.interruption_reason !== "Pausa automatica alla chiusura dell'app") {
          return;
        }
        setRun(value);
        setPendingAction("resume");
        setActionMessage("Ripresa automatica…");
        return resumeAiClassification(value.id)
          .then(() => refresh())
          .catch((error) => toast.error(String(error)))
          .finally(() => {
            if (mounted.current) {
              setPendingAction(null);
              setActionMessage(null);
            }
          });
      })
      .catch(() => {});
  }, [active, getResumableAiRun, providerAvailable, refresh, resumeAiClassification]);

  useEffect(() => {
    if (!run?.id || !["running", "pausing"].includes(run.status)) return;
    const interval = window.setInterval(() => {
      void refreshLifecycle();
    }, 1_000);
    return () => window.clearInterval(interval);
  }, [refreshLifecycle, run?.id, run?.status]);

  const runActive = Boolean(run && ["running", "pausing"].includes(run.status));
  const runPaused = run?.status === "paused";
  const total = progress?.total || run?.total || sharedDatabaseTotal || 0;
  const processed = progress?.processed ?? run?.processed ?? 0;
  const percent =
    total > 0 ? Math.min(100, Math.max(0, Math.floor((processed * 1000) / total) / 10)) : 0;
  const percentLabel =
    total > 0 && processed > 0 && percent < 0.1
      ? "<0.1"
      : percent.toFixed(percent % 1 === 0 ? 0 : 1);

  async function startReclassifyAll() {
    const confirmed = await confirmDialog({
      title: "Riclassificare tutto il database?",
      description:
        "Rielabora tutti i contatti, anche quelli già classificati, con il modello scelto nelle Impostazioni. Richiede più tempo e più crediti.",
      actionLabel: "Riclassifica tutto",
      cancelLabel: "Annulla",
    });
    if (confirmed) await start(true);
  }

  async function start(force = false) {
    setPendingAction("start");
    setActionMessage("Avvio…");
    setProgress(null);
    try {
      window.setTimeout(() => void refreshLifecycle(), 50);
      await startAiClassification(withOpenCodePrefs({ ...CASCADE_REQUEST, force }));
      await refresh();
      await refreshLifecycle();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setPendingAction(null);
      setActionMessage(null);
    }
  }

  async function pause() {
    if (!run) return;
    setPendingAction("pause");
    setActionMessage("Pausa…");
    try {
      await pauseAiClassification(run.id);
      await refreshLifecycle();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setPendingAction(null);
      setActionMessage(null);
    }
  }

  async function resume() {
    if (!run) return;
    setPendingAction("resume");
    setActionMessage("Ripresa…");
    try {
      await resumeAiClassification(run.id);
      await refresh();
      await refreshLifecycle();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setPendingAction(null);
      setActionMessage(null);
    }
  }

  async function stop() {
    if (!run) return;
    setPendingAction("stop");
    setActionMessage("Arresto…");
    try {
      await cancelAiClassification(run.id);
      await refreshLifecycle();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setPendingAction(null);
      setActionMessage(null);
    }
  }

  const primaryDisabled =
    Boolean(pendingAction) ||
    (!runActive && !runPaused && !providerAvailable) ||
    run?.status === "pausing";

  const primaryLabel = (() => {
    if (pendingAction === "start") return "Avvio…";
    if (pendingAction === "resume") return "Ripresa…";
    if (pendingAction === "pause") return "Pausa…";
    if (run?.status === "pausing") return "Arresto in corso…";
    if (runActive) return "Ferma";
    if (runPaused) return "Riprendi";
    return "Completa i dati";
  })();

  async function onPrimary() {
    if (runActive) {
      await pause();
      return;
    }
    if (runPaused) {
      await resume();
      return;
    }
    await start();
  }

  if (!active) return null;

  const content = (
    <>
      <Card className="island-section ai-panel" aria-label="Completamento dei dati">
        <CardContent className="ai-simple">
          <div className="ai-primary-row">
            <div className="ai-state">
              <span className="ai-kicker">Stato</span>
              <strong>{runActive ? "In corso" : runPaused ? "In pausa" : "Pronto"}</strong>
            </div>
            <div className="actions-row">
              <Button onClick={() => void onPrimary()} disabled={primaryDisabled}>
                <Icon
                  name={runActive ? "pause" : runPaused ? "play" : "sparkle"}
                  size={16}
                  className="size-4"
                />
                {primaryLabel}
              </Button>
              {(runActive || runPaused) && (
                <Button
                  variant="outline"
                  onClick={() => void stop()}
                  disabled={Boolean(pendingAction)}
                >
                  {pendingAction === "stop" ? "Arresto…" : "Annulla"}
                </Button>
              )}
            </div>
          </div>

          {!availabilityLoading && !providerAvailable && (
            <p className="ai-provider-status is-down" role="status">
              {!subq?.available
                ? `SubQ Snap non pronto${subq?.error ? `: ${subq.error}` : ""} (vedi Impostazioni)`
                : `OpenCode non pronto${opencode?.error ? `: ${opencode.error}` : ""} (vedi Impostazioni)`}
            </p>
          )}

          {(runActive || runPaused || processed > 0) && (
            <div className="ai-progress-block" aria-label="Avanzamento">
              <div className="ai-progress-line">
                <strong>{percentLabel}%</strong>
                <span>
                  {processed.toLocaleString("it-IT")} di{" "}
                  {total ? total.toLocaleString("it-IT") : "…"}
                </span>
              </div>
              <Progress value={total > 0 ? Math.min(100, Math.round(percent)) : null} />
              {actionMessage && <p>{actionMessage}</p>}
              {run?.interruption_reason && <p>{run.interruption_reason}</p>}
            </div>
          )}

          {!runActive && !runPaused && (
            <div className="ai-secondary-row">
              <Button
                variant="outline"
                size="sm"
                onClick={() => void startReclassifyAll()}
                disabled={primaryDisabled}
              >
                Rifai tutto
              </Button>
            </div>
          )}
        </CardContent>
      </Card>

      {reviews.length > 0 && (
        <div className="island-section ai-reviews" aria-label="Proposte da approvare">
          <header className="section-heading">
            <h2>
              Proposte da approvare
              <span className="ai-review-count">{reviewTotal.toLocaleString("it-IT")}</span>
            </h2>
          </header>
          <div className="review-list">
            {reviews.map((review) => (
              <article className="review-card" key={review.id}>
                <div>
                  <strong>{review.email}</strong>
                  <p>
                    {review.proposed_category}
                    {review.proposed_subcategory ? ` / ${review.proposed_subcategory}` : ""}
                  </p>
                </div>
                <div className="actions-row">
                  <Button
                    size="sm"
                    onClick={() =>
                      void approveReview(review.id)
                        .then(() => {
                          onContactsChanged();
                          return refresh();
                        })
                        .catch((error) => toast.error(String(error)))
                    }
                  >
                    Approva
                  </Button>
                  <Button
                    variant="outline"
                    size="sm"
                    onClick={() =>
                      void rejectReview(review.id)
                        .then(() => {
                          onContactsChanged();
                          return refresh();
                        })
                        .catch((error) => toast.error(String(error)))
                    }
                  >
                    Rifiuta
                  </Button>
                </div>
              </article>
            ))}
          </div>
        </div>
      )}
    </>
  );

  if (embedded) return content;

  return (
    <section className="content-island" aria-label="Completa i dati">
      <div className="island-section island-section-header">
        <header className="topbar">
          <div>
            <h1>Completa i dati</h1>
            <p className="topbar-description">
              L'app completa categoria e località in background. Tu approvi solo i casi incerti.
            </p>
          </div>
        </header>
      </div>
      {content}
    </section>
  );
}
