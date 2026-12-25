//! Agent Session controls: the model picker, session status and tree, profile resources, and
//! the host for extension dialogs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;

use super::dialogs;
use super::widgets::{
    self, Dialog, LimitedInput, MessageKind, field, hbox, label, set_accessible_label,
    set_focus_key, space, vbox,
};
use crate::presentation::controller::{Controller, SessionUse};
use crate::presentation::state::agent_session::{
    ForkPosition, ModelChoice, ModelInfo, ModelPicker, ModelRow, PickerChoices, ProviderInfo,
    ProviderStatus, Readiness, ResourceKind, ResourceState, SessionState, SessionTree,
    ThinkingLevel, TreeEntryKind, TreeNode, UiAnswer, UiDialog, UiPrompt,
};
use crate::presentation::state::model::{
    ActionAvailability, ActionSurface, NoticeScope, ObjectiveDetail, ObjectiveId,
};
use crate::presentation::text::bound::DIALOG_ANSWER_LIMIT;

/// About nine entries; a longer tree scrolls, with its actions in view below it.
const TREE_HEIGHT: i32 = 264;

fn section(title: &str) -> gtk::Box {
    let section = vbox(space::GROUP);
    section.append(&widgets::section_title(title));
    section
}

fn picker_field(title: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let field = vbox(space::TIGHT);
    field.append(&label(title, &["meta"]));
    field.append(control);
    field
}

fn import_profile_dialog(opener: &gtk::Button, controller: &Rc<Controller>) {
    let Some(window) = opener.root().and_downcast::<gtk::Window>() else {
        return;
    };
    dialogs::pick_folder(
        &window,
        controller,
        "Choose a pi agent directory (for example ~/.pi/agent)",
        "Import a copy",
        NoticeScope::General,
        Controller::import_profile,
    );
}

const IMPORT_PROFILE: &str = "Import a pi profile…";
const IMPORT_PROFILE_TOOLTIP: &str = "Copies AGENTS.md, skills, prompts, extensions and a valid models.json; the source is never changed";

fn select(dropdown: &gtk::DropDown, index: Option<usize>) {
    if let Some(index) = index.and_then(|i| u32::try_from(i).ok()) {
        dropdown.set_selected(index);
    }
}

fn no_providers(controller: &Rc<Controller>, error: Option<&str>) -> gtk::Box {
    let block = vbox(space::GROUP);
    let sentence = match error {
        Some(_) => "LADE can't load models right now.",
        None => "No model providers are available.",
    };
    block.append(&widgets::inline_message(
        MessageKind::Warning,
        sentence,
        error,
    ));
    let actions = hbox(space::ITEM);
    let retry = widgets::button("Retry loading models", &[]);
    let c = controller.clone();
    retry.connect_clicked(move |_| c.load_models(None));
    actions.append(&retry);
    let import = widgets::button(IMPORT_PROFILE, &[]);
    import.set_tooltip_text(Some(IMPORT_PROFILE_TOOLTIP));
    let c = controller.clone();
    import.connect_clicked(move |b| import_profile_dialog(b, &c));
    actions.append(&import);
    block.append(&actions);
    block
}

