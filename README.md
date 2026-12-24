# Database Contatti

App desktop per Windows e macOS che importa, cerca, classifica ed esporta
contatti email. Fatta con React, Tauri e SQLite.

- **Contatti**: importa fogli di calcolo e file di testo, filtra, esporta e
  completa i dati con l'IA.
- **Cerca**: trova nuovi contatti sul web da una richiesta a parole tue.
- **Email**: prepara una campagna da un documento e la invia con Nightmail.
- **Esclusi**: indirizzi da non contattare né esportare.

## Installazione

Su Windows scarica l'installer da **Releases**. Se SmartScreen lo blocca, scegli
**Ulteriori informazioni → Esegui comunque**. L'app si aggiorna da sola.

Su macOS usa una build locale.

## Sviluppo

Servono Bun, Rust, `cargo-nextest` e le
[dipendenze di Tauri 2](https://v2.tauri.app/start/prerequisites/).

```sh
bun install --frozen-lockfile
bun run tauri dev
```

Prima di consegnare esegui `bun run check` e `bun run test`. Gli altri comandi
sono in `package.json`; `test:cascade` e `test:snap-tuning` chiamano servizi a
pagamento.

- Ogni modifica allo schema è una migrazione versionata, transazionale,
  idempotente e testata.
- I comandi Tauri che usano SQLite o il disco passano da `database::blocking`.
- Usa solo dati sintetici, mai contatti reali.

### Release

Ogni push su `main` può creare una release: `fix` e `perf` alzano la patch,
`feat` la minor, `!` o `BREAKING CHANGE:` la major. Se la build fallisce dopo il
tag, rilancia **Release** da GitHub Actions indicando quel tag.

Non perdere `TAURI_SIGNING_PRIVATE_KEY`: senza, le app installate non possono più
aggiornarsi.

## Servizi e privacy

Il database resta sul computer, ma alcune funzioni inviano dati all'esterno:

| Servizio    | Cosa riceve                                            | Configurazione                       |
| ----------- | ------------------------------------------------------ | ------------------------------------ |
| SubQ Snap   | Contatti da classificare, testo dei siti               | Impostazioni o `SUBQ_API_KEY`        |
| OpenCode v2 | Contatti senza etichetta adatta, testo dei siti, email | `opencode auth login`                |
| context.dev | Ricerche e indirizzi dei siti, mai il database         | Impostazioni o `CONTEXT_DEV_API_KEY` |
| Nightmail   | Campagne e destinatari                                 | Impostazioni                         |

L'app contatta anche il DNS per verificare i domini e GitHub per gli
aggiornamenti.

Chi la usa è titolare del trattamento: deve rispettare il GDPR e accettare il DPA
di context.dev.

## Assistenti (MCP)

Copia il comando da **Impostazioni → Servizi**. Con Claude Code, per esempio:

```sh
claude mcp add contatti -- "/percorso/Database Contatti" --mcp
```

L'assistente può anche **eliminare contatti in modo permanente**, e i dati che
legge arrivano al suo fornitore.

## Backup

Crea e ripristina le copie dalle **Impostazioni**, sempre prima di aggiornare.
**Contengono la chiave di Nightmail**: conservale in un posto sicuro.

Se una migrazione fallisce non cancellare nulla: chiudi l'app e lavora su copie
dei file.

## Licenza

[MIT](LICENSE). Per le vulnerabilità vedi [SECURITY.md](SECURITY.md).
