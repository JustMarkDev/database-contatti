import { useCallback, useEffect, useState, type ReactNode } from "react";
import {
  createAutomation,
  deleteAutomation,
  getMcpCommand,
  listAutomations,
  runAutomationNow,
  updateAutomation,
  type Automation,
  type AutomationKind,
} from "../api/automations";
import { Badge } from "../components/ui/badge";
import { Button } from "../components/ui/button";
import { confirmDialog } from "../components/ui/confirm-dialog";
import { Input } from "../components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../components/ui/select";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "../components/ui/table";
import { toast } from "../components/ui/toast";
import { platform } from "../platform";

type JobChoice = "contact_search" | "ai_enrichment" | "ai_reclassify";

const JOB_CHOICES: { value: JobChoice; label: string }[] = [
  { value: "contact_search", label: "Cerca contatti" },
  { value: "ai_enrichment", label: "Arricchisci database" },
  { value: "ai_reclassify", label: "Riclassifica tutto" },
];

const FREQUENCIES: { value: string; label: string; minutes: number | null }[] = [
  { value: "once", label: "Una volta, subito", minutes: null },
  { value: "60", label: "Ogni ora", minutes: 60 },
  { value: "360", label: "Ogni 6 ore", minutes: 360 },
  { value: "1440", label: "Ogni giorno", minutes: 1440 },
  { value: "10080", label: "Ogni settimana", minutes: 10080 },
];

function frequencyLabel(minutes: number | null) {
  if (minutes === null) return "Una volta";
  const known = FREQUENCIES.find((entry) => entry.minutes === minutes);
  if (known) return known.label;
  if (minutes % 1440 === 0) return `Ogni ${minutes / 1440} giorni`;
  if (minutes % 60 === 0) return `Ogni ${minutes / 60} ore`;
  return `Ogni ${minutes} minuti`;
}

function formatWhen(value: string | null) {
  if (!value) return "—";
  return new Date(value).toLocaleString("it-IT", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="settings-group" aria-label={title}>
      <header className="settings-group-head">
        <h2>{title}</h2>
      </header>
      <div className="settings-group-body">{children}</div>
    </section>
  );
}

function nextLabel(job: Automation) {
  if (job.status === "running") return "In corso";
  if (!job.enabled) return job.every_minutes === null && job.run_count > 0 ? "Fatta" : "In pausa";
  return formatWhen(job.next_run_at);
}

