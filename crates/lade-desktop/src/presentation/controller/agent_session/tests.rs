use super::*;
use crate::presentation::controller::tests::{edit_detail, main_selected};
use crate::presentation::state::agent_session::{
    AgentSessionState, AgentSessionUpdate, Catalog, ModelInfo, ProviderInfo, ProviderStatus,
    UiDialog, UiPrompt,
};
use crate::presentation::test_fixture;

fn catalog(providers: Vec<ProviderInfo>, error: Option<&str>) -> StoreUpdate {
    StoreUpdate::AgentSession(AgentSessionUpdate::Catalog(Catalog {
        providers,
        error: error.map(str::to_owned),
    }))
}

fn provider(id: &str, name: &str, status: ProviderStatus) -> ProviderInfo {
    ProviderInfo {
        id: id.into(),
        name: name.into(),
        auth: Vec::new(),
        status,
        reason: None,
        variables: Vec::new(),
        models: 1,
    }
}

/// `provider` offers a model per id, each without reasoning.
fn models(provider: &str, ids: &[&str]) -> StoreUpdate {
    StoreUpdate::AgentSession(AgentSessionUpdate::Models {
        provider: provider.into(),
        models: ids
            .iter()
            .map(|id| ModelInfo {
                provider: provider.into(),
                id: (*id).into(),
                name: (*id).into(),
                reasoning: false,
                thinking: vec![ThinkingLevel::Off],
            })
            .collect(),
    })
}

#[test]
fn the_picker_uses_the_service_catalogue_and_loads_models_on_demand() {
    let (controller, sink, _) = main_selected();
    controller.store.apply(catalog(
        vec![provider("local-llm", "Fixture", ProviderStatus::Available)],
        None,
    ));
    assert_eq!(
        sink.intents.borrow().as_slice(),
        [Intent::LoadModels {
            provider: Some("local-llm".into())
        }]
    );
    assert_eq!(
        controller.readiness(),
        Readiness::ModelsLoading {
            provider: "Fixture".into()
        }
    );
    assert_eq!(
        controller.chosen_model().unwrap_err(),
        "Loading Fixture's models…"
    );
    controller.store.apply(models("local-llm", &["scripted"]));
    let (model, thinking) = controller.chosen_model().unwrap();
    assert_eq!(model, ModelRef::new("local-llm", "scripted"));
    assert_eq!(thinking, ThinkingLevel::Off);
}

#[test]
fn readiness_tells_apart_no_catalogue_no_provider_loading_and_no_models() {
    let (controller, sink, _) = main_selected();
    controller.store.update(|s| {
        s.agent_session = AgentSessionState::default();
        ((), Vec::new())
    });
    assert_eq!(controller.readiness(), Readiness::CatalogLoading);
    controller.store.apply(catalog(
        Vec::new(),
        Some("worker sandbox unavailable: sandbox_unavailable"),
    ));
    assert_eq!(
        controller.readiness(),
        Readiness::NoProviders {
            error: Some("worker sandbox unavailable: sandbox_unavailable".into())
        }
    );
    assert_eq!(
        controller.chosen_model().unwrap_err(),
        "LADE can't load models right now."
    );
    assert!(sink.intents.borrow().is_empty(), "nothing to load");
    let anthropic = |status| provider("anthropic", "Anthropic", status);
    controller.store.apply(catalog(
        vec![anthropic(ProviderStatus::MissingCredentials)],
        None,
    ));
    assert_eq!(
        controller
            .store
            .state()
            .agent_session
            .choice
            .provider
            .as_deref(),
        Some("anthropic")
    );
    controller.store.apply(models("anthropic", &[]));
    assert_eq!(
        controller.readiness(),
        Readiness::NeedsCredentials {
            provider: "Anthropic".into()
        }
    );
    assert_eq!(
        controller.chosen_model().unwrap_err(),
        "Add credentials for Anthropic to start the agent."
    );
    controller
        .store
        .apply(catalog(vec![anthropic(ProviderStatus::Restricted)], None));
    assert_eq!(
        controller.readiness(),
        Readiness::Restricted {
            provider: "Anthropic".into()
        }
    );
    controller
        .store
        .apply(catalog(vec![anthropic(ProviderStatus::Available)], None));
    assert_eq!(
        controller.readiness(),
        Readiness::NoModels {
            provider: "Anthropic".into()
        }
    );
}

