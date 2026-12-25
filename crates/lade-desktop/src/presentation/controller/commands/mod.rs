//! Objective lifecycle and review commands, checked against the actions the service offers.

use std::fmt::Write as _;

use super::intents::{Intent, StartPoint};
use crate::presentation::state::agent_session::{Readiness, ThinkingLevel};
use crate::presentation::state::model::{
    ActionAvailability, ActionName, ApprovalState, CandidateSummary, DeliveryMode, ExecutionState,
    Intent as ObjectiveIntent, ModelRef, ObjectiveDetail, ObjectiveId, VerificationState,
    VerificationSummary, WorkspaceId,
};
use crate::presentation::text::format;

use super::Controller;

/// Commands that a dialog confirms take the Objective or repository as the dialog showed it,
/// because another one can be selected by the time the user answers. The others act on the selected Objective.
impl Controller {
    /// Sends the intent for `objective_id` if the service offers `action` on it now.
    fn command(
        &self,
        objective_id: &ObjectiveId,
        action: ActionName,
        intent: impl FnOnce(ObjectiveId) -> Intent,
    ) -> Result<(), String> {
        let availability = self
            .store
            .state()
            .detail(objective_id)
            .map(|d| d.availability(action))
            .ok_or("The Objective is not loaded")?;
        match availability {
            ActionAvailability::Enabled => {
                self.emit(intent(objective_id.clone()));
                Ok(())
            }
            ActionAvailability::Disabled { reason } => Err(reason),
            ActionAvailability::NotOffered => Err("This action is not offered".to_owned()),
        }
    }

    pub(super) fn selected_or_err(&self) -> Result<ObjectiveId, String> {
        self.selected()
            .ok_or_else(|| "Select an Objective first".to_owned())
    }

    fn current_candidate(&self) -> Result<CandidateSummary, String> {
        self.with_detail(candidate_of)
            .ok_or("The Objective is not loaded")?
    }

    pub fn update_intent(
        &self,
        shown: &ObjectiveDetail,
        intent: ObjectiveIntent,
    ) -> Result<(), String> {
        if intent.outcome.trim().is_empty() {
            return Err("Describe the expected outcome".to_owned());
        }
        if shown.intent == intent {
            return Err("Nothing changed".to_owned());
        }
        self.command(
            &shown.summary.objective_id,
            ActionName::ObjectiveUpdateIntent,
            |objective_id| Intent::UpdateObjective {
                objective_id,
                expected_intent_revision: shown.intent_revision,
                intent,
            },
        )
    }