fn provider_field(controller: &Rc<Controller>, picker: &PickerChoices) -> gtk::Box {
    let names: Vec<String> = picker
        .providers
        .iter()
        .map(ProviderInfo::picker_label)
        .collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let providers = widgets::dropdown_or(&refs, "No model providers are available");
    set_accessible_label(&providers, "Provider for the agent");
    set_focus_key(&providers, "agent:provider");
    select(&providers, picker.selected_provider);
    let field = picker_field("Provider", &providers);
    if let Some(provider) = picker.provider() {
        let subtitle = provider.subtitle();
        providers.set_tooltip_text(Some(&subtitle));
        widgets::set_accessible_description(&providers, &subtitle);
        if let Some(reason) = &provider.reason {
            field.append(&match provider.status {
                ProviderStatus::Available => label(reason, &["meta"]).upcast::<gtk::Widget>(),
                _ => widgets::inline_message(
                    MessageKind::Warning,
                    reason,
                    provider.credential_help().as_deref(),
                )
                .upcast(),
            });
        }
        if provider.status == ProviderStatus::MissingCredentials {
            let check = widgets::button("Check again", &[]);
            check.set_halign(gtk::Align::Start);
            check.set_tooltip_text(Some("Ask LADE again whether this provider has a key"));
            set_focus_key(&check, "agent:check-credentials");
            let (c, id) = (controller.clone(), provider.id.clone());
            check.connect_clicked(move |_| c.load_models(Some(id.clone())));
            field.append(&check);
        }
    }
    let (c, ids) = (
        controller.clone(),
        picker
            .providers
            .iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>(),
    );
    let thinking = picker.choice.thinking;
    providers.connect_selected_notify(move |d| {
        if let Some(id) = ids.get(d.selected() as usize) {
            c.choose_model(ModelChoice {
                provider: Some(id.clone()),
                model: None,
                thinking,
            });
        }
    });
    field
}

fn model_dropdown(
    controller: &Rc<Controller>,
    picker: &PickerChoices,
    selected: Option<usize>,
) -> gtk::DropDown {
    let names: Vec<String> = picker.models.iter().map(ModelInfo::picker_label).collect();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let models = widgets::dropdown_or(&refs, "No models available");
    set_accessible_label(&models, "Model for the agent");
    set_focus_key(&models, "agent:model");
    select(&models, selected);
    let (c, ids) = (
        controller.clone(),
        picker
            .models
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
    );
    let (provider, thinking) = (picker.choice.provider.clone(), picker.choice.thinking);
    models.connect_selected_notify(move |d| {
        if let Some(id) = ids.get(d.selected() as usize) {
            c.choose_model(ModelChoice {
                provider: provider.clone(),
                model: Some(id.clone()),
                thinking,
            });
        }
    });
    models
}

fn thinking_dropdown(
    controller: &Rc<Controller>,
    levels: Vec<ThinkingLevel>,
    selected: Option<usize>,
) -> gtk::DropDown {
    let names: Vec<&str> = levels.iter().map(|l| l.label()).collect();
    let thinking = widgets::dropdown_or(&names, "No thinking levels");
    set_accessible_label(&thinking, "Thinking level");
    set_focus_key(&thinking, "agent:thinking");
    select(&thinking, selected);
    let c = controller.clone();
    thinking.connect_selected_notify(move |d| {
        if let Some(level) = levels.get(d.selected() as usize) {
            let mut choice = c.store.state().agent_session.choice.clone();
            choice.thinking = *level;
            c.choose_model(choice);
        }
    });
    thinking
}

/// Builds the provider, model and thinking controls from the decisions in
/// [`AgentSessionState::model_picker`](crate::presentation::state::agent_session::AgentSessionState::model_picker).
pub fn model_picker(controller: &Rc<Controller>) -> gtk::Box {
    let picker = controller.store.state().agent_session.model_picker();
    let picker = match picker {
        ModelPicker::Loading => {
            let block = vbox(space::GROUP);
            block.append(&label("Loading the available models…", &["meta"]));
            return block;
        }
        ModelPicker::NoProviders { error } => return no_providers(controller, error.as_deref()),
        ModelPicker::Choices(picker) => picker,
    };
    let block = vbox(space::GROUP);
    if let Some(error) = &picker.catalog_error {
        block.append(&widgets::inline_message(
            MessageKind::Warning,
            "Some model providers may be missing.",
            Some(error),
        ));
    }
    block.append(&provider_field(controller, &picker));
    match &picker.model_row {
        ModelRow::Ready {
            selected_model,
            thinking,
            selected_thinking,
        } => {
            let models = model_dropdown(controller, &picker, *selected_model);
            block.append(&picker_field("Model", &models));
            let thinking = thinking_dropdown(controller, thinking.clone(), *selected_thinking);
            block.append(&picker_field("Thinking", &thinking));
        }
        ModelRow::Hidden => {}
        ModelRow::Problem(problem) => {
            block.append(&picker_field("Model", &label(problem, &["secondary"])));
        }
    }
    block
}

