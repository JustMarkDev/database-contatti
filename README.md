# Database Contatti

App desktop locale per importare, cercare, classificare ed esportare contatti
email. React per l'interfaccia, Tauri/Rust per il runtime, SQLite per i dati.
Funziona su Windows e macOS; Linux non è supportato.

## Cosa fa

- **Contatti**: importa fogli di calcolo e file di testo (`.xlsx`, `.xlsm`,
  `.xlsb`, `.xla`, `.xlam`, `.ods`, `.odt`, `.csv`, `.tsv`, `.txt`), filtra,
  esporta e completa i dati con l'IA.
- **Cerca**: trova nuovi contatti sul web da una richiesta a parole tue. I
  risultati restano separati finché non scegli **Aggiungi al database**.
- **Email**: prepara una campagna da una proposta PDF, DOCX, HTML, TXT o
  Markdown e la invia tramite Nightmail.
- **Esclusi**: indirizzi che non compaiono mai tra i contatti né negli export.
- **Impostazioni**: chiavi API, modelli, limiti di spesa e copie di sicurezza.

## Installazione

Su Windows scarica l'installer dalla pagina **Releases**. Non ha una firma di
codice: se SmartScreen lo blocca, scegli **Ulteriori informazioni → Esegui
comunque**. L'app si aggiorna da sola all'avvio.

Su macOS non ci sono pacchetti pubblicati: usa una build locale.

## Sviluppo

