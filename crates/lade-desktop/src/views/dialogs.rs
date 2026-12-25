//! The window's modal dialogs: confirmations, new Objective and intent forms, approval and
//! clean-up choices, feedback submission, choosing a repository and the help dialogs.

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use gtk4 as gtk;

use super::widgets::{
    self, Dialog, LimitedInput, MessageKind, label, set_accessible_label, space, vbox,
};
use crate::presentation::controller::intents::StartPoint;
use crate::presentation::controller::{
    Controller, FeedbackBatch, MAX_FEEDBACK_BATCH, UnsavedDraft,
};
use crate::presentation::keys::{self, AppAction, Keymap};
use crate::presentation::state::model::{
    Intent as ObjectiveIntent, NoticeLevel, NoticeScope, ObjectiveDetail, ReportCode, ServiceNotice,
};
use crate::presentation::state::store::StoreUpdate;
use crate::presentation::text::bound::{OVERRIDE_REASON_LIMIT, TEXT_LIMIT};
use crate::presentation::text::format;

fn labelled(name: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let unit = vbox(space::TIGHT);
    unit.append(&label(name, &["field-label"]));
    unit.append(control);
    unit
}

/// A feedback reference as people read it, with the exact range in its tooltip.
fn reference_line(text: &str, details: &str) -> gtk::Label {
    let line = label(text, &["meta"]);
    line.set_tooltip_text(Some(details));
    widgets::set_accessible_description(&line, details);
    line
}

pub fn confirm(
    opener: &impl IsA<gtk::Widget>,
    title: &str,
    body: &str,
    confirm_label: &str,
    destructive: bool,
    on_confirm: impl Fn() -> Result<(), String> + 'static,
) {
    let dialog = Dialog::new(opener, title, 440);
    dialog.body.append(&label(body, &[]));
    dialog.add_cancel().grab_focus();
    let ok = dialog.add_button(
        confirm_label,
        &[if destructive {
            "destructive"
        } else {
            "primary"
        }],
    );
    let window = dialog.window.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    ok.connect_clicked(move |_| match on_confirm() {
        Ok(()) => window.close(),
        Err(message) => d.show_error(&message),
    });
    dialog.present();
}

pub fn unsaved_drafts(
    opener: &impl IsA<gtk::Widget>,
    exit: bool,
    drafts: &[UnsavedDraft],
    connected: bool,
    on_discard: impl Fn() + 'static,
) -> gtk::Window {
    let count = drafts.len();
    let plural = if count == 1 { "" } else { "s" };
    let title = if exit {
        "Exit with unsaved feedback?"
    } else {
        "Close with unsaved feedback?"
    };
    let dialog = Dialog::new(opener, title, 520);
    let why = if connected {
        "The service has not acknowledged saving it"
    } else {
        "The service is not reachable, so it cannot be saved now"
    };
    dialog.body.append(&widgets::inline_message(
        MessageKind::Warning,
        &format!("{count} feedback draft{plural} not saved. {why}."),
        None,
    ));
    let items = vbox(space::ITEM);
    for draft in drafts {
        let entry = vbox(space::TIGHT);
        entry.add_css_class("confirm-item");
        entry.append(&label(&draft.objective, &["strong"]));
        entry.append(&reference_line(
            &draft.reference_label,
            &draft.reference_details,
        ));
        entry.append(&label(&draft.status, &[]));
        items.append(&entry);
    }
    dialog.body.append(&items);
    dialog.body.append(&label(
        "Unsaved text will be lost; the last saved version of each draft is kept. Keep the window open to retry saving.",
        &["secondary"],
    ));
    let keep = dialog.add_button("Keep window open", &[]);
    let window = dialog.window.clone();
    keep.connect_clicked(move |_| window.close());
    keep.grab_focus();
    let discard = dialog.add_button(
        if exit {
            "Exit and discard unsaved text"
        } else {
            "Close and discard unsaved text"
        },
        &["destructive"],
    );
    discard.connect_clicked(move |_| on_discard());
    dialog.present();
    dialog.window
}

pub fn approve_with_override(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    detail: ObjectiveDetail,
) {
    let dialog = Dialog::new(opener, "Approve with an override reason", 480);
    dialog.body.append(&label(
        "Checks for this candidate are missing or did not all pass. Your reason is recorded with the approval.",
        &["secondary"],
    ));
    let reason = gtk::TextView::new();
    let reason_input = LimitedInput::new(&reason, OVERRIDE_REASON_LIMIT, "the override reason");
    dialog.body.append(&reason_input.labelled(
        "Override reason",
        "Why approve without passing checks?",
        96,
        200,
    ));
    dialog.add_cancel();
    let ok = dialog.add_button("Approve candidate", &["primary"]);
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    ok.connect_clicked(
        move |_| match controller.approve(&detail, Some(reason_input.text())) {
            Ok(()) => window.close(),
            Err(message) => d.show_error(&message),
        },
    );
    dialog.present();
    reason.grab_focus();
}

