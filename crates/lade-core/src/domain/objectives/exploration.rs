//! Bounded exhaustive exploration of the Objective state machine.
//!
//! Every sequence of up to [`DEPTH`] commands is applied from a defined Objective, deduplicating
//! states that differ only in their revision and timestamps. Each step checks the invariants the
//! service relies on when it reloads an Objective from storage; unit tests cover chosen paths,
//! this covers every path to the bound. Lifecycle changes go through `transition`, the primitive
//! the review module calls, so the explored states are a superset of those review allows.

use std::collections::{HashSet, VecDeque};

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
    let start = defined_objective();
    let mut seen = HashSet::from([shape(&start)]);
    let mut reached = HashSet::from([start.lifecycle()]);
    let mut frontier = VecDeque::from([(start, Vec::<Command>::new())]);
    let mut steps = 0_usize;
    while let Some((objective, path)) = frontier.pop_front() {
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
            reached.insert(next.lifecycle());
            if seen.insert(shape(&next)) {
                let mut longer = path.clone();
                longer.push(command);
                frontier.push_back((next, longer));
            }
        }
    }
    assert_eq!(
        reached,
        HashSet::from(Lifecycle::ALL),
        "the exploration must reach every lifecycle to mean anything"
    );
    assert!(
        seen.len() > 50,
        "explored only {} distinct states in {steps} steps",
        seen.len()
    );
}
