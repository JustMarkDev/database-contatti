#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

BASE_URL="${ARDIA_E2E_URL:-http://localhost:1420}"
export AGENT_BROWSER_SESSION="${AGENT_BROWSER_SESSION:-database-contatti-e2e}"
DEV_LOG="${TMPDIR:-/tmp}/database-contatti-e2e-dev.log"
SERVER_PID=""

cleanup() {
  status=$?
  ardia browse close >/dev/null 2>&1 || true
  if [[ -n "$SERVER_PID" ]]; then
    pkill -TERM -P "$SERVER_PID" >/dev/null 2>&1 || true
    kill "$SERVER_PID" >/dev/null 2>&1 || true
    wait "$SERVER_PID" 2>/dev/null || true
  fi
  if command -v lsof >/dev/null 2>&1; then
    lsof -ti tcp:1420 2>/dev/null | xargs kill >/dev/null 2>&1 || true
  fi
  exit "$status"
}
trap cleanup EXIT

if ! command -v ardia >/dev/null 2>&1; then
  echo "ardia non trovato: installa la CLI Ardia (https://ardia.dev) e riprova." >&2
  exit 1
fi

if ! curl -fsS "$BASE_URL" >/dev/null 2>&1; then
  echo "Avvio il server Vite su ${BASE_URL}."
  bun run dev >"$DEV_LOG" 2>&1 &
  SERVER_PID=$!
  for _ in $(seq 1 120); do
    if curl -fsS "$BASE_URL" >/dev/null 2>&1; then
      break
    fi
    if ! kill -0 "$SERVER_PID" >/dev/null 2>&1; then
      echo "Il server Vite si è fermato. Log: $DEV_LOG" >&2
      cat "$DEV_LOG" >&2
      exit 1
    fi
    sleep 0.5
  done
fi

if ! curl -fsS "$BASE_URL" >/dev/null 2>&1; then
  echo "Il server Vite non risponde su ${BASE_URL}. Log: ${DEV_LOG}" >&2
  exit 1
fi

ardia browse open "$BASE_URL"
ardia browse set viewport 1440 900 >/dev/null 2>&1 || true

for script in contacts-list.mjs search.mjs import-dialog.mjs; do
  echo "— e2e/ardia/$script"
  ardia browse script <"$(dirname "$0")/$script"
done

echo "E2E Ardia completata."