pub fn cleanup(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    detail: ObjectiveDetail,
) {
    let (branch, unsent) = (&detail.branch, detail.unsent_drafts);
    let dialog = Dialog::new(opener, "Clean up branch and worktree", 480);
    dialog.body.append(&label(
        &format!(
            "This removes the branch {branch} and its worktree. The Objective, sent messages and check results are kept."
        ),
        &[],
    ));
    if unsent > 0 {
        dialog.body.append(&widgets::inline_message(
            MessageKind::Warning,
            &format!(
                "{unsent} unsent draft{} still reference this work.",
                if unsent == 1 { "" } else { "s" }
            ),
            None,
        ));
    }
    let check = gtk::CheckButton::with_label(
        "Also remove uncommitted or unretained data in the worktree (cannot be undone)",
    );
    dialog.body.append(&check);
    dialog.add_cancel().grab_focus();
    let ok = dialog.add_button("Clean up", &["destructive"]);
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    ok.connect_clicked(
        move |_| match controller.cleanup(&detail, check.is_active()) {
            Ok(()) => window.close(),
            Err(message) => d.show_error(&message),
        },
    );
    dialog.present();
}

pub fn delete_history(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    detail: ObjectiveDetail,
) {
    let dialog = Dialog::new(opener, "Delete Git history", 500);
    dialog.body.append(&label(
        &format!(
            "You will no longer be able to inspect the captures and candidates of “{}”, or check feedback against them. Its lade/ branch is deleted too.",
            detail.summary.title
        ),
        &[],
    ));
    dialog.body.append(&label(
        "Integrated commits, sent messages and check results are kept.",
        &[],
    ));
    let check =
        gtk::CheckButton::with_label("I understand this history cannot be restored by LADE");
    dialog.body.append(&check);
    dialog.add_cancel().grab_focus();
    let ok = dialog.add_button("Delete history", &["destructive"]);
    ok.set_sensitive(false);
    let button = ok.clone();
    check.connect_toggled(move |c| button.set_sensitive(c.is_active()));
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    ok.connect_clicked(move |_| {
        if !check.is_active() {
            return;
        }
        match controller.delete_history(&detail) {
            Ok(()) => window.close(),
            Err(message) => d.show_error(&message),
        }
    });
    dialog.present();
}

pub fn submit_feedback(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    batch: FeedbackBatch,
) {
    let dialog = Dialog::new(opener, "Submit feedback to the agent", 560);
    let (destination, details) = batch.destination.as_ref().map_or_else(
        || ("No Agent Session".to_owned(), String::new()),
        format::destination_label,
    );
    let destination = label(&destination, &[]);
    destination.set_tooltip_text((!details.is_empty()).then_some(details.as_str()));
    widgets::set_accessible_description(&destination, &details);
    dialog
        .body
        .append(&widgets::field("Destination", &destination));
    dialog.body.append(&widgets::field(
        "Delivery",
        &label(format::mode_label(batch.mode), &[]),
    ));
    let items = vbox(space::ITEM);
    for (index, item) in batch.items.iter().enumerate() {
        let entry = vbox(space::TIGHT);
        entry.add_css_class("confirm-item");
        entry.append(&reference_line(
            &format!("{}. {}", index + 1, item.reference_label),
            &item.reference_details,
        ));
        entry.append(&label(&item.body, &[]));
        items.append(&entry);
    }
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(320)
        .child(&items)
        .build();
    dialog.body.append(&scroll);
    if batch.deferred > 0 {
        dialog.body.append(&label(
            &format!(
                "One submission takes at most {MAX_FEEDBACK_BATCH} items; {} more {} unsent for the next one.",
                batch.deferred,
                if batch.deferred == 1 { "draft stays" } else { "drafts stay" }
            ),
            &["meta"],
        ));
    }
    dialog.add_cancel().grab_focus();
    let ok = dialog.add_button(
        &format!(
            "Submit {} item{}",
            batch.items.len(),
            if batch.items.len() == 1 { "" } else { "s" }
        ),
        &["primary"],
    );
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    ok.connect_clicked(move |_| match controller.submit_feedback(&batch) {
        Ok(()) => window.close(),
        Err(message) => d.show_error(&message),
    });
    dialog.present();
}

