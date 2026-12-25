//! The Overview tab: the objective summary, its next step and its other actions.

use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;

use crate::presentation::objective_actions::{self, PanelAction, Tone};
use crate::presentation::state::model::{
    ActionAvailability, ActionName, ActionSurface, ObjectiveDetail,
};
use crate::presentation::state::store::MainView;
use crate::presentation::text::{format, objective};
use crate::views::dialogs;
use crate::views::widgets::{
    self, MessageKind, action_row, field, inline_message, label, set_accessible_description,
    set_focus_key, space, vbox,
};

use super::{Inspector, group_separator, section};

impl Inspector {
    pub(super) fn render_overview(self: &Rc<Self>) {
        widgets::clear(&self.overview);
        let (selected, failure) = {
            let state = self.controller.store.state();
            (
                state.ui.selected.is_some(),
                state.selected_failure().map(str::to_owned),
            )
        };
        self.tabs.root.set_visible(selected);
        let Some(detail) = self.detail() else {
            if let Some(failure) = failure {
                let controller = self.controller.clone();
                self.overview
                    .append(&widgets::failed_load(&failure, move || {
                        controller.retry_objective();
                    }));
            } else if selected {
                self.overview
                    .append(&label("Loading Objective…", &["meta"]));
            }
            return;
        };
        let next = self.render_next_area(&detail);
        self.render_more_actions(&detail, next.as_ref());
        self.render_intent(&detail);
        self.render_details(&detail);
    }

    /// The next step for the Objective, with the errors, refusals and notes that bear on it.
    fn render_next_area(self: &Rc<Self>, detail: &ObjectiveDetail) -> Option<PanelAction> {
        let next_area = vbox(space::ITEM);
        next_area.add_css_class("next-action");
        if let Some(approval) = &detail.approval {
            next_area.append(&label(format::approval_label(approval.state), &["meta"]));
        }
        let blocker = objective_actions::start_blocker(
            self.controller.store.state().agent_session.catalog.as_ref(),
        );
        let pointer = objective_actions::agent_pointer(detail, blocker);
        if let Some(pointer) = &pointer {
            let open = widgets::button(pointer.label, &[]);
            open.set_halign(gtk::Align::Start);
            set_focus_key(&open, "overview:open-activity");
            if let Some(blocker) = &pointer.blocker {
                next_area.append(&label(blocker, &["meta"]));
                set_accessible_description(&open, blocker);
            }
            let controller = self.controller.clone();
            open.connect_clicked(move |_| controller.set_view(MainView::Activity));
            next_area.append(&open);
        }
        let next = objective_actions::next_action(detail);
        match &next {
            Some(next) => next_area.append(&self.action_widget(next, true)),
            None if !detail.summary.lifecycle.is_archived() && pointer.is_none() => {
                next_area.append(&label("No step is available right now.", &["meta"]));
            }
            None => {}
        }
        if let Some(error) = self.last_error.borrow().as_ref() {
            next_area.append(&inline_message(MessageKind::Error, error, None));
        }
        for surface in [ActionSurface::Review, ActionSurface::Closing] {
            if let Some(refusal) = self.refusal(&detail.summary.objective_id, surface) {
                next_area.append(&refusal);
            }
        }
        if let Some(note) = self.command_note(&detail.summary.objective_id) {
            next_area.append(&note);
        }
        if next_area.first_child().is_some() {
            self.overview.append(&next_area);
        }
        next
    }

    /// The other actions, regular then destructive, in the More actions disclosure.
    fn render_more_actions(self: &Rc<Self>, detail: &ObjectiveDetail, next: Option<&PanelAction>) {
        let (regular, destructive) = objective_actions::more_actions(detail, next);
        if !regular.is_empty() || !destructive.is_empty() || detail.history_deleted {
            let list = vbox(space::TIGHT);
            for action in &regular {
                list.append(&self.action_widget(action, false));
            }
            if !destructive.is_empty() || detail.history_deleted {
                if !regular.is_empty() {
                    list.append(&group_separator());
                }
                for action in &destructive {
                    list.append(&self.action_widget(action, false));
                }
                if detail.history_deleted {
                    list.append(&label(
                        "Git history deleted: retention references and branch were removed on request.",
                        &["meta"],
                    ));
                }
            }
            let this = Rc::downgrade(self);
            self.overview.append(&widgets::disclosure(
                objective_actions::MORE_ACTIONS_TITLE,
                self.more_open.get(),
                &list,
                move |open| {
                    if let Some(this) = this.upgrade() {
                        this.more_open.set(open);
                    }
                },
            ));
        }
    }

