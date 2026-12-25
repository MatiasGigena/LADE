# Contributing to LADE

Thanks for your interest. LADE is pre-release; read the [README](README.md), [CONTEXT.md](CONTEXT.md) (domain
vocabulary) and [architecture.md](architecture.md) before larger changes, and check
[limitations.md](docs/implementation/limitations.md) for what is known to be open.

Issues and pull requests go to [GitHub](https://github.com/MatiasGigena/LADE). For anything beyond a small fix,
open an issue first to agree on the approach. Security problems go through [SECURITY.md](SECURITY.md), not public
issues.

## Setup

The supported versions, the reasons for them and notes on the pre-commit hook are in
[build.md](docs/implementation/build.md#supported-development-inputs).

Prerequisites: Linux x86_64, Node 22.23.1 / npm 10.9.8, Python 3.11+, curl, `sha256sum`, a C compiler/linker,
pkg-config, and the GTK 4.14 and GtkSourceView 5.12 development headers (on Ubuntu/Mint: `libgtk-4-dev`,
`libgtksourceview-5-dev`, `build-essential`, `pkg-config`). Running agents and most service tests also need
bubblewrap with working unprivileged user namespaces. The scripts never run sudo or change host packages.

One-time setup per clone:

```sh
./scripts/bootstrap-rust                                   # checksum-pinned rustup + Rust 1.98.1 into .tools/
npm --prefix packages/pi-worker ci --ignore-scripts --no-audit --no-fund
git config core.hooksPath .githooks                        # enable the pre-commit hook
python3 scripts/check-pins.py                              # check local toolchain and native baselines
```

Use `./scripts/cargo` (not a system `cargo`) so the pinned toolchain in `.tools/` is used. `check-pins.py` also
compares native package versions with the supported baseline; on other hosts `--portable` skips that part (this is
what `./scripts/verify` runs).

The hooks in `.githooks/` lint the worker (pre-commit) and check the commit subject (commit-msg). They are not
enabled automatically; the `git config` line above opts in.

## Verification

`./scripts/verify` is the gate: it must pass before a pull request is merged, and CI runs it. It covers pin checks,
schema/DTO/fixture generation drift, `cargo fmt`, locked build and tests, Clippy with `-D warnings`, architecture and
contrast checks, the license inventory, worker lint/type-check/tests, cross-language fixture comparison, the
installer tests and executable smoke checks. Individual commands are listed in
[build.md](docs/implementation/build.md#verification). The long native, load and resilience scripts
(`scripts/e2e-*`, `scripts/load`) are not part of it.

Generated files (`contracts/v1/schema.json`, `worker-schema.json`, DTOs, fixtures) are produced by
`scripts/generate-*.py`; edit the generator and re-run it rather than editing the output.

## Conventions

Mechanical rules (exact pins, `unsafe`, crate and layer boundaries, `mod.rs` roots, erasable TypeScript, no `any`,
no inline type imports, keybindings through `DEFAULT_APP_KEYBINDINGS`, module names) are enforced by
`./scripts/verify`; a failing check names the fix. What the checks cannot catch:

- **Do not downgrade to fix type errors.** If an outdated dependency causes a type error, upgrade it instead of
  removing or weakening code. Changing a dependency is a reviewed change.
- **Validate external input** at the protocol boundaries without coercion.
- **Keep it small.** Inline one-line helpers with a single call site. No backward-compatibility shims unless needed.
  Ask before removing behaviour that looks intentional.
- **Docs.** When behaviour, limits or guarantees change, update the matching document (user guide, the
  `docs/implementation/` contract, and `limitations.md`).

## Commits and pull requests

Commit subjects follow [Conventional Commits](https://www.conventionalcommits.org/) with a scope, in the imperative,
lower case (`scripts/check-commits.py` checks them in the hook and CI):

```text
fix(worker): bound streamed text and coalesced delta sizes
feat(history): paginate durable drafts and accepted inputs
test(service): correct sandbox fallback and credential checks
```

Keep each pull request focused, describe what changed and how you verified it, and make sure `./scripts/verify`
passes.

By contributing you agree that your contributions are licensed under the [MIT License](LICENSE).
