import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { getCampaignDetails, listCampaignRecipients } from "../api/email";
import { formatContactKind } from "../features/contactFormat";
import { AUDIENCE_KEYS, recallAudience, usesDatabase } from "../features/emailSession";
import type {
  CampaignDetails,
  CampaignRecipient,
  CampaignSummary,
  GroupCount,
  RecipientStatus,
} from "../types";
import { SingleSelect } from "./SingleSelect";
import { Badge } from "./ui/badge";
import { Button } from "./ui/button";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";

const STATUS_LABELS: Record<RecipientStatus, string> = {
  queued: "In coda",
  attempting: "In partenza",
  accepted: "Accettata",
  sent: "Partita",
  delivered: "Consegnata",
  bounced: "Rimbalzata",
  complained: "Spam",
  rejected: "Rifiutata",
  rendering_failed: "Errore",
  delayed: "Rimandata",
  suppressed: "Bloccata",
  canceled: "Annullata",
  acceptance_unknown: "Incerta",
  simulated: "Prova",
};

const STATUS_OPTIONS = [
  { value: "", label: "Tutti" },
  ...Object.entries(STATUS_LABELS).map(([value, label]) => ({ value, label })),
];

const BAD = new Set<string>(["bounced", "complained", "rejected", "rendering_failed"]);
const SHOWN_GROUPS = 8;

const number = (value: number) => value.toLocaleString("it-IT");
const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="contact-details-section" aria-label={title}>
      <h3>{title}</h3>
      {children}
    </section>
  );
}

function Filters({ campaignId }: { campaignId: string }) {
  const [saved] = useState(() => recallAudience(campaignId));
  if (!saved) return null;
  const { audience } = saved;
  const groups = usesDatabase(audience) ? audience.groups : [];
  return (
    <Section title="Filtri">
      {audience.list && (
        <div className="email-chips">
          <span className="email-chip">
            <strong>{audience.list.name}</strong>
          </span>
        </div>
      )}
      {groups.map((group, index) => (
        <div className="email-chips" key={index}>
          {AUDIENCE_KEYS.flatMap((key) =>
            (["include", "exclude"] as const).flatMap((side) =>
              group[key][side].map((value) => (
                <span
                  key={`${key}-${side}-${value}`}
                  className="email-chip"
                  data-excluded={side === "exclude"}
                >
                  {side === "exclude" && <span className="text-faint">tranne</span>}
                  <strong>
                    {key === "contactKind"
                      ? `Contatto ${formatContactKind(value).toLowerCase()}`
                      : value}
                  </strong>
                </span>
              )),
            ),
          )}
          {group.includeUnknownArea && (
            <span className="email-chip">
              <strong>Anche senza zona</strong>
            </span>
          )}
          {group.excludeUnknownArea && (
            <span className="email-chip" data-excluded="true">
              <span className="text-faint">tranne</span>
              <strong>Senza zona</strong>
            </span>
          )}
        </div>
      ))}
    </Section>
  );
}

function Breakdown({ title, groups }: { title: string; groups: GroupCount[] }) {
  const [all, setAll] = useState(false);
  if (groups.length === 0) return null;
  const shown = all ? groups : groups.slice(0, SHOWN_GROUPS);
  return (
    <Section title={title}>
      <dl>
        {shown.map((group) => (
          <div key={group.name}>
            <dt>{group.name}</dt>
            <dd>{number(group.count)}</dd>
          </div>
        ))}
      </dl>
      {groups.length > shown.length && (
        <button type="button" className="email-link" onClick={() => setAll(true)}>
          Altri {number(groups.length - shown.length)}
        </button>
      )}
    </Section>
  );
}