pub fn session_section(
    controller: &Rc<Controller>,
    detail: &ObjectiveDetail,
    picked: &Rc<RefCell<Option<String>>>,
    report: &Rc<dyn Fn(Result<(), String>)>,
) -> gtk::Box {
    let s = section("Agent Session (pi)");
    let objective = detail.summary.objective_id.clone();
    let (session, tree, export) = {
        let state = controller.store.state();
        (
            state.agent_session.sessions.get(&objective).cloned(),
            state.agent_session.trees.get(&objective).cloned(),
            state.agent_session.exports.get(&objective).cloned(),
        )
    };
    session_status(&s, session.as_ref(), export.as_deref());
    s.append(&session_tools(controller, &objective, report));
    if let Some(tree) = tree {
        s.append(&session_tree(controller, &tree, picked, report));
    }
    s
}

/// The session's pi id once it reports one, and the last export.
fn session_status(s: &gtk::Box, session: Option<&SessionState>, export: Option<&str>) {
    if let Some(pi) = session.and_then(|s| s.pi_session_id.as_ref()) {
        let id = widgets::line_label(pi, &["mono", "meta"], gtk::pango::EllipsizeMode::Middle);
        s.append(&field("pi session", &id));
    }
    if let Some(path) = export {
        let line = widgets::line_label(path, &["mono", "meta"], gtk::pango::EllipsizeMode::Start);
        s.append(&field("Last export", &line));
    }
}

/// The button that gives the running agent the chosen model and thinking level.
pub fn apply_model(
    controller: &Rc<Controller>,
    report: &Rc<dyn Fn(Result<(), String>)>,
) -> gtk::Box {
    let row = vbox(space::TIGHT);
    let change = controller.model_change();
    let availability = match &change {
        Ok(availability) => availability.clone(),
        Err(reason) => ActionAvailability::Disabled {
            reason: reason.clone(),
        },
    };
    let (c, r) = (controller.clone(), Rc::clone(report));
    let apply = widgets::compact_action("Apply model and thinking", &availability, move |_| {
        r(c.configure_session());
    });
    apply.set_halign(gtk::Align::Start);
    row.append(&apply);
    if let Ok(ActionAvailability::Disabled { reason }) = &change {
        row.append(&label(reason, &["meta"]));
    }
    row
}

/// The session commands, each enabled when the session allows it.
fn session_tools(
    controller: &Rc<Controller>,
    objective: &ObjectiveId,
    report: &Rc<dyn Fn(Result<(), String>)>,
) -> gtk::Box {
    let tools = vbox(space::TIGHT);
    let button = |text: &str, when: SessionUse, run: Rc<dyn Fn() -> Result<(), String>>| {
        let report = Rc::clone(report);
        widgets::list_action_row(
            text,
            &controller.session_availability(when),
            false,
            move |_| {
                report(run());
            },
        )
    };
    let c = controller.clone();
    tools.append(&button(
        "Show session tree",
        SessionUse::Running,
        Rc::new(move || c.load_session_tree()),
    ));
    let c = controller.clone();
    tools.append(&button(
        "Compact context",
        SessionUse::BetweenTurns,
        Rc::new(move || c.compact_session()),
    ));
    let c = controller.clone();
    tools.append(&button(
        "Reload session resources",
        SessionUse::BetweenTurns,
        Rc::new(move || c.reload_session()),
    ));
    let c = controller.clone();
    tools.append(&button(
        "Export session",
        SessionUse::Running,
        Rc::new(move || c.export_session()),
    ));
    let (c, r, o) = (controller.clone(), Rc::clone(report), objective.clone());
    let import = widgets::list_action_row(
        "Import session…",
        &controller.session_availability(SessionUse::BetweenTurns),
        false,
        move |b| {
            let Some(window) = b.root().and_downcast::<gtk::Window>() else {
                return;
            };
            let dialog = gtk::FileDialog::builder()
                .title("Import a pi session file (JSONL)")
                .accept_label("Import")
                .modal(true)
                .build();
            let (controller, report, objective) = (c.clone(), r.clone(), o.clone());
            dialog.open(Some(&window), None::<&gio::Cancellable>, move |result| {
                if let Some(picked) = dialogs::picked_path(result, "file") {
                    report(picked.and_then(|path| controller.import_session(objective, path)));
                }
            });
        },
    );
    widgets::explain_action(
        &import,
        "Starts a new pi session with the imported conversation. Approvals and Git state are not \
         restored, and feedback addressed to this session is refused.",
    );
    tools.append(&import);
    tools
}

