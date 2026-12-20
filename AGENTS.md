## Agent skills

### Issue tracker

Issues and specs are tracked in GitHub Issues for `MatiasGigena/LADE`. See `docs/agents/issue-tracker.md`.

### Domain docs

This repository uses a single-context domain-doc layout. See `docs/agents/domain.md`.

## Verification

`./scripts/verify` is the merge gate (CI runs it). Lints, types and `scripts/check-*.py` enforce the mechanical
conventions (no `any`, no `import()` types, erasable TypeScript, configurable keybindings, layer boundaries, panic-free
Rust); their errors say what to do.

## Code Quality

- Read files in full before wide-ranging changes, before editing files you have not fully inspected, and when asked to investigate or audit. Do not rely on search snippets for broad changes.
- Inline single-line helpers that have only one call site.
- Check `node_modules` for external API types; do not guess.
- Never remove or downgrade code to fix type errors from outdated dependencies; upgrade the dependency instead.
- Always ask before removing functionality or code that appears intentional.
- Do not preserve backward compatibility unless the user asks for it.
