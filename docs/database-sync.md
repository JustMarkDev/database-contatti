# Database sync v2 — compact core + free object storage

Status: research proposal, 2026-12-01. Supersedes the Syncthing-only workflow in
the previous version of this file. No sync UI is implemented yet.

## Constraints

- Dad's Windows PC is the canonical database (~13 GB today).
- The Mac is a development replica; the Windows PC is also used for development.
- Must stay free, offline-first, and keep the desktop app on SQLite.
- Wanted: same contacts on both PCs, a dev replica, readable diffs/version
  history, and a cheap way to move data in both directions.
- Syncthing on the live `contatti.sqlite3` is rejected: a file sync client can
  copy SQLite mid-transaction, and two writers corrupt the file.

## Step 0 — measure what is actually 13 GB

Run this on the Mac (or on a copy of dad's DB) before choosing anything. Sizes,
not guesses:

```sh
DB="$HOME/Library/Application Support/com.mark.database-contatti/contatti.sqlite3"
ls -lh "$DB"
sqlite3 "$DB" "PRAGMA page_size; PRAGMA page_count; PRAGMA freelist_count; PRAGMA user_version;"
sqlite3 "$DB" "SELECT name FROM sqlite_master WHERE type='table' ORDER BY 1;"
sqlite3 "$DB" "SELECT name, SUM(pgsize) AS bytes FROM dbstat GROUP BY name ORDER BY bytes DESC LIMIT 20;"
sqlite3 "$DB" "SELECT 'contacts', COUNT(*) FROM contacts UNION ALL SELECT 'email_candidates', COUNT(*) FROM email_candidates UNION ALL SELECT 'candidate_dispositions', COUNT(*) FROM candidate_dispositions UNION ALL SELECT 'search_leads', COUNT(*) FROM search_leads UNION ALL SELECT 'ai_runs', COUNT(*) FROM ai_runs;"
```

`dbstat` is compiled into most SQLite builds. If it is missing, use row counts
and `length()` samples; do not guess.

The app's **Backup** export is a `.zip` containing `contatti.sqlite3`. Unzip it
before running the SQLite commands, or choose a `.sqlite3` destination in the
save dialog. Do not rename a zip to `.sqlite3`.

The expected finding is that `contacts`, `blacklist`, `suppressions`,
taxonomy tables and `app_settings` are small, while `email_candidates`,
`candidate_dispositions`, `ai_runs`/batches, `search_leads` and crawl history
carry most of the 13 GB. Those work tables do not need to be on the Mac.

There are three likely causes worth measuring before deleting anything:

- **Freelist**: the app never runs `VACUUM` or `auto_vacuum`; table rebuilds and
  bulk deletes leave free pages in the file. Compare `freelist_count * page_size`
  with the file size.
- **Untrimmed AI artifacts**: `ai_run_artifacts` stores system/user prompts,
  raw and retry responses, validated JSON and operational logs, and
  `ai_run_batches` stores whole-batch prompts. The app trims them only for
  terminal runs; a `paused`/`running` run keeps every blob. Measure the bytes
  grouped by run status.
- **Duplicated raw context**: `source_rows.raw_context` and
  `contact_sources.raw_context` both keep the original row text; a full corpus
  can duplicate gigabytes.

Use `dbstat` and `length()` on those columns; if the blobs on non-terminal runs
are large, purge those columns before a full `VACUUM`. If the freelist is large,
a single `VACUUM` recovers it. Only then decide whether the table duplication
needs a migration.

## Recommended architecture

### 1. Split core from work

Create a **compact core snapshot** containing only what both PCs need to read
and edit:

- `contacts`, `blacklist`, `suppressions`
- taxonomy tables and schema migrations
- `app_settings` (without API keys; the backup layer already strips them)
- optionally `domain_verification_cache` if it is small

Drop from the snapshot: `email_candidates`, `candidate_dispositions`,
`search_leads`, `search_runs`, `seed_lists`, `seed_urls`, `ai_runs`,
`ai_run_batches`, and any historical import/crawl logs.

Implementation: `VACUUM INTO` a copy, `DROP` the work tables, `VACUUM` again.
Measure the result; the target is under 1 GB, which fits every free tier below.
The full 13 GB DB remains on dad's PC as the archive; it is not synced.

### 2. Transport and history: Litestream → Cloudflare R2 (or B2)

- **Litestream** (open source) streams the SQLite WAL continuously to an
  S3-compatible bucket and supports point-in-time restore. It is backup, not a
  multi-writer: one PC is the writer, the other restores snapshots.
- **Cloudflare R2** free plan: 10 GB-month storage, no egress fees. This fits the
  compact DB if it stays under 10 GB; the full 13 GB does not.
- **Backblaze B2** free plan is also 10 GB and S3-compatible, if preferred.
- For a simpler/cheaper setup than Litestream, use `rclone` to upload a nightly
  `VACUUM INTO` snapshot (same 10 GB cap). Litestream is better if you want
  near-real-time restore and generations.

Never point Litestream or rclone at a live file while a second PC writes it.
Litestream itself requires one writer.

### 3. Version control / diffs

Keep snapshots named with the date and create text diffs:

```sh
sqldiff --primarykey \
  --table contacts --table blacklist --table suppressions \
  old.sqlite3 new.sqlite3 > changes.sql
sqlite3 old.sqlite3 "select email from contacts order by 1" > old.txt
sqlite3 new.sqlite3 "select email from contacts order by 1" > new.txt
git diff --no-index -- old.txt new.txt > new-emails.diff
```

`--primarykey` matters: `contacts.id` is a text primary key, and `VACUUM` may
renumber the hidden rowid; without it every contact can appear changed.

Keep these diffs in a **private local folder**, not in git: they contain real
email addresses. Commit only counts, hashes, or a redacted diff. Do not commit
the DB or snapshots. If true branches/merges are needed, **Dolt** is the only
free "Git for data" option, but moving this app from SQLite to Dolt is a full
data-layer rewrite; not recommended for this codebase.

### 4. Dev → canonical changes

Make dad's DB canonical. The Mac should not be a second writer on the same file.
For changes made in development:

- **New contacts/leads**: export `.txt` (existing Cerca lead export) or a small
  JSON change bundle (email + fields + source) and import on dad's PC with the
  normal contact importer.
- **Edits/removals/blacklist**: export a JSON diff (`added`, `updated`,
  `removed` keyed by `email`/`id`) and apply it with a small idempotent script.
  Keep the JSON in a private folder, not in git, because it contains real
  addresses; commit only counts/hashes.
- The Mac can always restore the latest compact snapshot read-only; the full DB
  stays on the writer.

This avoids two-way SQLite replication and still gives the "dev replica + diff"
workflow.

## Free-tier comparison (verify limits before committing)

| Option                              | Free storage / limit                                       | Offline          | Multi-writer                   | Migration cost                            |
| ----------------------------------- | ---------------------------------------------------------- | ---------------- | ------------------------------ | ----------------------------------------- |
| SQLite + Litestream + Cloudflare R2 | 10 GB, no egress                                           | yes              | no (one writer)                | none for schema; add Litestream           |
| SQLite + rclone snapshots + R2/B2   | 10 GB                                                      | yes              | no                             | low                                       |
| Turso/libSQL embedded replicas      | free tier storage is below the full 13 GB; compact may fit | yes              | remote primary + local replica | replace rusqlite with libsql; medium/high |
| Supabase/Neon (Postgres)            | 0.5 GB typical free                                        | yes with network | yes                            | full SQL rewrite; too big                 |
| Cloudflare D1                       | 5 GB                                                       | network          | yes                            | full SQL/HTTP rewrite                     |
| Dolt / DoltHub                      | local free; remote limits vary                             | yes              | git-style branches             | full data-layer rewrite                   |
| Syncthing / rclone file sync        | free                                                       | yes              | unsafe for live SQLite         | rejected                                  |

Turso is the only realistic "seamless" multi-device option, but it is a data
layer migration and its free storage is below the current 13 GB (compact first).
SQLite + Litestream + R2 is the best free, low-risk first step.

## Rollout

1. Add a compact snapshot command/script (core tables only) and measure it on
   the Mac DB. Do not sync until this is under the free storage cap.
2. Set up an R2 bucket + Litestream on dad's PC; restore one snapshot on the Mac
   and verify contact counts, blacklist and taxonomy.
3. Add the JSON change bundle (export/import) for development changes; keep the
   full DB and work tables only on the writer.
4. Only if seamless multi-device writes become essential, spike Turso on a copy
   and compare the migration cost; do not switch the app DB engine blindly.

## Why not change the DB technology now

Switching to Postgres/Turso/D1 does not remove the 13 GB; it adds a network
dependency, a schema rewrite and new failure modes. The first problem is data
composition, not SQLite. Compact first, then decide whether a sync engine is
worth the rewrite.
