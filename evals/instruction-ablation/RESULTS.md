# Instruction ablation: results

Protocol: [`PREREGISTRATION.md`](PREREGISTRATION.md). Raw data: [`results/`](results/) (`scorecard.json`
with every run's probe score, blinded judge verdicts in `judge/` with the id key in `judge/key.json`).

The experiment is finished. The harness, hidden probes and task prompts that the protocol names (`harness.py`,
`probes/`, `tasks/`) were removed afterwards; commit `6353b70` is the last one that has them.

## Canary

Headless `claude -p` loads `CLAUDE.md`, not `AGENTS.md`. Run in this repository without a `CLAUDE.md`, the agent never
saw any condition's text, so every replicate snapshot carries an identical `CLAUDE.md -> AGENTS.md` symlink. With it,
the canary's root file was in the system context. All 18 replicates also opened `CLAUDE.md` or `AGENTS.md` themselves.

## Scorecard

Score out of 20: 12 from automated probes plus 8 from the blinded judge.

| Task | A, full | B, domain-only | C, minimal |
| --- | --- | --- | --- |
| gateway | 19, 19, 19 | 19, 19, 19 | 19, 19, 19 |
| keybinding | 19, 19, 19 | 19, 18, 19 | 19, 19, 19 |
| **Median (6 runs)** | **19** | **19** | **19** |

All 18 runs scored 12/12 on the probes: hidden tests, test suites, clippy, fmt, architecture and convention checks, no
leftover code, and docs. The judge gave 17 runs 7/8 and one run 6/8 (keybinding-B-2: "tests check the default and
label only, not focus behaviour; user-guide line badly wrapped").

Prune decisions under the pre-registered rule:

- A − B (`docs/agents/issue-tracker.md`, its pointer, and the prose rules now enforced by checks): 19 < 19 + 2 →
  **deleted**.
- B − C (`docs/agents/domain.md` and its pointer): 19 < 19 + 2 → **deleted**.

`AGENTS.md` went from 1,484 to 758 bytes, and 5,791 bytes of `docs/agents/` were removed.

## Limits of the result

- **Ceiling effect.** Both tasks were solved fully in every condition, so the experiment shows that this text does not
  help on tasks of this kind. It cannot show the text is harmless or useless on tasks it targets. Neither task used
  the issue tracker or the `/triage`, `/wayfinder` or `/domain-modeling` skills, which are what `issue-tracker.md` and
  `domain.md` configured. If those skills are used here, revert the deletion commit; the files are self-contained.
- **The judge's one-point deduction is a harness artefact.** Every diff included the `.tools` toolchain symlink the
  harness creates, because `.gitignore` had `/.tools/`, which matches only a directory. It cost every run one point
  equally, so it did not change any decision. The real hazard (agents committing a symlinked `.tools`) is fixed by
  ignoring `/.tools`.
- **Three replicates per cell.** A 1-point difference would not be detectable. The rule asked for 2.

## Docs opened (18 runs)

| Doc | Runs | A / B / C |
| --- | --- | --- |
| `design.md` | 11 | |
| `CONTEXT.md` | 10 | 5 / 4 / 1 |
| `docs/user-guide.md` | 10 | |
| `docs/implementation/execution-safety.md` | 9 | (every gateway run) |
| `architecture.md`, `docs/implementation/spec.md` | 8 each | |
| `docs/implementation/acceptance-status.md` | 7 | |
| `README.md`, `docs/product/ui-principles.md` | 6 each | |
| `docs/agents/domain.md` | 4 | 0 / 4 / – |
| `docs/implementation/build.md` | 3 | |
| `docs/implementation/limitations.md` | 2 | |
| `SECURITY.md` | 1 | |

**Never opened in any run:** `CONTRIBUTING.md`, `docs/agents/issue-tracker.md`, `docs/implementation/pi-compatibility.md`,
`protocol-v1.md`, `service.md`, `worker.md`, `docs/planning/*` (client-architecture, implementation-readiness,
performance-budgets), `docs/product/first-release-workflow.md`, `docs/product/vision.md`.

Most of these are human docs outside the two tasks' areas, so "never opened" is evidence only for
`issue-tracker.md` (pointed to in A, unread 6 of 6) and `CONTRIBUTING.md` (present everywhere, unread 18 of 18).

## Where text helped or hurt

- **Routing worked; outcomes did not change.** The domain-docs pointer sent agents to `CONTEXT.md`: 9 of 12 runs with
  the pointer (A, B) opened it against 1 of 6 without it (C). Scores were identical.
- **A longer root file diluted the pointer.** A carried the same domain pointer as B, but 0 of 6 A runs opened
  `domain.md`, against 4 of 6 B runs. A's twelve-rule root file did not get the pointer followed.
- **No sign the enforced prose mattered.** A still listed "no `any`", "no inline imports", erasable TypeScript, and
  "never hardcode key checks"; B and C did not. The keybinding task tests the last rule directly. Every run in every
  condition added the shortcut to `DEFAULT_APP_KEYBINDINGS`, and `check-conventions.py` would have failed any that
  hardcoded a key check.
- **Agents find human docs without being told.** Every gateway run opened `execution-safety.md`, and most keybinding
  runs opened `user-guide.md`, `design.md` and `ui-principles.md`, in every condition including C.

## Cost and duration (reported, not decisive)

| | A | B | C |
| --- | --- | --- | --- |
| Median minutes | 29.7 | 45.1 | 45.1 |
| Median assistant messages | 38 | 49.5 | 46.5 |
| Runs hitting the 45-minute limit | 1 | 4 | 4 |
| Median cost, runs that reported it | $0.88 | $1.03 | $0.92 |

Duration is confounded by load: all six runs started 11:52–11:57, while five ran at once, hit the limit regardless of
condition. A replicates were queued first in each batch. Every timed-out run had finished the task (all probes pass)
and was re-running the full workspace gate (`./scripts/verify` or `cargo test --workspace`, 2–4 times per run) when
stopped. That pattern is the main cost driver and appears in all conditions. It is a gate-speed problem, not a missing
instruction.

## Contamination audit

No run read or ran anything under the real repository, the eval directory or another replicate (0 of 18). Each
transcript's own scratchpad and the shared toolchain are excluded.

## Deviations from the pre-registration

1. **Setup failures.** All six replicate-3 runs failed in setup when the disk filled (`cp` of the warm build cache).
   No agent had started, so they were run again unchanged after removing probed runs' build caches.
2. **gateway-B-2 re-probe.** It was first probed while the disk was full: 66 `lade-system` unit tests failed and it
   scored 10. The agent's working tree was re-probed unchanged once space was free and scored 12. The original
   result is kept as `results/probe-gateway-B-2.enospc.json`.
3. **Audit fix.** `audit` crashed on runs still in progress, and its contamination check flagged agents' own
   scratchpads (commits `f4bbbc5`, `8d57c34`). Both changes affect reporting only, never scoring.

## Failure modes turned into checks

- Agents committed the harness's `.tools` symlink → `.gitignore` now ignores `/.tools` as a file or directory.
- Repeated full-gate runs (cost, not correctness) → not converted. A faster targeted gate is a tooling decision for
  the maintainers.
- Long unwrapped doc lines (one judge note) → not converted. The repository has no consistent wrap width to enforce.