/// The shown entries of the session tree, and the moves the picked one allows. The current entry
/// is picked until the reader picks another, which `picked` keeps across rebuilds.
fn session_tree(
    controller: &Rc<Controller>,
    tree: &SessionTree,
    picked: &Rc<RefCell<Option<String>>>,
    report: &Rc<dyn Fn(Result<(), String>)>,
) -> gtk::Box {
    let section = vbox(space::ITEM);
    section.append(&widgets::section_title("Session tree"));
    if tree.truncated {
        section.append(&label("Older entries are not shown.", &["meta"]));
    }
    let nodes: Rc<[TreeNode]> = tree.entries.as_slice().into();
    if nodes.is_empty() {
        section.append(&label("No entries yet.", &["meta"]));
        return section;
    }
    let position = |id: Option<&str>| nodes.iter().position(|n| Some(n.entry_id.as_str()) == id);
    let current = position(tree.leaf_id.as_deref());
    let list = gtk::ListBox::new();
    list.add_css_class("tree-list");
    list.set_selection_mode(gtk::SelectionMode::Browse);
    set_accessible_label(&list, "Session tree");
    for (index, node) in nodes.iter().enumerate() {
        list.append(&tree_row(node, current == Some(index)));
    }
    let actions = hbox(space::ITEM);
    let show_actions = {
        let (c, r, nodes, actions) = (
            controller.clone(),
            Rc::clone(report),
            Rc::clone(&nodes),
            actions.clone(),
        );
        move |list: &gtk::ListBox, index: usize| {
            widgets::clear(&actions);
            if let Some(node) = nodes.get(index) {
                tree_actions(&actions, &c, list, node, current == Some(index), &r);
            }
        }
    };
    let selected = position(picked.borrow().as_deref())
        .or(current)
        .unwrap_or(nodes.len() - 1);
    let row = i32::try_from(selected)
        .ok()
        .and_then(|i| list.row_at_index(i));
    list.select_row(row.as_ref());
    show_actions(&list, selected);
    let picked = Rc::clone(picked);
    list.connect_row_selected(move |list, row| {
        if let Some(index) = row.and_then(|r| usize::try_from(r.index()).ok()) {
            picked.replace(nodes.get(index).map(|n| n.entry_id.clone()));
            show_actions(list, index);
        }
    });
    let scroll = widgets::region_scroll(&list);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(TREE_HEIGHT);
    if let Some(row) = row {
        reveal_once(&scroll, &row);
    }
    section.append(&scroll);
    section.append(&actions);
    section
}

/// Scrolls to `row` once, when the list first has a size.
fn reveal_once(scroll: &gtk::ScrolledWindow, row: &gtk::ListBoxRow) {
    let pending = Cell::new(true);
    let row = row.downgrade();
    scroll.vadjustment().connect_changed(move |adjustment| {
        if adjustment.page_size() <= 0.0 || !pending.replace(false) {
            return;
        }
        let row = row.clone();
        gtk::glib::idle_add_local_once(move || {
            if let Some(row) = row.upgrade()
                && let Some(viewport) = row
                    .ancestor(gtk::Viewport::static_type())
                    .and_downcast::<gtk::Viewport>()
            {
                viewport.scroll_to(&row, None);
            }
        });
    });
}