    pub fn start_execution(
        &self,
        model: ModelRef,
        thinking: Option<ThinkingLevel>,
    ) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        let is_default = self.store.state().settings.default_model.as_ref() == Some(&model);
        self.command(&objective_id, ActionName::ExecutionStart, |objective_id| {
            Intent::StartExecution {
                objective_id,
                model: model.clone(),
                thinking,
            }
        })?;
        if !is_default {
            self.emit(Intent::UpdateSettings {
                default_model: model,
            });
        }
        Ok(())
    }

    pub fn cancel(&self) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        self.command(&objective_id, ActionName::ExecutionCancel, |objective_id| {
            Intent::Cancel { objective_id }
        })
    }

    pub fn resume(&self) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        self.command(&objective_id, ActionName::ExecutionResume, |objective_id| {
            Intent::Resume { objective_id }
        })
    }

    pub fn set_composer(&self, text: &str, mode: DeliveryMode) {
        let Some(id) = self.selected() else { return };
        self.store.update(|s| {
            let ui = s.objective_ui_mut(&id);
            text.clone_into(&mut ui.composer_text);
            ui.composer_mode = mode;
            ((), Vec::new())
        });
    }

    pub fn send_message(&self, text: &str, mode: DeliveryMode) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        if text.trim().is_empty() {
            return Err("Type a message first".to_owned());
        }
        self.command(&objective_id, ActionName::MessageSend, |objective_id| {
            Intent::SendMessage {
                objective_id,
                text: text.to_owned(),
                mode,
            }
        })
    }

    pub fn freeze(&self) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        self.command(&objective_id, ActionName::ReviewFreeze, |objective_id| {
            Intent::Freeze { objective_id }
        })
    }

    pub fn return_for_revision(&self, shown: &ObjectiveDetail) -> Result<(), String> {
        let candidate = candidate_of(shown)?;
        self.command(
            &shown.summary.objective_id,
            ActionName::ReviewReturn,
            |objective_id| Intent::ReturnForRevision {
                objective_id,
                candidate_id: candidate.candidate_id,
            },
        )
    }

    pub fn verify(&self, command: &str) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        let argv = format::split_argv(command).map_err(str::to_owned)?;
        let candidate = self.current_candidate()?;
        self.command(&objective_id, ActionName::ReviewVerify, |objective_id| {
            Intent::Verify {
                objective_id,
                candidate_id: candidate.candidate_id,
                argv,
            }
        })
    }

    pub fn approval_needs_override(&self) -> bool {
        self.with_detail(needs_override).unwrap_or(true)
    }

    pub fn approve(
        &self,
        shown: &ObjectiveDetail,
        override_reason: Option<String>,
    ) -> Result<(), String> {
        let candidate = candidate_of(shown)?;
        let target_commit = shown.integration_target.commit.clone();
        let override_reason = override_reason.filter(|r| !r.trim().is_empty());
        if needs_override(shown) && override_reason.is_none() {
            return Err(
                "Checks are missing or not all passed — give an override reason".to_owned(),
            );
        }
        self.command(
            &shown.summary.objective_id,
            ActionName::ReviewApprove,
            |objective_id| Intent::Approve {
                objective_id,
                candidate_id: candidate.candidate_id,
                target_commit,
                override_reason,
            },
        )
    }

    pub fn refresh_candidate(&self) -> Result<(), String> {
        let objective_id = self.selected_or_err()?;
        let candidate = self.current_candidate()?;
        self.command(&objective_id, ActionName::ReviewRefresh, |objective_id| {
            Intent::Refresh {
                objective_id,
                candidate_id: candidate.candidate_id,
            }
        })
    }

    pub fn integrate(&self, shown: &ObjectiveDetail) -> Result<(), String> {
        let approval_id = shown
            .approval
            .as_ref()
            .filter(|a| a.state == ApprovalState::Valid)
            .map(|a| a.approval_id.clone())
            .ok_or("There is no valid approval")?;
        self.command(
            &shown.summary.objective_id,
            ActionName::ReviewIntegrate,
            |objective_id| Intent::Integrate {
                objective_id,
                approval_id,
            },
        )
    }

    pub fn complete(&self, shown: &ObjectiveDetail) -> Result<(), String> {
        self.command(
            &shown.summary.objective_id,
            ActionName::ObjectiveComplete,
            |objective_id| Intent::Complete { objective_id },
        )
    }

    pub fn discard(&self, shown: &ObjectiveDetail) -> Result<(), String> {
        self.command(
            &shown.summary.objective_id,
            ActionName::ObjectiveDiscard,
            |objective_id| Intent::Discard { objective_id },
        )
    }

    pub fn cleanup(&self, shown: &ObjectiveDetail, confirm_data_loss: bool) -> Result<(), String> {
        self.command(
            &shown.summary.objective_id,
            ActionName::ObjectiveCleanup,
            |objective_id| Intent::Cleanup {
                objective_id,
                confirm_data_loss,
            },
        )
    }

    pub fn delete_history(&self, shown: &ObjectiveDetail) -> Result<(), String> {
        self.command(
            &shown.summary.objective_id,
            ActionName::ObjectiveDeleteHistory,
            |objective_id| Intent::DeleteHistory { objective_id },
        )
    }

    pub fn create_objective(
        &self,
        workspace_id: WorkspaceId,
        title: &str,
        intent: ObjectiveIntent,
        integration_target: &str,
        start: StartPoint,
    ) -> Result<(), String> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > 200 {
            return Err("Give the Objective a title of 1–200 characters".to_owned());
        }
        if intent.outcome.trim().is_empty() {
            return Err("Describe the expected outcome".to_owned());
        }
        let start = match start {
            StartPoint::Target => StartPoint::Target,
            StartPoint::Commit(hex) => {
                let hex = hex.trim().to_ascii_lowercase();
                if !matches!(hex.len(), 40 | 64) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(
                        "Enter the full 40- or 64-character commit id, or leave the start point empty"
                            .to_owned(),
                    );
                }
                StartPoint::Commit(hex)
            }
        };
        self.emit(Intent::CreateObjective {
            workspace_id,
            title: title.to_owned(),
            intent,
            integration_target: integration_target.to_owned(),
            start,
        });
        Ok(())
    }

    pub fn agent_line(&self) -> Option<AgentLine> {
        let readiness = self.readiness();
        self.with_detail(|d| agent_line(d, &readiness))
    }
}

