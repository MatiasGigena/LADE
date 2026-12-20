//! Bounded exhaustive exploration of the Objective state machine.
//!
//! Every sequence of up to [`DEPTH`] commands is applied from a defined Objective, deduplicating
//! states that differ only in their revision and timestamps. Each step checks the invariants the
//! service relies on when it reloads an Objective from storage; unit tests cover chosen paths,
//! this covers every path to the bound. Lifecycle changes go through `transition`, the primitive
//! the review module calls, so the explored states are a superset of those review allows.

use super::*;
use crate::testing::{defined_objective, model, session_id, ts};

/// Deep enough to reach every lifecycle through a full run, a failure, a resume and clean-up.
const DEPTH: usize = 9;

#[derive(Clone, Copy, Debug)]
enum Command {
    UpdateIntent,
    Start,
    Resume,
    RequestStop,
    WorkerReady { stale: bool },
    Turn { running: bool },
    Stopped { stale: bool },
    Failure,
    InterruptAfterRestart,
    Rebind,
    SelectModel,
    ReplaceSession,
    Cleanup { unsent_drafts: usize, confirm: bool },
    Transition(Lifecycle),
}

fn commands() -> Vec<Command> {
    let mut all = vec![
        Command::UpdateIntent,
        Command::Start,
        Command::Resume,
        Command::RequestStop,
        Command::WorkerReady { stale: false },
        Command::WorkerReady { stale: true },
        Command::Turn { running: true },
        Command::Turn { running: false },
        Command::Stopped { stale: false },
        Command::Stopped { stale: true },
        Command::Failure,
        Command::InterruptAfterRestart,
        Command::Rebind,
        Command::SelectModel,
        Command::ReplaceSession,
        Command::Cleanup {
            unsent_drafts: 0,
            confirm: false,
        },
        Command::Cleanup {
            unsent_drafts: 1,
            confirm: false,
        },
        Command::Cleanup {
            unsent_drafts: 1,
            confirm: true,
        },
    ];
    all.extend(Lifecycle::ALL.map(Command::Transition));
    all
}

/// Applies `command`; `Ok(true)` when it reports a change, as `interrupt_after_restart` can
/// succeed without one.
fn apply(objective: &mut Objective, command: Command, now: Timestamp) -> Result<bool, DomainError> {
    let current = objective.execution().generation();
    let generation = |stale: bool| {
        if stale {
            ExecutionGeneration::new(current.value().saturating_sub(1))
        } else {
            current
        }
    };
    match command {
        Command::UpdateIntent => {
            let intent = Intent::new("Users can log out", "No new dependencies", "Tests pass")?;
            let expected = objective.record().intent_revision;
            objective.update_intent(expected, intent, now).map(|_| true)
        }
        Command::Start => objective
            .start_execution(session_id(1), model(), now)
            .map(|_| true),
        Command::Resume => objective.resume_execution(now).map(|_| true),
        Command::RequestStop => objective.request_stop(now).map(|()| true),
        Command::WorkerReady { stale } => objective
            .observe_worker_ready(generation(stale), now)
            .map(|()| true),
        Command::Turn { running } => objective.observe_turn(current, running, now).map(|()| true),
        Command::Stopped { stale } => objective
            .observe_stopped(generation(stale), now)
            .map(|()| true),
        Command::Failure => objective
            .observe_failure(current, "worker exited", now)
            .map(|()| true),
        Command::InterruptAfterRestart => objective.interrupt_after_restart(now),
        Command::Rebind => objective
            .rebind_live_session(current, session_id(2), now)
            .map(|_| true),
        Command::SelectModel => objective.select_model(model(), now).map(|()| true),
        Command::ReplaceSession => objective
            .replace_session(session_id(3), model(), now)
            .map(|_| true),
        Command::Cleanup {
            unsent_drafts,
            confirm,
        } => objective
            .cleanup(unsent_drafts, confirm, now)
            .map(|()| true),
        Command::Transition(to) => objective.transition(&[to], now).map(|()| true),
    }
}

/// The record without the fields every accepted command advances, so states reached by
/// different paths compare equal.
fn shape(objective: &Objective) -> String {
    let mut record = objective.record().clone();
    record.revision = Revision::INITIAL;
    record.updated_at = ts(0);
    format!("{record:?}")
}

#[test]
fn every_reachable_objective_survives_a_reload_and_keeps_its_invariants() {
    // lade-core may not name `std`, so the worklist is a Vec read in order and `seen` is searched
    // linearly; the explored space is a few hundred states.
    let start = defined_objective();
    let mut seen = vec![shape(&start)];
    let mut reached = vec![start.lifecycle()];
    let mut frontier = vec![(start, Vec::<Command>::new())];
    let mut next_index = 0;
    let mut steps = 0_usize;
    while let Some((objective, path)) = frontier.get(next_index).cloned() {
        next_index += 1;
        if path.len() == DEPTH {
            continue;
        }
        let now = ts(10 + i64::try_from(path.len()).unwrap());
        for command in commands() {
            steps += 1;
            let mut next = objective.clone();
            let trace = || format!("{path:?} then {command:?}");
            match apply(&mut next, command, now) {
                Err(_) => assert_eq!(next, objective, "a rejected command mutated: {}", trace()),
                Ok(false) => assert_eq!(next, objective, "a no-op mutated: {}", trace()),
                Ok(true) => {
                    assert_eq!(
                        next.revision().value(),
                        objective.revision().value() + 1,
                        "revision did not advance by one: {}",
                        trace()
                    );
                    assert_eq!(next.record().updated_at, now, "{}", trace());
                }
            }
            assert_eq!(
                Objective::restore(next.record().clone()).as_ref(),
                Ok(&next),
                "the stored record would not reload: {}",
                trace()
            );
            if objective.lifecycle().is_terminal() {
                assert_eq!(
                    next.lifecycle(),
                    objective.lifecycle(),
                    "left a closed lifecycle: {}",
                    trace()
                );
            }
            if next.execution().state().is_live() {
                assert_eq!(
                    next.lifecycle(),
                    Lifecycle::Active,
                    "a live agent outside an active Objective: {}",
                    trace()
                );
            }
            if !reached.contains(&next.lifecycle()) {
                reached.push(next.lifecycle());
            }
            let next_shape = shape(&next);
            if !seen.contains(&next_shape) {
                seen.push(next_shape);
                let mut longer = path.clone();
                longer.push(command);
                frontier.push((next, longer));
            }
        }
    }
    assert!(
        Lifecycle::ALL
            .iter()
            .all(|lifecycle| reached.contains(lifecycle)),
        "the exploration must reach every lifecycle to mean anything; reached {reached:?}"
    );
    assert!(
        seen.len() > 50,
        "explored only {} distinct states in {steps} steps",
        seen.len()
    );
}