    /// The Objective's intent and the command that edits it.
    fn render_intent(self: &Rc<Self>, detail: &ObjectiveDetail) {
        let intent = section("Intent");
        for (key, value) in [
            ("Outcome", &detail.intent.outcome),
            ("Constraints", &detail.intent.constraints),
            ("Acceptance", &detail.intent.acceptance),
        ] {
            if value.is_empty() {
                continue;
            }
            let block = vbox(space::TIGHT);
            block.append(&label(key, &["meta"]));
            block.append(&label(value, &["prose"]));
            intent.append(&block);
        }
        let this = Rc::downgrade(self);
        intent.append(&widgets::list_action_row(
            "Edit intent",
            &detail.availability(ActionName::ObjectiveUpdateIntent),
            false,
            move |b| {
                if let Some(this) = this.upgrade()
                    && let Some(detail) = this.detail()
                {
                    dialogs::edit_intent(b, &this.controller, detail);
                }
            },
        ));
        if let Some(refusal) = self.refusal(&detail.summary.objective_id, ActionSurface::Intent) {
            intent.append(&refusal);
        }
        self.overview.append(&intent);
    }

    /// The Objective's details rows in their disclosure.
    fn render_details(self: &Rc<Self>, detail: &ObjectiveDetail) {
        let rows = vbox(space::ITEM);
        for row in objective::details_rows(detail) {
            let value =
                widgets::line_label(&row.value, &["mono"], gtk::pango::EllipsizeMode::Middle);
            value.set_tooltip_text(Some(&row.full));
            set_accessible_description(&value, &row.full);
            rows.append(&field(row.key, &value));
        }
        let this = Rc::downgrade(self);
        self.overview.append(&widgets::disclosure(
            objective::DETAILS_TITLE,
            self.details_open.get(),
            &rows,
            move |open| {
                if let Some(this) = this.upgrade() {
                    this.details_open.set(open);
                }
            },
        ));
    }

    fn action_widget(self: &Rc<Self>, action: &PanelAction, prominent: bool) -> gtk::Box {
        let this = Rc::downgrade(self);
        let name = action.action;
        let on_click = move |b: &gtk::Button| {
            if let Some(this) = this.upgrade() {
                this.activate(name, b);
            }
        };
        let destructive = action.tone == Tone::Destructive;
        let enabled = action.availability == ActionAvailability::Enabled;
        let note = match name {
            ActionName::ReviewApprove if enabled && self.controller.approval_needs_override() => {
                Some(action.note.clone().unwrap_or_else(|| {
                    "Checks missing or not all passed: approval needs a recorded override reason."
                        .to_owned()
                }))
            }
            _ => action.note.clone(),
        }
        .filter(|_| enabled);
        let row = if prominent {
            let classes: &[&str] = match action.tone {
                Tone::Primary if note.is_none() => &["primary"],
                Tone::Destructive => &["destructive"],
                Tone::Primary | Tone::Neutral => &[],
            };
            action_row(&action.label, &action.availability, classes, on_click)
        } else {
            widgets::list_action_row(&action.label, &action.availability, destructive, on_click)
        };
        if let Some(note) = note {
            row.append(&label(&note, &["meta", "list-action-reason"]));
        }
        row
    }

    fn activate(self: &Rc<Self>, action: ActionName, button: &gtk::Button) {
        let Some(detail) = self.detail() else { return };
        let controller = self.controller.clone();
        match action {
            ActionName::ReviewFreeze => self.report(controller.freeze()),
            ActionName::ReviewRefresh => self.report(controller.refresh_candidate()),
            ActionName::ReviewReturn => dialogs::confirm(
                button,
                "Return for revision",
                "The current candidate becomes historical and any approval or override is invalidated before the agent may change the work again.",
                "Return for revision",
                false,
                move || controller.return_for_revision(&detail),
            ),
            ActionName::ReviewApprove => {
                if controller.approval_needs_override() {
                    dialogs::approve_with_override(button, &controller, detail);
                } else {
                    self.report(controller.approve(&detail, None));
                }
            }
            ActionName::ReviewIntegrate => {
                let target = detail.integration_target.label();
                dialogs::confirm(
                    button,
                    "Integrate approved candidate",
                    &format!(
                        "Create a squash commit on {target} from the approved candidate. The target must be unchanged and its checkout clean."
                    ),
                    "Integrate",
                    false,
                    move || controller.integrate(&detail),
                );
            }
            ActionName::ObjectiveComplete => dialogs::confirm(
                button,
                "Complete without changes",
                "The Objective is completed with no repository change.",
                "Complete",
                false,
                move || controller.complete(&detail),
            ),
            ActionName::ObjectiveDiscard => {
                let title = detail.summary.title.clone();
                dialogs::confirm(
                    button,
                    "Discard Objective",
                    &format!(
                        "“{title}” will be abandoned without integration and its agent stopped. Branch and worktree stay until you clean up."
                    ),
                    "Discard",
                    true,
                    move || controller.discard(&detail),
                );
            }
            ActionName::ObjectiveCleanup => {
                dialogs::cleanup(button, &controller, detail);
            }
            ActionName::ObjectiveDeleteHistory => {
                dialogs::delete_history(button, &controller, detail);
            }
            ActionName::ObjectiveUpdateIntent => dialogs::edit_intent(button, &controller, detail),
            ActionName::ExecutionStart
            | ActionName::ExecutionCancel
            | ActionName::ExecutionResume
            | ActionName::MessageSend
            | ActionName::FeedbackSubmit
            | ActionName::ReviewVerify => {}
        }
    }
}