fn candidate_of(d: &ObjectiveDetail) -> Result<CandidateSummary, String> {
    d.current_candidate()
        .cloned()
        .ok_or_else(|| "There is no current candidate".to_owned())
}

fn needs_override(d: &ObjectiveDetail) -> bool {
    let Some(candidate) = d.current_candidate() else {
        return true;
    };
    let mut latest: Vec<&VerificationSummary> = Vec::new();
    for v in d
        .verifications
        .iter()
        .filter(|v| v.candidate_id == candidate.candidate_id)
    {
        match latest.iter_mut().find(|l| l.command == v.command) {
            Some(l) if l.started_at < v.started_at => *l = v,
            Some(_) => {}
            None => latest.push(v),
        }
    }
    latest.is_empty() || latest.iter().any(|v| v.state != VerificationState::Passed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLine {
    pub sentence: String,
    pub details: Option<String>,
}

pub(super) fn agent_line(d: &ObjectiveDetail, readiness: &Readiness) -> AgentLine {
    let resumable = d.availability(ActionName::ExecutionResume) == ActionAvailability::Enabled;
    let resume = |what: &str| {
        if resumable {
            format!("{what} Resume it to continue the same Agent Session.")
        } else {
            what.to_owned()
        }
    };
    let sentence = match (&d.session, d.summary.execution.state) {
        (_, ExecutionState::Starting) => "The agent is starting.".to_owned(),
        (_, ExecutionState::Running) => "The agent is working on a turn.".to_owned(),
        (_, ExecutionState::Idle) => "The agent is idle and waiting for your message.".to_owned(),
        (_, ExecutionState::Stopping) => "The agent is stopping.".to_owned(),
        (_, ExecutionState::Cancelled) => resume("The agent was cancelled."),
        (_, ExecutionState::Failed) => resume("The agent stopped after an error."),
        (Some(_), ExecutionState::None) => resume("The agent isn't running."),
        (None, ExecutionState::None) => match d.availability(ActionName::ExecutionStart) {
            ActionAvailability::NotOffered => "The agent hasn't started.".to_owned(),
            ActionAvailability::Disabled { .. } => {
                "The agent hasn't started and can't be started right now.".to_owned()
            }
            ActionAvailability::Enabled => format!(
                "The agent hasn't started. {}",
                match readiness {
                    Readiness::Ready { model, .. } =>
                        format!("Start it below with {}.", model.name),
                    Readiness::CatalogLoading => "Loading the models it can use…".to_owned(),
                    Readiness::NoProviders { .. } => {
                        "No model provider is available to start it.".to_owned()
                    }
                    Readiness::NoProviderChosen => {
                        "Choose a model provider below to start it.".to_owned()
                    }
                    Readiness::ModelsLoading { provider } => {
                        format!("Loading {provider}'s models…")
                    }
                    Readiness::NoModels { provider } => {
                        format!("{provider} has no models; choose another provider below.")
                    }
                    Readiness::NeedsCredentials { provider } => format!(
                        "Add credentials for {provider} to start it, or choose another provider \
                         below."
                    ),
                    Readiness::Restricted { provider } =>
                        format!("{provider} can't be used in LADE; choose another provider below."),
                }
            ),
        },
    };
    let details = d.session.as_ref().map(|s| {
        let mut details = format!(
            "Agent Session {} · association r{} · execution generation {} · model {}",
            s.session_id.as_str(),
            s.association_revision,
            s.execution_generation,
            s.model.label(),
        );
        if let Some(thinking) = s.thinking {
            let _ = write!(details, " · thinking {}", thinking.label());
        }
        details
    });
    AgentLine { sentence, details }
}

#[cfg(test)]
mod tests;
