//! Bounded exhaustive exploration of input delivery across worker loss and service restarts.
//!
//! The state is an Objective, up to [`INPUTS`] accepted inputs and ghost state the domain cannot
//! see: which inputs the worker was really sent, and which it still holds. Steps call the domain
//! the way the service does: a worker exit settles the run and marks in-flight input uncertain
//! (`service/execution/worker.rs`), a failed send marks it uncertain at once, a restart runs
//! `recover_after_restart` (`service/recovery`), and a resume re-queues input blocked only by the
//! stopped agent (`service/execution/mod.rs`). Every sequence to [`DEPTH`] steps is checked for
//! at-most-once delivery and for input left dispatched to a worker that no longer runs.

use super::{Acceptance, AcceptedInput, BlockedReason, DeliveryState, DispatchDecision, InputMode};
use crate::domain::execution::{ExecutionGeneration, ExecutionState};
use crate::domain::ids::{Revision, Timestamp};
use crate::domain::objectives::{Lifecycle, Objective};
use crate::domain::recovery::recover_after_restart;
use crate::domain::review::Review;
use crate::testing::{defined_objective, input_id, model, operation_id, session_id, ts};

const DEPTH: usize = 8;
const INPUTS: usize = 2;

#[derive(Clone, Copy, Debug)]
enum Step {
    Start,
    Resume,
    RequestStop,
    WorkerReady,
    Turn { running: bool },
    WorkerExit,
    Restart,
    ReplaceSession,
    Transition(Lifecycle),
    Accept,
    Dispatch { input: usize, stale: bool },
    DispatchSendFails { input: usize },
    WorkerReceipt { input: usize },
    ReconciledReceipt { input: usize },
    Requeue { input: usize },
}

