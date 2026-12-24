# Formal verification

These models use [tla-ts](https://tla-ts.com) to check the real functions in
`src/features`. The pinned version is patched in `patches/`.

```sh
bun run formal
bunx tla verification/tla/contactFormat.tla.ts -noTE
```

The first command checks every model, the second a single one.

| Model                         | Checks                                                              |
| ----------------------------- | ------------------------------------------------------------------- |
| `contactFormat.tla.ts`        | Labels and states, including prototype keys such as `constructor`   |
| `emailAudience.tla.ts`        | Audiences built from filters survive a parse round trip             |
| `emailAudienceParsing.tla.ts` | Valid and legacy audiences are accepted, malformed ones rejected    |
| `emailPlan.tla.ts`            | Pasted messages are recognized and preserved                        |
| `pasteHtml.tla.ts`            | Plain text is escaped and split into paragraphs; rich text detected |

Each model covers a small, fixed set of inputs, defined in its file. Code that
needs `localStorage`, `window` or `DOMParser` is covered by unit and Tear tests
instead.