#[test]
fn dialogs_are_answered_explicitly_with_their_generation() {
    let (controller, sink, _) = main_selected();
    assert!(
        controller
            .answer_dialog("missing", UiAnswer::Cancel)
            .is_err()
    );
    controller.store.apply_all(vec![StoreUpdate::AgentSession(
        AgentSessionUpdate::DialogOpened(UiDialog {
            objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE),
            ui_id: "00000000-0000-4000-8000-000000000042".into(),
            generation: 3,
            prompt: UiPrompt::Confirm {
                title: "Proceed?".into(),
                message: "m".into(),
            },
        }),
    )]);
    controller
        .answer_dialog(
            "00000000-0000-4000-8000-000000000042",
            UiAnswer::Confirm(true),
        )
        .unwrap();
    assert!(matches!(
        sink.intents.borrow().as_slice(),
        [Intent::RespondDialog {
            generation: 3,
            answer: UiAnswer::Confirm(true),
            ..
        }]
    ));
}

#[test]
fn session_operations_need_a_live_session() {
    let (controller, sink, _) = main_selected();
    let state = controller
        .store
        .state()
        .selected_detail()
        .map(|d| d.summary.execution.state);
    let result = controller.compact_session();
    if let Some(ExecutionState::Idle) = state {
        assert!(result.is_ok());
    } else {
        assert!(result.is_err());
        assert!(sink.intents.borrow().is_empty());
    }
}

#[test]
fn configuring_waits_only_for_a_running_turn() {
    let (controller, sink, _) = main_selected();
    controller.store.apply_all(vec![
        catalog(
            vec![provider("local-llm", "Fixture", ProviderStatus::Available)],
            None,
        ),
        models("local-llm", &["scripted"]),
    ]);
    let execution = |state| {
        edit_detail(&controller, |d| d.summary.execution.state = state);
    };
    sink.intents.borrow_mut().clear();
    execution(ExecutionState::Running);
    assert_eq!(
        controller.configure_session().unwrap_err(),
        "Wait until the current turn has finished"
    );
    assert_eq!(
        controller.session_availability(SessionUse::OutsideTurn),
        ActionAvailability::Disabled {
            reason: "Wait until the current turn has finished".into()
        }
    );
    assert_eq!(
        controller.session_availability(SessionUse::Running),
        ActionAvailability::Enabled
    );
    assert_eq!(
        controller.compact_session().unwrap_err(),
        "Wait until the current turn has finished"
    );
    assert!(controller.export_session().is_ok());
    execution(ExecutionState::Cancelled);
    assert_eq!(
        controller.session_availability(SessionUse::OutsideTurn),
        ActionAvailability::Enabled,
        "the view offers what the controller accepts"
    );
    assert_eq!(
        controller.session_availability(SessionUse::BetweenTurns),
        ActionAvailability::Disabled {
            reason: "Start or resume the agent first".into()
        }
    );
    assert!(controller.configure_session().is_ok());
    assert_eq!(
        controller.compact_session().unwrap_err(),
        "Start or resume the agent first"
    );
    assert!(matches!(
        sink.intents.borrow().as_slice(),
        [
            Intent::ExportSession { .. },
            Intent::ConfigureSession { .. }
        ]
    ));
}

#[test]
fn a_model_change_is_offered_only_when_the_choice_differs_from_the_running_one() {
    let (controller, _, _) = main_selected();
    let running = |state| {
        edit_detail(&controller, |d| d.summary.execution.state = state);
    };
    let choose = |name: &str| {
        controller.choose_model(ModelChoice {
            provider: Some("test-provider".into()),
            model: Some(name.into()),
            thinking: ThinkingLevel::Off,
        });
    };
    controller.store.apply_all(vec![
        catalog(
            vec![provider(
                "test-provider",
                "Test provider",
                ProviderStatus::Available,
            )],
            None,
        ),
        models("test-provider", &["test-model", "other-model"]),
    ]);
    running(ExecutionState::Idle);
    choose("test-model");
    assert_eq!(
        controller.model_change().unwrap_err(),
        "The agent already uses this model and thinking level"
    );
    choose("other-model");
    assert_eq!(controller.model_change(), Ok(ActionAvailability::Enabled));
    running(ExecutionState::Running);
    assert_eq!(
        controller.model_change(),
        Ok(ActionAvailability::Disabled {
            reason: "Wait until the current turn has finished".into()
        })
    );
}