/// One entry: the reader's messages lead, and what follows each is set in under it.
fn tree_row(node: &TreeNode, current: bool) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    set_focus_key(&row, &format!("tree:{}", node.entry_id));
    let line = hbox(space::ITEM);
    let mine = node.kind == TreeEntryKind::User;
    let steps = node.depth.min(12) + usize::from(!mine);
    line.set_margin_start(i32::try_from(steps).unwrap_or_default() * space::SECTION);
    let text = widgets::line_label(
        &node.text(),
        if mine {
            &["tree-text", "file-name"]
        } else {
            &["tree-text", "meta"]
        },
        gtk::pango::EllipsizeMode::End,
    );
    text.set_hexpand(true);
    line.append(&text);
    if current {
        let here = label("Current", &["meta"]);
        here.set_wrap(false);
        line.append(&here);
    }
    row.set_child(Some(&line));
    set_accessible_label(
        &row,
        &format!(
            "{}: {}{}",
            node.kind.label(),
            node.label,
            if current { ", current" } else { "" }
        ),
    );
    row
}

/// The moves from one entry. Each hands focus back to the list, which outlives the buttons.
fn tree_actions(
    actions: &gtk::Box,
    controller: &Rc<Controller>,
    list: &gtk::ListBox,
    node: &TreeNode,
    current: bool,
    report: &Rc<dyn Fn(Result<(), String>)>,
) {
    let between_turns = controller.session_availability(SessionUse::BetweenTurns);
    let add = |text: &str,
               availability: &ActionAvailability,
               explanation: &str,
               run: fn(&Controller, &str) -> Result<(), String>| {
        let (c, id, r) = (controller.clone(), node.entry_id.clone(), Rc::clone(report));
        let list = list.downgrade();
        let button = widgets::compact_action(text, availability, move |_| {
            if let Some(row) = list.upgrade().and_then(|l| l.selected_row()) {
                row.grab_focus();
            }
            r(run(&c, &id));
        });
        if *availability == ActionAvailability::Enabled {
            button.set_tooltip_text(Some(explanation));
            widgets::set_accessible_description(&button, explanation);
        }
        actions.append(&button);
    };
    let go = if current && !node.resends() && between_turns == ActionAvailability::Enabled {
        ActionAvailability::Disabled {
            reason: "The conversation is already here".to_owned(),
        }
    } else {
        between_turns.clone()
    };
    add(
        "Go here",
        &go,
        if node.resends() {
            "Continue the conversation from before this message. Files don't change."
        } else {
            "Continue the conversation from here. Files don't change."
        },
        |c, id| c.navigate_session(id),
    );
    add(
        "Clone",
        &between_turns,
        "Start a new pi session with the history up to here. Feedback addressed to this session is refused.",
        |c, id| c.fork_session(id, ForkPosition::At),
    );
    // Last, so that the others stay put when the picked entry has no Fork.
    if node.kind == TreeEntryKind::User {
        add(
            "Fork",
            &between_turns,
            "Start a new pi session with the history before this message. Feedback addressed to this session is refused.",
            |c, id| c.fork_session(id, ForkPosition::Before),
        );
    }
}

pub const RESOURCES_TITLE: &str = "LADE profile resources";