function Recipients({ campaignId }: { campaignId: string }) {
  const [status, setStatus] = useState("");
  const [rows, setRows] = useState<CampaignRecipient[]>([]);
  const [cursor, setCursor] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const run = useRef(0);

  const load = useCallback(
    async (from: string | null) => {
      const current = ++run.current;
      setLoading(true);
      setError(null);
      try {
        const page = await listCampaignRecipients(campaignId, status || null, from);
        if (current !== run.current) return;
        setRows((before) => (from ? [...before, ...page.recipients] : page.recipients));
        setCursor(page.nextCursor);
      } catch (error) {
        if (current === run.current) setError(errorText(error));
      } finally {
        if (current === run.current) setLoading(false);
      }
    },
    [campaignId, status],
  );

  useEffect(() => {
    setRows([]);
    setCursor(null);
    void load(null);
    return () => {
      run.current += 1;
    };
  }, [load]);

  return (
    <Section title="Invii">
      <SingleSelect
        label="Esito"
        placeholder="Tutti"
        value={status}
        options={STATUS_OPTIONS}
        onChange={setStatus}
      />
      <ul className="campaign-recipients">
        {rows.map((row) => (
          <li key={row.id}>
            <span>{row.email}</span>
            <Badge
              variant={
                BAD.has(row.status)
                  ? "destructive"
                  : row.status === "delivered"
                    ? "default"
                    : "secondary"
              }
            >
              {STATUS_LABELS[row.status as RecipientStatus] ?? row.status}
            </Badge>
          </li>
        ))}
      </ul>
      {error && <p className="email-metrics-warning">{error}</p>}
      {!loading && !error && rows.length === 0 && <p className="settings-note">Nessun invio</p>}
      {(loading || cursor || error) && (
        <Button
          variant="outline"
          size="sm"
          disabled={loading}
          onClick={() => void load(error && rows.length === 0 ? null : cursor)}
        >
          {loading ? "Carico…" : error ? "Riprova" : "Altri"}
        </Button>
      )}
    </Section>
  );
}

function Details({
  campaign,
  stateLabel,
  onDuplicate,
  children,
}: {
  campaign: CampaignSummary;
  stateLabel: string;
  onDuplicate: () => void;
  children: ReactNode;
}) {
  const [details, setDetails] = useState<CampaignDetails | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    getCampaignDetails(campaign.id).then(
      (loaded) => current && setDetails(loaded),
      (error) => current && setError(errorText(error)),
    );
    return () => {
      current = false;
    };
  }, [campaign.id]);

  const created = campaign.createdAt
    ? new Date(campaign.createdAt).toLocaleString("it-IT", {
        dateStyle: "medium",
        timeStyle: "short",
      })
    : null;
  const started = Object.values(campaign.counts).reduce((sum, count) => sum + count, 0);
  const waiting = ["sending", "paused", "scheduled", "preparing"].includes(campaign.state)
    ? Math.max(0, (campaign.recipients ?? 0) - started)
    : 0;
  const note = campaign.pauseReason ?? campaign.guard ?? campaign.error ?? campaign.waiting;

  return (
    <>
      <SheetHeader className="p-5 pr-14">
        <SheetTitle className="truncate">
          {campaign.name || campaign.subject || "Senza nome"}
        </SheetTitle>
        <SheetDescription>{[stateLabel, created].filter(Boolean).join(" · ")}</SheetDescription>
        <div className="actions-row pt-2">
          <Button size="sm" onClick={onDuplicate}>
            Duplica
          </Button>
        </div>
      </SheetHeader>
      <Section title="Risultati">
        {note && <p className="settings-note email-campaign-note">{note}</p>}
        <dl>
          {campaign.recipients !== null && (
            <div>
              <dt>Destinatari</dt>
              <dd>{number(campaign.recipients)}</dd>
            </div>
          )}
          {waiting > 0 && (
            <div>
              <dt>Da inviare</dt>
              <dd>{number(waiting)}</dd>
            </div>
          )}
        </dl>
        {children}
      </Section>
      <Filters campaignId={campaign.id} />
      {error && <p className="email-metrics-warning px-5">{error}</p>}
      {details && (
        <>
          <Breakdown title="Categorie" groups={details.categories} />
          <Breakdown title="Zone" groups={details.areas} />
          <Section title="Messaggio">
            <dl>
              <div>
                <dt>Oggetto</dt>
                <dd>{details.subject || "—"}</dd>
              </div>
            </dl>
            {details.html && (
              <iframe
                title="Messaggio inviato"
                sandbox=""
                srcDoc={details.html}
                className="campaign-message"
              />
            )}
          </Section>
        </>
      )}
      <Recipients campaignId={campaign.id} />
    </>
  );
}

export function CampaignSheet({
  campaign,
  stateLabel,
  onClose,
  onDuplicate,
  children,
}: {
  campaign: CampaignSummary | null;
  stateLabel: string;
  onClose: () => void;
  onDuplicate: (id: string) => void;
  children: ReactNode;
}) {
  return (
    <Sheet open={campaign !== null} onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="contact-details gap-0 overflow-y-auto pb-3 data-[side=right]:sm:max-w-xl">
        {campaign && (
          <Details
            key={campaign.id}
            campaign={campaign}
            stateLabel={stateLabel}
            onDuplicate={() => onDuplicate(campaign.id)}
          >
            {children}
          </Details>
        )}
      </SheetContent>
    </Sheet>
  );
}