export function AutomationsTab({ active }: { active: boolean }) {
  const [jobs, setJobs] = useState<Automation[]>([]);
  const [choice, setChoice] = useState<JobChoice>("contact_search");
  const [request, setRequest] = useState("");
  const [frequency, setFrequency] = useState("1440");
  const [saving, setSaving] = useState(false);
  const [mcpCommand, setMcpCommand] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setJobs(await listAutomations());
    } catch (error) {
      toast.error(String(error));
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    void refresh();
    void getMcpCommand().then(setMcpCommand, () => setMcpCommand(null));
    const interval = window.setInterval(() => void refresh(), 15_000);
    const unlisten = platform.listen("automations-changed", () => void refresh());
    return () => {
      window.clearInterval(interval);
      void unlisten.then((stop) => stop()).catch(() => undefined);
    };
  }, [active, refresh]);

  async function add() {
    const kind: AutomationKind = choice === "contact_search" ? "contact_search" : "ai_enrichment";
    if (kind === "contact_search" && !request.trim()) {
      toast.error("Scrivi cosa cercare, per esempio «pro loco in Lombardia».");
      return;
    }
    setSaving(true);
    try {
      await createAutomation({
        kind,
        request: kind === "contact_search" ? request.trim() : undefined,
        reclassifyAll: choice === "ai_reclassify",
        everyMinutes: FREQUENCIES.find((entry) => entry.value === frequency)?.minutes ?? null,
      });
      setRequest("");
      toast.success("Automazione aggiunta.");
      await refresh();
    } catch (error) {
      toast.error(String(error));
    } finally {
      setSaving(false);
    }
  }

  async function act(work: () => Promise<unknown>, message?: string) {
    try {
      await work();
      if (message) toast.success(message);
      await refresh();
    } catch (error) {
      toast.error(String(error));
    }
  }

  async function remove(job: Automation) {
    const confirmed = await confirmDialog({
      title: "Eliminare l'automazione?",
      description: `«${job.label}» non verrà più eseguita. I risultati già trovati restano.`,
      actionLabel: "Elimina",
      cancelLabel: "Annulla",
      variant: "destructive",
    });
    if (confirmed) await act(() => deleteAutomation(job.id), "Automazione eliminata.");
  }

  async function copyCommand() {
    if (!mcpCommand) return;
    try {
      await navigator.clipboard.writeText(mcpCommand);
      toast.success("Comando copiato.");
    } catch {
      toast.error("Copia non riuscita: seleziona il testo e copialo a mano.");
    }
  }

  return (
    <>
      <Group title="Automazioni">
        <p className="settings-note">
          L'app le esegue da sola mentre è aperta, una alla volta e solo quando non stai già
          cercando o arricchendo. Usano il modello e le pagine per sito scelti qui nelle
          Impostazioni. Se l'app era chiusa, partono alla prossima apertura.
        </p>
        <form
          className="flex flex-wrap items-center gap-2"
          aria-label="Nuova automazione"
          onSubmit={(event) => {
            event.preventDefault();
            void add();
          }}
        >
          <Select value={choice} onValueChange={(value) => setChoice(value as JobChoice)}>
            <SelectTrigger aria-label="Tipo di automazione" className="w-48">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {JOB_CHOICES.map((entry) => (
                <SelectItem key={entry.value} value={entry.value}>
                  {entry.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          {choice === "contact_search" && (
            <Input
              aria-label="Cosa cercare"
              className="min-w-64 flex-1"
              placeholder="Per esempio: pro loco in Lombardia"
              value={request}
              onChange={(event) => setRequest(event.target.value)}
            />
          )}
          <Select value={frequency} onValueChange={(value) => setFrequency(value as string)}>
            <SelectTrigger aria-label="Frequenza" className="w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {FREQUENCIES.map((entry) => (
                <SelectItem key={entry.value} value={entry.value}>
                  {entry.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button type="submit" disabled={saving}>
            Aggiungi
          </Button>
        </form>
        {jobs.length === 0 ? (
          <p className="settings-note">Nessuna automazione.</p>
        ) : (
          <Table aria-label="Elenco automazioni">
            <TableHeader>
              <TableRow>
                <TableHead>Attività</TableHead>
                <TableHead>Frequenza</TableHead>
                <TableHead>Prossima</TableHead>
                <TableHead>Ultimo esito</TableHead>
                <TableHead />
              </TableRow>
            </TableHeader>
            <TableBody>
              {jobs.map((job) => (
                <TableRow key={job.id}>
                  <TableCell>
                    <div className="flex flex-col gap-1">
                      <span>{job.label}</span>
                      {job.created_by === "mcp" && (
                        <Badge variant="outline" className="self-start">
                          da agente esterno
                        </Badge>
                      )}
                    </div>
                  </TableCell>
                  <TableCell>{frequencyLabel(job.every_minutes)}</TableCell>
                  <TableCell>{nextLabel(job)}</TableCell>
                  <TableCell>
                    {job.last_outcome ? (
                      <div className="flex flex-col gap-1">
                        <Badge
                          className="self-start"
                          variant={job.last_outcome === "ok" ? "default" : "warning"}
                        >
                          {job.last_outcome === "ok" ? "Riuscita" : "Errore"} ·{" "}
                          {formatWhen(job.last_finished_at)}
                        </Badge>
                        {job.last_summary && (
                          <span className="settings-note">{job.last_summary}</span>
                        )}
                      </div>
                    ) : (
                      "—"
                    )}
                  </TableCell>
                  <TableCell>
                    <div className="flex flex-wrap justify-end gap-1">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={job.status === "running"}
                        onClick={() =>
                          void act(
                            () => runAutomationNow(job.id),
                            "Partirà entro mezzo minuto, se l'app è libera.",
                          )
                        }
                      >
                        Avvia ora
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={() =>
                          void act(() => updateAutomation(job.id, { enabled: !job.enabled }))
                        }
                      >
                        {job.enabled ? "Pausa" : "Riprendi"}
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        onClick={() => void remove(job)}
                      >
                        Elimina
                      </Button>
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Group>
      <Group title="Agenti esterni (MCP)">
        <p className="settings-note">
          Un assistente esterno (Claude, OpenCode, altri client MCP) può leggere i contatti, gestire
          la blacklist, eliminare contatti, aggiungere al database i contatti trovati e creare
          automazioni come quelle qui sopra. Registra questo comando nel client come server MCP. I
          dati che legge vengono inviati al fornitore dell'assistente.
        </p>
        {mcpCommand && (
          <div className="flex flex-wrap items-center gap-2">
            <code className="settings-code" aria-label="Comando MCP">
              {mcpCommand}
            </code>
            <Button type="button" variant="outline" size="sm" onClick={() => void copyCommand()}>
              Copia
            </Button>
          </div>
        )}
      </Group>
    </>
  );
}