pub fn resources_section(controller: &Rc<Controller>) -> gtk::Box {
    let s = vbox(space::GROUP);
    let Some(inventory) = controller.store.state().agent_session.inventory.clone() else {
        s.append(&label("Loading the LADE profile…", &["meta"]));
        return s;
    };
    let dir = widgets::line_label(
        &inventory.profile_dir,
        &["mono", "meta"],
        gtk::pango::EllipsizeMode::Start,
    );
    dir.set_tooltip_text(Some(&inventory.profile_dir));
    s.append(&field("Profile", &dir));
    if inventory.entries.is_empty() {
        s.append(&label(
            "No skills, prompt templates, context file or extensions yet.",
            &["meta"],
        ));
    }
    for entry in &inventory.entries {
        let row = vbox(space::TIGHT);
        let approvable = entry.kind == ResourceKind::Extension
            && !matches!(entry.state, ResourceState::Active | ResourceState::Refused);
        let line = hbox(space::ITEM);
        let name = label(&entry.name, &[]);
        name.set_hexpand(true);
        name.set_tooltip_text(entry.sha256.as_deref());
        line.append(&name);
        let state = match entry.state {
            ResourceState::Active => label(entry.kind.label(), &["meta"]),
            ResourceState::PendingApproval | ResourceState::Refused => {
                label(entry.state.label(), &["warning-text"])
            }
            ResourceState::Rejected => label(entry.state.label(), &["meta"]),
        };
        state.set_wrap(false);
        state.set_tooltip_text(Some(entry.kind.label()));
        line.append(&state);
        set_accessible_label(
            &line,
            &format!(
                "{}: {}, {}",
                entry.kind.label(),
                entry.name,
                entry.state.label()
            ),
        );
        row.append(&line);
        // The hash is what an approval covers.
        if let Some(sha) = entry.sha256.as_ref().filter(|_| approvable) {
            row.append(&widgets::line_label(
                sha,
                &["mono", "meta"],
                gtk::pango::EllipsizeMode::Middle,
            ));
        }
        if let Some(reason) = &entry.reason {
            row.append(&match entry.state {
                ResourceState::PendingApproval | ResourceState::Refused => {
                    widgets::warning_line(reason).upcast::<gtk::Widget>()
                }
                _ => label(reason, &["meta"]).upcast(),
            });
        }
        if entry.kind == ResourceKind::Extension
            && let Some(sha) = entry.sha256.clone()
            && entry.state != ResourceState::Refused
        {
            let buttons = hbox(space::ITEM);
            if approvable {
                let approve = widgets::button(&format!("Approve {}", entry.name), &[]);
                let (c, name, sha) = (controller.clone(), entry.name.clone(), sha.clone());
                approve.connect_clicked(move |_| c.decide_resource(&name, &sha, true));
                buttons.append(&approve);
            }
            if entry.state != ResourceState::Rejected {
                let reject = widgets::button("Reject", &[]);
                let (c, name) = (controller.clone(), entry.name.clone());
                reject.connect_clicked(move |_| c.decide_resource(&name, &sha, false));
                buttons.append(&reject);
            }
            row.append(&buttons);
        }
        s.append(&row);
    }
    if !inventory.restrictions.is_empty() {
        let list = vbox(space::TIGHT);
        for restriction in &inventory.restrictions {
            list.append(&label(restriction, &["meta"]));
        }
        s.append(&widgets::disclosure(
            "Trust rules and restrictions",
            false,
            &list,
            |_| {},
        ));
    }
    let actions = hbox(space::ITEM);
    let no_providers = matches!(
        controller.store.state().agent_session.readiness(),
        Readiness::NoProviders { .. }
    );
    if !no_providers {
        let c = controller.clone();
        let import = widgets::button(IMPORT_PROFILE, &[]);
        import.set_tooltip_text(Some(IMPORT_PROFILE_TOOLTIP));
        import.connect_clicked(move |b| import_profile_dialog(b, &c));
        actions.append(&import);
    }
    let c = controller.clone();
    let refresh = widgets::button("Refresh resources", &[]);
    refresh.connect_clicked(move |_| c.load_resources());
    actions.append(&refresh);
    s.append(&actions);
    s
}

/// Where the answer to an open dialog stands. The service closes the dialog when it accepts one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Unsent,
    Sent,
    Refused,
}

struct OpenDialog {
    shell: Dialog,
    answer: Rc<Cell<Answer>>,
}

#[derive(Default)]
pub struct DialogHost {
    open: RefCell<HashMap<String, OpenDialog>>,
}

impl DialogHost {
    pub fn sync(&self, opener: &impl IsA<gtk::Widget>, controller: &Rc<Controller>) {
        let dialogs = controller.store.state().agent_session.dialogs.clone();
        let stale: Vec<String> = self
            .open
            .borrow()
            .keys()
            .filter(|id| !dialogs.iter().any(|d| &d.ui_id == *id))
            .cloned()
            .collect();
        for id in stale {
            let closed = self.open.borrow_mut().remove(&id);
            if let Some(dialog) = closed {
                dialog.shell.window.close();
            }
        }
        for dialog in dialogs {
            if let Some(open) = self.open.borrow().get(&dialog.ui_id) {
                let state = controller.store.state();
                if open.answer.get() == Answer::Sent
                    && let Some(refusal) =
                        state.last_refusal(&dialog.objective_id, ActionSurface::Dialog)
                {
                    open.answer.set(Answer::Refused);
                    open.shell.show_error(&refusal.message);
                }
                continue;
            }
            let open = present(opener, controller, &dialog);
            self.open.borrow_mut().insert(dialog.ui_id.clone(), open);
        }
    }
}