Servono Bun, Rust stabile, `cargo-nextest` e le
[dipendenze di Tauri 2](https://v2.tauri.app/start/prerequisites/).

```sh
bun install --frozen-lockfile
bun run tauri dev
```

| Comando               | Cosa fa                                         |
| --------------------- | ----------------------------------------------- |
| `bun run check`       | Formato, lint e tipi                            |
| `bun run test`        | Test frontend e Rust                            |
| `bun run formal`      | [Modelli TLA](verification/tla/README.md)       |
| `bun run audit`       | Vulnerabilità note (richiede `cargo-audit`)     |
| `bun run tauri build` | Pacchetti in `src-tauri/target/release/bundle/` |

I benchmark `test:performance`, `test:cascade` e `test:snap-tuning` sono in
`package.json`. Gli ultimi due chiamano servizi a pagamento.

### Servizi esterni

| Servizio    | Uso                             | Configurazione                       |
| ----------- | ------------------------------- | ------------------------------------ |
| SubQ Snap   | Classificazione                 | Impostazioni o `SUBQ_API_KEY`        |
| OpenCode v2 | Nuove etichette, ricerca, email | `opencode auth login`                |
| context.dev | Lettura e ricerca dei siti      | Impostazioni o `CONTEXT_DEV_API_KEY` |
| Nightmail   | Invio campagne e disiscrizioni  | Impostazioni                         |

### Codice

- `src/`: interfaccia. `api/` contiene i comandi Tauri tipizzati, `pages/` le
  schermate, `features/` la logica pura.
- `src-tauri/src/`: backend. `lib.rs` registra i comandi, `schema/` contiene le
  migrazioni.

### Regole per contribuire

- Esegui `bun run check` e `bun run test` prima di consegnare.
- Ogni modifica allo schema è una migrazione versionata, transazionale,
  idempotente e coperta da test.
- Se cambi un comando Tauri, aggiorna insieme API tipizzate e test.
- I comandi che usano SQLite o il disco sono `async` e passano da
  `database::blocking`.
- Usa solo dati sintetici (`utente@example.test`). Il corpus reale resta in
  `data/email/`, ignorata da Git; senza corpus i test che lo leggono vengono
  saltati.

### Release

A ogni push su `main` i titoli delle PR decidono la release: `fix` e `perf` alzano
la patch, `feat` la minor, `!` o `BREAKING CHANGE:` la major; gli altri tipi non
ne creano. La versione viene impostata durante la build, quindi quella nel
repository può essere più vecchia. Se la build fallisce dopo la creazione del tag, rilancia **Release** da
GitHub Actions indicando quel tag.

Gli aggiornamenti sono firmati con il secret `TAURI_SIGNING_PRIVATE_KEY`. Se la
chiave va persa, le installazioni esistenti non possono più aggiornarsi e vanno
reinstallate a mano.

## Assistenti (MCP)

L'app avviata con `--mcp` è un server MCP. Il comando esatto è in
**Impostazioni → Servizi**; per esempio, con Claude Code:

```sh
claude mcp add contatti -- "/percorso/Database Contatti" --mcp
```

L'assistente può leggere, importare, esportare e cercare contatti, e anche
eliminarli in modo permanente. Ricerche, importazioni e completamento dei dati
partono solo mentre l'app è aperta. I dati letti arrivano al fornitore
dell'assistente.

## Dati e privacy

Il database resta sul computer, ma alcune funzioni inviano dati all'esterno:

- **Completa i dati** invia i contatti a SubQ Snap e, quando serve una nuova
  etichetta, a OpenCode.
- **Cerca** legge i siti già noti e le fonti web, poi cerca siti nuovi se non trova
  indirizzi. Gli archivi open data di **Fonti** li importi solo tu.
- **Siti in coda**: le liste restano in coda finché non sono finite. Il primo giro usa
  anche i crediti, poi solo le letture gratuite. Finite quelle, riprende il giorno dopo.
- **Monitoraggio**: spento di default. Ogni elenco attivo consuma crediti context.dev.
- **Cerca** invia a context.dev ricerche e indirizzi dei siti, mai il database. Il
  testo dei siti può arrivare a SubQ Snap e al modello OpenCode scelto.
- **Email** usa l'IA per preparare il messaggio e Nightmail per inviarlo.
- **Verifica caselle**: mentre l'app è aperta chiede ai server di posta se ogni
  casella esiste, senza inviare nulla. Chi risulta inesistente in due controlli
  a distanza di ore va in blacklist. Serve la porta 25 in uscita.
- **Invio guidato**: le campagne partono a lotti, con pochi indirizzi dubbi per
  lotto, e si fermano prima della soglia rimbalzi di Nightmail. Riprendono da sole.
  Ogni lotto mescola punteggi alti e bassi. Chi è stato contattato negli ultimi 30
  giorni viene saltato, salvo togliere la spunta.
- **Punteggio**: 40 punti su 100 dipendono da quanto è probabile che l'email arrivi.
  Gli indirizzi copiati male o con refusi nel dominio non ricevono campagne: l'app
  corregge quelli evidenti e recupera i contatti finiti in blacklist solo perché la
  casella era sbagliata. Disiscritti, spam e blacklist caricate non si toccano.
- La verifica dei domini fa richieste DNS.
- Il controllo degli aggiornamenti contatta GitHub, senza dati dei contatti.

Chi usa l'app è titolare del trattamento e deve rispettare il GDPR e le norme
sulle comunicazioni commerciali. Il DPA di context.dev va accettato dal titolare.

## Backup e ripristino

Il database è `contatti.sqlite3`, nella cartella dati
`com.mark.database-contatti`. Il percorso completo è nel log di avvio.

Crea e ripristina le copie dalle **Impostazioni**. Le copie non contengono le
chiavi API; quelle salvate con versioni precedenti possono contenere la chiave di
Nightmail. Prima di un ripristino l'app salva il database
attivo come `contatti.sqlite3.pre-restore`.

Fai una copia prima di aggiornare: non tutte le migrazioni ne creano una. Se una
migrazione fallisce, non cancellare nulla e non modificare
`PRAGMA user_version`; chiudi l'app e lavora su copie dei file.

## Problemi comuni

- **OpenCode non disponibile**: serve la versione 2 nel PATH, con accesso a
  `opencode-go/muse-spark-1.3-contributor`. Controlla con
  `opencode models --standalone`.
- **Completamento in pausa**: controlla credito e chiave SubQ, poi premi
  **Riprendi**. I dati già completati restano salvati.
- **La ricerca non parte**: controlla il saldo context.dev e che Auto-Topup sia
  spento o abbia un budget mensile.
- **Esportazione rifiutata**: scegli un file che non esiste già.
- **Contatto non esportato**: potrebbe essere escluso, senza un dominio valido o
  con una classificazione da verificare.

## Sicurezza e licenza

Per le vulnerabilità segui [SECURITY.md](SECURITY.md). Licenza [MIT](LICENSE).