fn steps() -> Vec<Step> {
    let mut all = vec![
        Step::Start,
        Step::Resume,
        Step::RequestStop,
        Step::WorkerReady,
        Step::Turn { running: true },
        Step::Turn { running: false },
        Step::WorkerExit,
        Step::Restart,
        Step::ReplaceSession,
        Step::Transition(Lifecycle::Frozen),
        Step::Transition(Lifecycle::Active),
        Step::Transition(Lifecycle::Discarded),
        Step::Accept,
    ];
    for input in 0..INPUTS {
        all.extend([
            Step::Dispatch {
                input,
                stale: false,
            },
            Step::Dispatch { input, stale: true },
            Step::DispatchSendFails { input },
            Step::WorkerReceipt { input },
            Step::ReconciledReceipt { input },
            Step::Requeue { input },
        ]);
    }
    all
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct World {
    objective: Objective,
    inputs: Vec<AcceptedInput>,
    /// Every delivery the worker really got, as (input, generation); never cleared.
    sent: Vec<(usize, ExecutionGeneration)>,
    /// Deliveries the running worker holds and has not yet acknowledged.
    in_flight: Vec<(usize, ExecutionGeneration)>,
}

impl World {
    fn generation(&self) -> ExecutionGeneration {
        self.objective.execution().generation()
    }

    /// The service's worker-exit handling: settle the run, then mark in-flight input uncertain.
    fn worker_lost(&mut self, now: Timestamp) {
        let generation = self.generation();
        match self.objective.execution().state() {
            ExecutionState::Stopping => {
                let _ = self.objective.observe_stopped(generation, now);
            }
            state if state.is_live() => {
                let _ = self
                    .objective
                    .observe_failure(generation, "worker exited", now);
            }
            _ => {}
        }
        for input in &mut self.inputs {
            input.mark_worker_lost();
        }
        self.in_flight.clear();
    }

    /// Applies `step`; `false` when it does not apply in this state.
    fn apply(&mut self, step: Step, now: Timestamp) -> bool {
        let generation = self.generation();
        match step {
            Step::Start => self
                .objective
                .start_execution(session_id(1), model(), now)
                .is_ok(),
            Step::Resume => self.resume(now),
            Step::RequestStop => self.objective.request_stop(now).is_ok(),
            Step::WorkerReady => self.objective.observe_worker_ready(generation, now).is_ok(),
            Step::Turn { running } => self
                .objective
                .observe_turn(generation, running, now)
                .is_ok(),
            Step::WorkerExit => {
                self.worker_lost(now);
                true
            }
            Step::Restart => {
                let mut review = Review::new(self.objective.id());
                recover_after_restart(&mut self.objective, &mut review, &mut self.inputs, now)
                    .expect("restart recovery");
                self.in_flight.clear();
                true
            }
            Step::ReplaceSession => self
                .objective
                .replace_session(session_id(3), model(), now)
                .is_ok(),
            Step::Transition(to) => self.objective.transition(&[to], now).is_ok(),
            Step::Accept => self.accept(now),
            Step::Dispatch { input, stale } if input < self.inputs.len() => {
                self.dispatch(input, stale, false)
            }
            Step::DispatchSendFails { input } if input < self.inputs.len() => {
                self.dispatch(input, false, true)
            }
            Step::WorkerReceipt { input } => {
                let Some(at) = self.in_flight.iter().position(|(i, _)| *i == input) else {
                    return false;
                };
                let (_, sent) = self.in_flight.remove(at);
                assert_eq!(
                    self.inputs[input].mark_received(sent),
                    Ok(()),
                    "the running worker's receipt was refused"
                );
                true
            }
            Step::ReconciledReceipt { input } => {
                let Some(&(_, sent)) = self.sent.iter().find(|(i, _)| *i == input) else {
                    return false;
                };
                assert_eq!(
                    self.inputs[input].mark_received(sent),
                    Ok(()),
                    "evidence of a real delivery was refused"
                );
                true
            }
            Step::Requeue { input } => self
                .inputs
                .get_mut(input)
                .is_some_and(|input| input.requeue().is_ok()),
            Step::Dispatch { .. } | Step::DispatchSendFails { .. } => false,
        }
    }

    /// The service's resume: the next generation, then re-queue input blocked only because the
    /// agent was not running.
    fn resume(&mut self, now: Timestamp) -> bool {
        if self.objective.resume_execution(now).is_err() {
            return false;
        }
        let association = self.objective.execution().session().cloned();
        for input in &mut self.inputs {
            let same = association.as_ref().is_some_and(|a| {
                a.session_id == input.session_id
                    && a.association_revision == input.association_revision
            });
            if same
                && input.delivery
                    == (DeliveryState::Blocked {
                        reason: BlockedReason::ExecutionUnavailable,
                    })
            {
                input.requeue().expect("blocked input re-queues");
            }
        }
        true
    }

    fn accept(&mut self, now: Timestamp) -> bool {
        let Some(session) = self.objective.execution().session() else {
            return false;
        };
        if self.inputs.len() == INPUTS {
            return false;
        }
        let n = u128::try_from(self.inputs.len()).unwrap() + 1;
        let acceptance = Acceptance {
            input_id: input_id(n),
            operation_id: operation_id(n),
            session_id: session.session_id,
            association_revision: session.association_revision,
            mode: InputMode::Steer,
        };
        match super::accept_message(&self.objective, acceptance, "go".into(), now) {
            Ok(input) => {
                self.inputs.push(input);
                true
            }
            Err(_) => false,
        }
    }

    /// Dispatches `input`; when `fails`, the send to the worker fails as the service sees it.
    fn dispatch(&mut self, input: usize, stale: bool, fails: bool) -> bool {
        let generation = self.generation();
        match self.inputs[input].dispatch(&self.objective, stale) {
            Ok(DispatchDecision::Dispatch { generation: sent }) => {
                assert_eq!(sent, generation, "dispatched in another generation");
                if fails {
                    self.inputs[input].mark_worker_lost();
                } else {
                    self.sent.push((input, sent));
                    self.in_flight.push((input, sent));
                }
                true
            }
            Ok(_) => true,
            Err(_) => false,
        }
    }

    fn check(&self, trace: &dyn Fn() -> String) {
        let live = self.objective.execution().state().is_live();
        for (index, input) in self.inputs.iter().enumerate() {
            let sends = self.sent.iter().filter(|(i, _)| *i == index).count();
            assert!(sends <= 1, "input {index} was delivered twice: {}", trace());
            let sent_in = |g| self.sent.contains(&(index, g));
            match input.delivery {
                DeliveryState::Queued | DeliveryState::Blocked { .. } => {
                    assert_eq!(
                        sends,
                        0,
                        "delivered input {index} is waiting again: {}",
                        trace()
                    );
                }
                DeliveryState::Dispatched { generation } => assert!(
                    live && generation == self.generation() && sent_in(generation),
                    "input {index} is dispatched to a worker that is not running: {}",
                    trace()
                ),
                DeliveryState::Received { generation } => assert!(
                    sent_in(generation),
                    "input {index} is received without a delivery: {}",
                    trace()
                ),
                DeliveryState::Uncertain { .. } => {}
            }
        }
        assert_eq!(
            Objective::restore(self.objective.record().clone()).as_ref(),
            Ok(&self.objective),
            "the stored record would not reload: {}",
            trace()
        );
    }

    /// The world without the revisions and timestamps every step advances.
    fn shape(&self) -> String {
        let mut record = self.objective.record().clone();
        record.revision = Revision::INITIAL;
        record.updated_at = ts(0);
        let deliveries: Vec<_> = self.inputs.iter().map(|i| i.delivery).collect();
        format!(
            "{record:?} {deliveries:?} {:?} {:?}",
            self.sent, self.in_flight
        )
    }
}

#[test]
fn every_input_is_delivered_at_most_once_and_never_stranded() {
    let start = World {
        objective: defined_objective(),
        inputs: Vec::new(),
        sent: Vec::new(),
        in_flight: Vec::new(),
    };
    // lade-core may not name `std`: `seen` is a sorted Vec and the worklist a Vec read in order.
    let mut seen = vec![start.shape()];
    let mut frontier = vec![(start, Vec::<Step>::new())];
    let mut next_index = 0;
    let (mut delivered, mut uncertain, mut reconciled) = (false, false, false);
    while let Some((world, path)) = frontier.get(next_index).cloned() {
        next_index += 1;
        if path.len() == DEPTH {
            continue;
        }
        let now = ts(10 + i64::try_from(path.len()).unwrap());
        for step in steps() {
            let mut next = world.clone();
            if !next.apply(step, now) {
                continue;
            }
            let trace = || format!("{path:?} then {step:?}");
            next.check(&trace);
            delivered |= !next.sent.is_empty();
            for input in &next.inputs {
                uncertain |= matches!(input.delivery, DeliveryState::Uncertain { .. });
                reconciled |= matches!(step, Step::ReconciledReceipt { .. })
                    && matches!(input.delivery, DeliveryState::Received { .. });
            }
            let shape = next.shape();
            if let Err(at) = seen.binary_search(&shape) {
                seen.insert(at, shape);
                let mut longer = path.clone();
                longer.push(step);
                frontier.push((next, longer));
            }
        }
    }
    assert!(
        delivered && uncertain && reconciled,
        "the exploration must deliver, lose and reconcile input to mean anything"
    );
    assert!(seen.len() > 1000, "explored only {} states", seen.len());
}
