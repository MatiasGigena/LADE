## Agent skills

### Issue tracker

Issues and specs are tracked in GitHub Issues for `MatiasGigena/LADE`. See `docs/agents/issue-tracker.md`.

### Domain docs

This repository uses a single-context domain-doc layout. See `docs/agents/domain.md`.

## Gate

`./scripts/verify` must pass; CI runs it. It enforces types, lints, crate and layer boundaries, keybinding and
module-name conventions; `.githooks/` checks commit subjects. This file lists only what those checks cannot catch.

## Judgment

- Read files in full before wide-ranging changes, before editing files you have not fully inspected, and when asked to investigate or audit. Do not rely on search snippets for broad changes.
- Inline single-line helpers that have only one call site.
- Never remove or downgrade code to fix type errors from outdated dependencies; upgrade the dependency instead.
- Always ask before removing functionality or code that appears intentional.
- Do not preserve backward compatibility unless the user asks for it.
