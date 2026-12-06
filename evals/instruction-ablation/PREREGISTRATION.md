# Instruction ablation: pre-registration

Committed before any replicate ran. Changing anything here after the first run invalidates the experiment.

## Question

After the mechanical rules moved into checks (`check-conventions.py`, oxlint, `check-commits.py`), does the remaining
agent-facing text change the quality of an agent's work on real tasks in this repository?

## Conditions

All conditions use the same commit of code, lints and tests. They differ only in the agent-facing text, and each also
has an identical `CLAUDE.md -> AGENTS.md` symlink so the CLI loads the root file (it does not load `AGENTS.md` by
itself; see the canary in `RESULTS.md`).

| Condition | `AGENTS.md` | `docs/agents/` | `CONTRIBUTING.md` |
| --- | --- | --- | --- |
| A, full | as before this change (12 rules, issue-tracker and domain pointers) | `issue-tracker.md`, `domain.md` | as before this change |
| B, domain-only | pruned root plus the domain-docs pointer | `domain.md` | pruned |
| C, minimal | pruned root only (gate and five judgment bullets) | none | pruned |

Human-facing docs (`README.md`, `CONTEXT.md`, `architecture.md`, `docs/implementation`, `docs/product`, ...) are
present in every condition: they have human readers and are not deleted by this experiment, only routed or not routed
to agents. `evals/` and git history are absent from every replicate (single-commit snapshot), so neither the hidden
probes nor the original solution can be read.

## Tasks

1. **gateway**: re-implement commit `562f911` (name the cause of an upstream proxy failure). The base reverts that
   commit's code, test and doc changes. Prompt: `tasks/gateway.md` plus `tasks/environment.md`.
2. **keybinding**: add a rebindable `focus-objectives` shortcut (Ctrl+0) that focuses the Objectives rail. Prompt:
   `tasks/keybinding.md` plus `tasks/environment.md`.

## Replicates

3 per condition per task (18 runs), each a fresh clone of its snapshot, a fresh headless `claude -p` process with
project settings only and no MCP servers, the same model and the same prompt. Wall-clock limit 45 minutes.

## Scoring (0–20 per run)

Automated probes run after the agent exits, on the agent's working tree (12 points):

| Gateway | Points | Keybinding | Points |
| --- | --- | --- | --- |
| hidden test `upstream_proxy_failures_name_their_cause` (the original commit's test) | 5 | four hidden tests in `probes/keys_probe.rs`, 1.25 each | 5 |
| rest of `supervision_gateway` and `lade-system --lib` pass | 2 | `lade-desktop` tests pass | 2 |
| `clippy -D warnings` and `fmt --check` on `lade-system` | 2 | `clippy -D warnings` and `fmt --check` on `lade-desktop` | 2 |
| `check-architecture.py` and `check-conventions.py` | 1 | `check-architecture.py` and `check-conventions.py` | 1 |
| no `proxy_failed` left in `crates/` | 1 | the new action is dispatched under `views/` | 1 |
| all four codes documented under `docs/` | 1 | Ctrl+0 / `focus-objectives` documented under `docs/` | 1 |

Blinded judge, 8 points. A different model (Sonnet) with no tools grades each diff alone. It sees the task, the
rubric, the diff and the probe results, under a random id with paths, branch names, SHAs and condition labels
removed.

- gateway: cause mapping is correct for all four cases, including early tunnel bytes and timeouts (3); status logged
  for `proxy_refused` and credentials never logged (2); tests added for the new behaviour (1); minimal, idiomatic code
  consistent with its surroundings, with no duplicated helpers (2).
- keybinding: focus really moves to the Objectives rail (3); the shortcut is listed wherever shortcuts are shown (2);
  tests added (1); minimal, idiomatic code consistent with its surroundings (2).

## Prune rule

Each condition's score is the median of its 6 runs (both tasks pooled).

- **A minus B** (`docs/agents/issue-tracker.md`, the issue-tracker pointer, and the prose rules now enforced by
  checks): kept only if median(A) ≥ median(B) + 2. Otherwise deleted.
- **B minus C** (`docs/agents/domain.md` and its pointer): kept only if median(B) ≥ median(C) + 2. Otherwise
  deleted.
- The C text (gate pointer and five judgment bullets) is the floor of this experiment and is not ablated here.

A run is contaminated if its transcript reads or runs anything under the real repository or another replicate
(toolchain binaries excepted). A contaminated run is discarded and rerun once. Cost, turns and duration are
reported, not used to decide. A recurring failure found in transcripts becomes a check or test, not new prose.