pub fn new_objective(opener: &impl IsA<gtk::Widget>, controller: &Rc<Controller>) {
    let Some(workspace) = controller.store.state().active_workspace().cloned() else {
        return;
    };
    let branches = workspace.branches;
    let dialog = Dialog::new(opener, "New Objective", 560);
    let entry = |name: &str, placeholder: &str| {
        let e = gtk::Entry::builder().placeholder_text(placeholder).build();
        set_accessible_label(&e, name);
        dialog.body.append(&labelled(name, &e));
        e
    };
    let title = entry("Title", "A short name, e.g. Retry failed uploads");
    let area = |name: &str, placeholder: &str| {
        let view = gtk::TextView::new();
        let input = LimitedInput::new(&view, TEXT_LIMIT, &name.to_lowercase());
        dialog
            .body
            .append(&input.labelled(name, placeholder, 56, 140));
        input
    };
    let outcome = area("Expected outcome", "What should be true when this is done?");
    let constraints = area("Constraints", "Limits the agent must respect (optional)");
    let acceptance = area(
        "Acceptance criteria",
        "How the result will be checked (optional)",
    );
    let refs: Vec<&str> = branches.iter().map(String::as_str).collect();
    let target = widgets::dropdown_or(&refs, "No branches found in this repository");
    target.set_hexpand(false);
    if let Some(index) = branches
        .iter()
        .position(|b| Some(b) == workspace.default_branch.as_ref())
        .and_then(|i| u32::try_from(i).ok())
    {
        target.set_selected(index);
    }
    set_accessible_label(&target, "Integration target");
    let receives = "The branch that receives the approved changes";
    widgets::set_accessible_description(&target, receives);
    let target_field = labelled("Integration target", &target);
    target_field.set_tooltip_text(Some(receives));
    dialog.body.append(&target_field);
    let start = entry(
        "Start point",
        "Leave empty to start from the target's current commit, or enter a commit",
    );
    dialog.add_cancel();
    let ok = dialog.add_button("Create Objective", &["primary"]);
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    let text = |input: &LimitedInput| input.text();
    let title_entry = title.clone();
    ok.connect_clicked(move |_| {
        let branch = branches
            .get(target.selected() as usize)
            .cloned()
            .unwrap_or_default();
        let start_text = start.text().trim().to_owned();
        let start_point = if start_text.is_empty() {
            StartPoint::Target
        } else {
            StartPoint::Commit(start_text)
        };
        let intent = ObjectiveIntent {
            outcome: text(&outcome),
            constraints: text(&constraints),
            acceptance: text(&acceptance),
        };
        match controller.create_objective(
            workspace.id.clone(),
            &title_entry.text(),
            intent,
            &branch,
            start_point,
        ) {
            Ok(()) => window.close(),
            Err(message) => d.show_error(&message),
        }
    });
    dialog.present();
    title.grab_focus();
}

pub fn edit_intent(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    detail: ObjectiveDetail,
) {
    let dialog = Dialog::new(opener, "Edit intent", 560);
    dialog.body.append(&label(
        "If you change the scope, tell the agent and review the work again.",
        &["secondary"],
    ));
    let area = |name: &str, placeholder: &str, text: &str| {
        let view = gtk::TextView::new();
        let input = LimitedInput::new(&view, TEXT_LIMIT, &name.to_lowercase());
        dialog
            .body
            .append(&input.labelled(name, placeholder, 56, 160));
        input.set_text(text);
        input
    };
    let outcome = area(
        "Expected outcome",
        "What should be true when this is done?",
        &detail.intent.outcome,
    );
    let constraints = area(
        "Constraints",
        "Limits the agent must respect (optional)",
        &detail.intent.constraints,
    );
    let acceptance = area(
        "Acceptance criteria",
        "How the result will be checked (optional)",
        &detail.intent.acceptance,
    );
    dialog.add_cancel();
    let ok = dialog.add_button("Save intent", &["primary"]);
    let window = dialog.window.clone();
    let controller = controller.clone();
    let dialog = Rc::new(dialog);
    let d = dialog.clone();
    let text = |input: &LimitedInput| input.text();
    let first = outcome.view.clone();
    ok.connect_clicked(move |_| {
        let intent = ObjectiveIntent {
            outcome: text(&outcome),
            constraints: text(&constraints),
            acceptance: text(&acceptance),
        };
        match controller.update_intent(&detail, intent) {
            Ok(()) => window.close(),
            Err(message) => d.show_error(&message),
        }
    });
    dialog.present();
    first.grab_focus();
}