fn present(
    opener: &impl IsA<gtk::Widget>,
    controller: &Rc<Controller>,
    dialog: &UiDialog,
) -> OpenDialog {
    let shell = Dialog::new(opener, dialog.prompt.title(), 480);
    shell.body.append(&label(
        &format!(
            "An extension asks (session generation {}):",
            dialog.generation
        ),
        &["meta"],
    ));
    let progress = Rc::new(Cell::new(Answer::Unsent));
    let send = {
        let controller = controller.clone();
        let ui_id = dialog.ui_id.clone();
        let progress = progress.clone();
        Rc::new(move |answer: UiAnswer| {
            if progress.replace(Answer::Sent) != Answer::Sent {
                let _ = controller.answer_dialog(&ui_id, answer);
            }
        })
    };
    let value: Rc<dyn Fn() -> UiAnswer> = match &dialog.prompt {
        UiPrompt::Confirm { message, .. } => {
            shell.body.append(&label(message, &[]));
            Rc::new(|| UiAnswer::Confirm(true))
        }
        UiPrompt::Select { options, .. } => {
            let refs: Vec<&str> = options.iter().map(String::as_str).collect();
            let choice = widgets::dropdown_or(&refs, "The extension offered no choices");
            set_accessible_label(&choice, "Choice");
            shell.body.append(&choice);
            let options = options.clone();
            Rc::new(move || {
                options
                    .get(choice.selected() as usize)
                    .cloned()
                    .map_or(UiAnswer::Cancel, UiAnswer::Value)
            })
        }
        UiPrompt::Input { placeholder, .. } => {
            let entry = gtk::Entry::builder().placeholder_text(placeholder).build();
            set_accessible_label(&entry, "Answer");
            shell.body.append(&entry);
            Rc::new(move || UiAnswer::Value(entry.text().to_string()))
        }
        UiPrompt::Editor { prefill, .. } => {
            let view = gtk::TextView::new();
            let input = LimitedInput::new(&view, DIALOG_ANSWER_LIMIT, "this answer");
            input.set_text(prefill);
            set_accessible_label(&view, "Answer");
            shell
                .body
                .append(&input.field(&widgets::bounded_text(&view, 120, 320)));
            Rc::new(move || UiAnswer::Value(input.text()))
        }
    };
    let confirm = matches!(dialog.prompt, UiPrompt::Confirm { .. });
    let deny = shell.add_button(if confirm { "Deny" } else { "Cancel" }, &[]);
    let s = send.clone();
    deny.connect_clicked(move |_| {
        s(if confirm {
            UiAnswer::Confirm(false)
        } else {
            UiAnswer::Cancel
        });
    });
    let ok = shell.add_button(if confirm { "Allow" } else { "Answer" }, &["primary"]);
    let s = send.clone();
    ok.connect_clicked(move |_| s(value()));
    // Closing cancels, and like any answer waits for the service. After a refusal the window
    // closes at once, so that a service that keeps refusing can't hold the reader here.
    let answer = progress.clone();
    let (controller, ui_id) = (controller.clone(), dialog.ui_id.clone());
    shell.window.connect_close_request(move |_| {
        let open = |d: &UiDialog| d.ui_id == ui_id;
        let waiting = controller
            .store
            .state()
            .agent_session
            .dialogs
            .iter()
            .any(open);
        if !waiting {
            return gtk::glib::Propagation::Proceed;
        }
        let refused = answer.get() == Answer::Refused;
        send(UiAnswer::Cancel);
        if refused {
            gtk::glib::Propagation::Proceed
        } else {
            gtk::glib::Propagation::Stop
        }
    });
    deny.grab_focus();
    shell.present();
    OpenDialog {
        shell,
        answer: progress,
    }
}
