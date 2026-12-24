# Formal verification with tla-ts

The models in this folder use [tla-ts](https://tla-ts.com) (`tla@0.0.22`, pinned and patched through
`patches/tla@0.0.22.patch`) to model-check the pure TypeScript logic in `src/features`. Each
`*.tla.ts` file imports the real production functions and exports actions, invariants and checks.

## Run

```sh
bun install --frozen-lockfile
bun run formal
```

`bun run formal` runs `tla "verification/tla/*.tla.ts" -noTE`, which checks every model in this
folder. A single model can be checked with:

```sh
bunx tla verification/tla/contactFormat.tla.ts -noTE
```

## Models

| Model                         | Production code                 | Distinct states | Generated states | Invariants                                                                                                                                                                                                                        |
| ----------------------------- | ------------------------------- | --------------: | ---------------: | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `contactFormat.tla.ts`        | `src/features/contactFormat.ts` |           1,260 |           41,581 | Formatters return strings; untrusted states match the three known states; method, kind and combined labels match the lookup tables for known, mixed-case and unknown values, including `constructor`, `__proto__` and `toString`. |
| `emailAudience.tla.ts`        | `src/features/emailSession.ts`  |           4,096 |           57,345 | Audiences built by toggling filters round-trip through `parseAudience` and `isAudience`; two-group audiences round-trip; `emptyAudience()` parses to one empty group; `hasAnyFilter` matches the group/filter specification.      |
| `emailAudienceParsing.tla.ts` | `src/features/emailSession.ts`  |              29 |              842 | `parseAudience` accepts valid groups, normalizes empty group lists, migrates legacy flat audiences with `excludeUnknownArea: false`, rejects every malformed shape, and agrees with `isAudience`.                                 |
| `emailPlan.tla.ts`            | `src/features/emailSession.ts`  |              90 |            8,101 | `looksPasted` matches the HTML/280-character contract; `planRequest` always keeps the trimmed audience, preserves a pasted message, and builds the brief request with `message: null` otherwise.                                  |
| `pasteHtml.tla.ts`            | `src/features/pasteHtml.ts`     |             132 |            3,037 | `plainTextToHtml` escapes markup, splits paragraphs, keeps single line breaks and trims; `needsRichMessage` matches the length, rich-tag and paragraph-count contract.                                                            |

All five models finish with `0 states left on queue` and no violations.

## Bounds and assumptions

- `contactFormat.tla.ts`: one method, state and kind state variable, selected from literal unions
  containing all known values, case variants, empty/unknown values and JavaScript object prototype
  keys (`constructor`, `__proto__`, `toString`, `valueOf`, `hasOwnProperty`). The prototype keys are
  boundary values for arbitrary strings coming from stored data.
- `emailAudience.tla.ts`: one editable group with two unknown-area booleans and five filter keys
  (`category`, `subcategory`, `contactKind`, `macroarea`, `regione`). Selections contain at most the single token
  `"Nord"`, toggled on either `include` or `exclude`. A second invariant checks parsing of a
  two-group audience built by duplicating the current group.
- `emailAudienceParsing.tla.ts`: the state is one of 29 raw inputs selected by `probe`: valid and
  legacy audiences, groups saved before `contactKind` existed, empty groups, and malformed values (missing selections or flags, wrong types,
  non-string items, non-object groups, invalid group lists, `null`, numbers, strings, arrays and `{}`).
- `emailPlan.tla.ts`: `who` ranges over 5 strings; `what` ranges over 18 strings covering empty and
  padded text, plain HTML tags, uppercase and multiline tags, non-tag angle brackets, newlines, 280
  and 281 character texts, and padded 280/281 character texts.
- `pasteHtml.tla.ts`: `text` ranges over 11 inputs covering trimming, paragraphs, single newlines,
  `<`/`>`/`&` escaping, and 280/281 character boundaries; `html` ranges over 12 markup inputs covering
  plain paragraphs, rich tags, uppercase tags and inline markup.

## Bug found and fixed

`contactFormat.tla.ts` initially failed on `pickMethod("constructor")`: `formatterOutputsAreStrings`
was violated because `formatClassificationMethod("constructor")` returned the `Object` constructor
instead of the string `"constructor"`. The same prototype-chain lookup affected
`formatContactKind("constructor")` / `formatContactKind("__proto__")`,
`isUntrustedClassification("constructor" | "__proto__" | "toString" | "valueOf" | "hasOwnProperty")`
and `formatClassification("ai", "toString")`.

The fix in `src/features/contactFormat.ts` uses own-property checks (`Object.prototype.hasOwnProperty`)
before reading any lookup table. Regression tests are in `src/features/contactFormat.test.ts`.

During the audit, `loadOpenCodePrefs` in `src/features/opencodePrefs.ts` was also fixed: stored JSON
values such as `{"model":123,"effort":true}` were returned as non-strings despite the `string | null`
type. `src/features/opencodePrefs.test.ts` covers this case.

## Out of scope

tla-ts cannot execute host `localStorage`, `window` or `DOMParser`, so these production functions are
not imported into the models and remain covered by the unit and Tear tests:

- `opencodePrefs.ts` and `explorePrefs.ts` (localStorage-backed loading and saving);
- `emailSession.ts` session/audience persistence (`loadSession`, `saveSession`, `rememberAudience`,
  `recallAudience`, `forgetAudience`);
- `pasteHtml.ts` `cleanPastedHtml` (DOMParser);
- `windowChrome.ts` (navigator and Tauri runtime).