/// The local path picked in a file dialog for a `what`, or why there is none. `None` when the
/// reader closed the dialog.
pub fn picked_path(
    result: Result<gio::File, glib::Error>,
    what: &str,
) -> Option<Result<PathBuf, String>> {
    match result {
        Ok(file) => {
            Some(file.path().ok_or_else(|| {
                format!("That {what} is not on this machine. Choose a local {what}.")
            }))
        }
        Err(e)
            if e.matches(gtk::DialogError::Dismissed) || e.matches(gtk::DialogError::Cancelled) =>
        {
            None
        }
        Err(e) => Some(Err(format!("The {what} picker failed: {}", e.message()))),
    }
}

/// Lets the reader pick a folder for `use_folder`, and says in a notice when that fails.
pub fn pick_folder(
    window: &gtk::Window,
    controller: &Rc<Controller>,
    title: &str,
    accept: &str,
    failure_scope: NoticeScope,
    use_folder: impl FnOnce(&Controller, PathBuf) + 'static,
) {
    let chooser = gtk::FileDialog::builder()
        .title(title)
        .accept_label(accept)
        .modal(true)
        .build();
    let controller = controller.clone();
    chooser.select_folder(
        Some(window),
        None::<&gio::Cancellable>,
        move |result| match picked_path(result, "folder") {
            Some(Ok(path)) => use_folder(&controller, path),
            Some(Err(message)) => {
                controller.store.apply(StoreUpdate::Notice(ServiceNotice {
                    level: NoticeLevel::Warning,
                    code: ReportCode::NotSent,
                    message,
                    scope: failure_scope,
                }));
            }
            None => {}
        },
    );
}

pub fn open_workspace(window: &gtk::Window, controller: &Rc<Controller>) {
    pick_folder(
        window,
        controller,
        "Choose the repository folder",
        "Choose folder",
        NoticeScope::WorkspaceOpen,
        Controller::open_workspace,
    );
}

pub fn costs_and_data(opener: &impl IsA<gtk::Widget>) {
    let dialog = Dialog::new(opener, "Costs and data", 560);
    for (title, text) in [
        (
            "Provider costs and terms",
            "Live models use your provider account. Its billing, usage limits, terms and privacy policy apply. LADE does not estimate or cap provider charges.",
        ),
        (
            "What is shared",
            "The agent sends your instructions, repository content it reads and tool results to the selected model provider. Review that provider's terms and privacy policy before starting. Agent tools can read the provider credentials released into their sandbox.",
        ),
        (
            "What stays on this machine",
            "LADE stores Objectives, messages, feedback drafts and captured changes locally. Work happens in an isolated branch and worktree. Integration into your target branch requires your separate approval and action.",
        ),
        (
            "Supported sign-in",
            "Use an API key from a supported provider. ChatGPT and other subscription logins don't work in LADE.",
        ),
    ] {
        dialog.body.append(&widgets::section_title(title));
        dialog.body.append(&label(text, &[]));
    }
    let close = dialog.add_button("Close", &["primary"]);
    let window = dialog.window.clone();
    close.connect_clicked(move |_| window.close());
    dialog.present();
    close.grab_focus();
}

/// One row per keybinding: its description beside an entry for its shortcut, or its fixed
/// shortcut and the reason it is fixed. Returns the grid and the entries by action.
fn shortcut_grid(keymap: &Keymap) -> (gtk::Grid, Vec<(AppAction, gtk::Entry)>) {
    let grid = gtk::Grid::new();
    grid.set_row_spacing(space::ITEM.unsigned_abs());
    grid.set_column_spacing(space::SECTION.unsigned_abs());
    grid.set_margin_end(space::SECTION);
    let mut entries: Vec<(AppAction, gtk::Entry)> = Vec::new();
    let defaults = Keymap::default();
    for (row, binding) in keys::DEFAULT_APP_KEYBINDINGS.iter().enumerate() {
        let row = i32::try_from(row).unwrap_or(i32::MAX);
        let name = label(binding.description, &[]);
        name.set_hexpand(true);
        name.set_valign(gtk::Align::Center);
        grid.attach(&name, 0, row, 1, 1);
        if let Some(reason) = binding.fixed {
            let fixed = vbox(space::TIGHT);
            fixed.append(&label(&keymap.label(binding.action), &["mono", "strong"]));
            fixed.append(&label(reason, &["meta"]));
            fixed.set_size_request(240, -1);
            grid.attach(&fixed, 1, row, 1, 1);
        } else {
            let entry = gtk::Entry::builder()
                .text(keymap.label(binding.action))
                .width_chars(18)
                .build();
            entry.add_css_class("mono");
            entry.set_size_request(240, -1);
            entry.set_tooltip_text(Some(&format!(
                "Default: {}",
                defaults.label(binding.action)
            )));
            set_accessible_label(&entry, &format!("Shortcut for {}", binding.description));
            grid.attach(&entry, 1, row, 1, 1);
            entries.push((binding.action, entry));
        }
    }
    (grid, entries)
}

pub fn shortcuts(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    path: Option<PathBuf>,
) {
    let keymap = controller.store.state().ui.keymap.clone();
    let dialog = Dialog::new(opener, "Keyboard shortcuts", 620);
    dialog.body.append(&label(
        "Use the default or a function key, such as Ctrl+F8.",
        &["secondary"],
    ));
    let (grid, entries) = shortcut_grid(&keymap);
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .min_content_height(260)
        .max_content_height(440)
        .overlay_scrolling(false)
        .child(&grid)
        .build();
    dialog.body.append(&scroll);
    let status = label("", &["meta"]);
    status.set_visible(false);
    dialog.body.append(&status);
    let reset = dialog.add_button("Reset to defaults", &[]);
    let close = dialog.add_button("Close", &[]);
    let apply = dialog.add_button("Apply", &["primary"]);
    let window = dialog.window.clone();
    close.connect_clicked(move |_| window.close());
    let dialog = Rc::new(dialog);
    let entries = Rc::new(entries);
    {
        let entries = entries.clone();
        let status = status.clone();
        let dialog = dialog.clone();
        reset.connect_clicked(move |_| {
            let defaults = Keymap::default();
            for (action, entry) in entries.iter() {
                entry.set_text(&defaults.label(*action));
            }
            widgets::clear(&dialog.error);
            status.set_text("Defaults staged in the fields. Choose Apply to use them.");
            status.set_visible(true);
        });
    }
    let controller = controller.clone();
    let first = entries.first().map(|(_, e)| e.clone());
    let shown = dialog.clone();
    apply.connect_clicked(move |button| {
        let proposal: Vec<(AppAction, String)> = keys::DEFAULT_APP_KEYBINDINGS
            .iter()
            .map(|b| {
                let text = entries
                    .iter()
                    .find(|(a, _)| *a == b.action)
                    .map_or_else(|| b.default.to_owned(), |(_, e)| e.text().to_string());
                (b.action, text)
            })
            .collect();
        match Keymap::propose(&proposal) {
            Err(mut errors) => {
                status.set_visible(false);
                errors.push("Nothing was changed; the current shortcuts still apply.".to_owned());
                dialog.show_errors(&errors);
            }
            Ok(keymap) => {
                widgets::clear(&dialog.error);
                for (action, entry) in entries.iter() {
                    entry.set_text(&keymap.label(*action));
                }
                let saved = path.as_ref().map(|p| keys::save(p, &keymap).map(|()| p));
                controller.set_keymap(keymap);
                let message = match saved {
                    Some(Ok(p)) => format!("Shortcuts applied and saved to {}.", p.display()),
                    Some(Err(e)) => format!(
                        "Shortcuts applied for this window, but they could not be saved: {e}"
                    ),
                    None => "Shortcuts applied for this window (no configuration directory: set XDG_CONFIG_HOME or HOME to keep them).".to_owned(),
                };
                status.set_text(&message);
                status.set_visible(true);
                widgets::announce(
                    button,
                    &message,
                    gtk::AccessibleAnnouncementPriority::Low,
                );
            }
        }
    });
    shown.present();
    if let Some(first) = first {
        first.grab_focus();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_path_is_local_or_says_why_there_is_none() {
        let pick = |result| picked_path(result, "file");
        assert_eq!(
            pick(Ok(gio::File::for_path("/tmp/session.jsonl"))),
            Some(Ok(PathBuf::from("/tmp/session.jsonl")))
        );
        assert_eq!(
            pick(Ok(gio::File::for_uri("remote://host/session.jsonl"))),
            Some(Err(
                "That file is not on this machine. Choose a local file.".to_owned()
            ))
        );
        let failed = |kind| pick(Err(glib::Error::new(kind, "no portal")));
        assert_eq!(
            failed(gtk::DialogError::Failed),
            Some(Err("The file picker failed: no portal".to_owned()))
        );
        assert_eq!(failed(gtk::DialogError::Dismissed), None);
        assert_eq!(failed(gtk::DialogError::Cancelled), None);
    }
}
