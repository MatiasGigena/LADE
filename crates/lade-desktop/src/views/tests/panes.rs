//! The window's panes over the shared fixture: what each shows for the selected Objective, and
//! how the frame, shortcuts, closing guard and dialogs behave.

use lade_protocol::client::ErrorCode;

use crate::presentation::controller::intents::{Intent, RecordingSink};
use crate::presentation::keys::{AppAction, Keymap};
use crate::presentation::layout::LayoutClass;
use crate::presentation::state::agent_session::{
    AgentSessionUpdate, SessionTree, TreeEntryKind, TreeNode, UiAnswer, UiDialog, UiPrompt,
};
use crate::presentation::state::model::{
    ActionSurface, ActivityItem, ActivityItemId, ActivityRole, ArtifactDigest, Basis, CandidateId,
    ConnectionState, FileEncoding, FilePage, Load, ObjectiveId, Refusal, RepoPath, ReportCode,
    SessionId, Side, WorkspaceId,
};
use crate::presentation::state::store::{InspectorTab, MainView, ViewerMode};
use crate::presentation::terminal::{TerminalEnd, TerminalMode};
use crate::presentation::test_fixture;
use crate::views::tests::capture::populate_changes;
use crate::views::tests::{
    build, button_named, descendants, laid_out, settle, settle_until, shows, toplevel,
};
use crate::views::*;

/// A presented, connected window over the fixture, with the main Objective selected, and the
/// intents it has sent.
fn connected(width: i32, height: i32) -> (Rc<App>, Rc<RecordingSink>) {
    let (app, sink) = build(ConnectionState::Connected);
    app.window.set_default_size(width, height);
    app.present();
    app.controller
        .select_objective(&ObjectiveId::new(test_fixture::MAIN_OBJECTIVE));
    settle_until("the panes are shown", || {
        laid_out(&app.workbench.root) && laid_out(&app.inspector.root)
    });
    (app, sink)
}

#[test]
#[ignore = "requires a graphical display"]
fn the_rail_lists_objectives_and_selecting_one_shows_it_in_the_workbench() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        assert!(shows(&app.rail.root, "Make retries safe"));
        assert!(shows(&app.rail.root, "Explain interrupted work"));
        // The title stays in the rail; the workbench shows the selected Objective's step.
        assert!(!shows(&app.workbench.root, "Make retries safe"));
        assert!(shows(&app.workbench.root, "Step 4 of 5: Review"));
        sink.intents.borrow_mut().clear();
        app.controller
            .select_objective(&ObjectiveId::new(test_fixture::SECOND_OBJECTIVE));
        settle_until("the workbench shows the second Objective's step", || {
            shows(&app.workbench.root, "Step 1 of 5: Inspect")
        });
        assert!(
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::LoadObjective { .. }))
        );
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn an_objective_that_could_not_be_loaded_shows_the_error_and_a_retry() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let id = ObjectiveId::new("unknown");
        app.controller.select_objective(&id);
        app.controller.set_view(MainView::Activity);
        for root in [&app.inspector.root, &app.activity.root] {
            app.store.apply(StoreUpdate::ObjectiveLoadFailed {
                objective_id: id.clone(),
                refusal: Refusal {
                    code: ReportCode::Rejected(ErrorCode::InvalidRequest),
                    message: "Couldn't load Objective.".into(),
                    details: String::new(),
                },
            });
            settle_until("the error is shown", || {
                shows(root, "Couldn't load Objective.")
            });
            assert!(!shows(root, "Loading"));
            sink.intents.borrow_mut().clear();
            let retry = button_named(root, "Retry").expect("retry action");
            retry.emit_clicked();
            assert_eq!(
                sink.intents.borrow().first(),
                Some(&Intent::LoadObjective {
                    objective_id: id.clone()
                })
            );
            assert!(shows(root, "Loading"));
        }
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_later_page_that_cannot_be_added_is_explained_beside_its_action() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let id = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
        let path = RepoPath::utf8("a.txt");
        let page = |digest: &str, offset, text: &str| {
            StoreUpdate::FilePage(FilePage {
                objective_id: id.clone(),
                basis: Basis::Working,
                path: path.clone(),
                side: Side::New,
                artifact_digest: ArtifactDigest::new(digest),
                total_bytes: 12,
                offset,
                length: 4,
                encoding: FileEncoding::Utf8,
                text: Some(text.into()),
                eof: false,
                version_label: "working".into(),
            })
        };
        app.controller.set_viewer_mode(ViewerMode::FullFile);
        app.controller.select_file(&path);
        app.store.apply_all(vec![
            page("old", 0, "abcd"),
            StoreUpdate::FilePageFailed {
                objective_id: id.clone(),
                basis: Basis::Working,
                path: path.clone(),
                side: Side::New,
                offset: 4,
                message: "Couldn't open file.".into(),
            },
        ]);
        settle_until("the error is shown", || {
            shows(&app.workbench.root, "Couldn't open file.")
        });
        assert!(button_named(&app.workbench.root, "Load more").is_some());
        app.store.apply(page("new", 4, "efgh"));
        settle_until("the change is shown", || {
            shows(
                &app.workbench.root,
                "This file changed since it was opened.",
            )
        });
        assert!(button_named(&app.workbench.root, "Load more").is_none());
        sink.intents.borrow_mut().clear();
        let refresh = widgets::find_named(
            app.workbench.root.upcast_ref(),
            &format!("{}viewer:load-more", widgets::FOCUS_KEY_PREFIX),
        );
        refresh
            .and_downcast::<gtk::Button>()
            .expect("refresh action")
            .emit_clicked();
        assert!(sink.intents.borrow().iter().any(|i| matches!(
            i,
            Intent::OpenFile { path: p, offset: 0, .. } if p == &path
        )));
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_header_names_only_a_connection_problem_and_switches_the_main_view() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        assert!(!shows(&app.header.root, "Connected"));
        app.store
            .apply(StoreUpdate::Connection(ConnectionState::Reconnecting {
                attempt: 2,
            }));
        settle_until("the header shows the reconnect", || {
            shows(&app.header.root, "Reconnecting")
        });
        assert_eq!(
            header::connection_problem(&ConnectionState::Disconnected {
                reason: "closed".into()
            }),
            Some((
                "○ Disconnected".to_owned(),
                "Disconnected — closed".to_owned()
            ))
        );
        assert_eq!(
            header::connection_problem(&ConnectionState::Connected),
            None
        );
        app.store.apply_all(vec![
            StoreUpdate::Connection(ConnectionState::Connected),
            StoreUpdate::Notifications(Err("no server".into())),
        ]);
        settle_until("the header says notifications are off", || {
            shows(&app.header.root, "Notifications off")
        });
        app.store.apply(StoreUpdate::Notifications(Ok(())));
        settle_until("the header stops saying so", || {
            !shows(&app.header.root, "Notifications off")
        });
        app.controller.set_view(MainView::Activity);
        settle_until("the activity view replaces the workbench", || {
            app.activity.root.is_mapped() && !app.workbench.root.is_mapped()
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_inspector_tabs_show_the_objective_its_checks_and_its_drafts() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        assert!(shows(&app.inspector.root, "Harden network calls"));
        app.controller.set_inspector_tab(InspectorTab::Evidence);
        settle_until("the evidence tab shows its checks", || {
            app.inspector.pages.current_page() == Some(1) && shows(&app.inspector.root, "npm test")
        });
        app.controller.set_inspector_tab(InspectorTab::Feedback);
        settle_until("the feedback tab is shown", || {
            app.inspector.pages.current_page() == Some(2) && !shows(&app.inspector.root, "npm test")
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn every_icon_button_is_at_least_32_by_32() {
    gtk::test_synced(|| {
        for (width, expected) in [
            (1440, ["Keyboard shortcuts and Exit", "New Objective"]),
            (800, ["Keyboard shortcuts and Exit", "Search"]),
        ] {
            let (app, _) = build(ConnectionState::Connected);
            app.window.set_default_size(width, 900);
            app.present();
            settle_until("the window is laid out", || laid_out(&app.header.root));
            let buttons: Vec<gtk::Widget> = descendants(app.window.upcast_ref())
                .into_iter()
                .filter(|w| w.has_css_class("icon-button") && w.is_mapped())
                .collect();
            for name in expected {
                assert!(
                    buttons
                        .iter()
                        .any(|b| b.tooltip_text().is_some_and(|t| t.starts_with(name))),
                    "{name} is shown at {width}"
                );
            }
            for button in buttons {
                let bounds = button.compute_bounds(&button).expect("a border box");
                assert!(
                    bounds.width() >= 32.0 && bounds.height() >= 32.0,
                    "{:?}: {bounds:?}",
                    button.tooltip_text()
                );
            }
            app.window.close();
        }
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_change_set_too_large_to_list_says_how_many_files_are_missing() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        populate_changes(&app);
        app.store.update(|s| {
            let id = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
            if let Some(Load::Loaded(list)) = s.changes.get_mut(&id) {
                list.files.truncate(2);
                list.total_files = 3000;
                list.truncated = true;
            }
            ((), vec![Change::Changes(id)])
        });
        settle_until("the whole Change Set is counted", || {
            shows(&app.workbench.root, "3000 files changed")
        });
        assert!(shows(
            &app.workbench.root,
            "2 of its 3000 changed files are shown"
        ));
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn drafts_of_a_replaced_session_offer_to_address_the_current_one() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_inspector_tab(InspectorTab::Feedback);
        let offer = || button_named(&app.inspector.root, "Address to current session");
        settle_until("the feedback tab is shown", || {
            shows(&app.inspector.root, "Submit feedback")
        });
        assert!(offer().is_none());
        app.store.update(|s| {
            let id = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
            if let Some(Load::Loaded(detail)) = s.details.get_mut(&id) {
                detail.session.as_mut().expect("session").session_id = SessionId::new("forked");
            }
            ((), vec![Change::Detail(id)])
        });
        settle_until("the drafts offer the new session", || offer().is_some());
        offer().expect("offer").emit_clicked();
        assert!(
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::RetargetDraft { .. }))
        );
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn activity_states_what_the_agent_is_doing() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_view(MainView::Activity);
        settle_until("the activity view explains the agent", || {
            shows(
                &app.activity.root,
                "The agent is idle and waiting for your message.",
            )
        });
        assert!(
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::LoadActivity { .. })),
            "showing activity loads it"
        );
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_terminal_pane_offers_to_open_a_terminal_for_the_objective() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_view(MainView::Terminal);
        settle_until("the terminal pane offers to open", || {
            button_named(&app.terminal.root, "Open terminal").is_some()
        });
        let open = button_named(&app.terminal.root, "Open terminal").expect("open action");
        sink.intents.borrow_mut().clear();
        open.emit_clicked();
        settle_until("the open request is sent", || {
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::OpenTerminal { .. }))
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_terminal_takes_the_panes_size_when_its_objective_is_selected_again() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let ids = [test_fixture::MAIN_OBJECTIVE, test_fixture::SECOND_OBJECTIVE];
        for id in ids {
            app.store.apply(StoreUpdate::TerminalOpened {
                objective_id: ObjectiveId::new(id),
                terminal_id: format!("terminal-{id}"),
                mode: TerminalMode::ReadWrite,
                cols: 80,
                rows: 24,
            });
        }
        app.controller.set_view(MainView::Terminal);
        for id in ids {
            app.controller.select_objective(&ObjectiveId::new(id));
            settle_until(&format!("the terminal of {id} is resized"), || {
                sink.intents.borrow().iter().any(|i| {
                    matches!(i, Intent::ResizeTerminal { objective_id, .. }
                        if objective_id.as_str() == id)
                })
            });
        }
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_program_can_hide_the_terminal_cursor_until_the_terminal_ends() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        app.store.apply_all(vec![
            StoreUpdate::TerminalOpened {
                objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE),
                terminal_id: "terminal".into(),
                mode: TerminalMode::ReadWrite,
                cols: 80,
                rows: 24,
            },
            StoreUpdate::TerminalOutput {
                terminal_id: "terminal".into(),
                seq: 1,
                data: "\x1b[?25l".into(),
                dropped: 0,
            },
        ]);
        app.controller.set_view(MainView::Terminal);
        settle_until("the cursor is hidden", || {
            !app.terminal.view.is_cursor_visible()
        });
        app.store.apply(StoreUpdate::TerminalClosed {
            terminal_id: "terminal".into(),
            end: TerminalEnd::ConnectionLost,
        });
        settle_until("the ended terminal has a cursor to read with", || {
            app.terminal.view.is_cursor_visible()
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_compact_window_shows_the_region_switches() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        assert!(!app.region_bar.is_visible());
        app.apply_width(800);
        settle_until("the region switches appear", || app.region_bar.is_visible());
        assert_eq!(app.store.state().ui.layout, LayoutClass::Compact);
        app.apply_width(1440);
        settle_until("the region switches hide", || !app.region_bar.is_visible());
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn every_rebindable_action_has_a_shortcut_that_follows_the_keymap() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let installed: Vec<AppAction> = app.shortcuts.borrow().iter().map(|(a, _)| *a).collect();
        let expected: Vec<AppAction> = keys::DEFAULT_APP_KEYBINDINGS
            .iter()
            .map(|b| b.action)
            .filter(|a| *a != AppAction::CloseDialog)
            .collect();
        assert_eq!(installed, expected);
        let entries: Vec<(AppAction, String)> = keys::DEFAULT_APP_KEYBINDINGS
            .iter()
            .map(|b| match b.action {
                AppAction::ShowActivity => (b.action, "F9".to_owned()),
                action => (action, b.default.to_owned()),
            })
            .collect();
        let keymap = Keymap::propose(&entries).expect("F9 is free");
        app.controller.set_keymap(keymap);
        settle_until("the shortcut follows the keymap", || {
            app.shortcuts
                .borrow()
                .iter()
                .find(|(a, _)| *a == AppAction::ShowActivity)
                .and_then(|(_, s)| s.trigger())
                .is_some_and(|t| t.to_str() == "F9")
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn closing_without_unsaved_text_needs_no_confirmation() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        assert!(app.guard_unsaved(CloseAfter::Window));
        assert!(app.loss_dialog.borrow().is_none());
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_confirmation_closes_on_success_and_keeps_a_refusal_in_view() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let attempts = Rc::new(Cell::new(0));
        let count = attempts.clone();
        dialogs::confirm(
            &app.window,
            "Discard Objective",
            "Gone for good.",
            "Discard",
            true,
            move || {
                count.set(count.get() + 1);
                if count.get() == 1 {
                    Err("The service refused".into())
                } else {
                    Ok(())
                }
            },
        );
        settle_until("the confirmation opens", || {
            toplevel("Discard Objective").is_some_and(|w| laid_out(&w))
        });
        let window = toplevel("Discard Objective").expect("confirmation");
        let discard = button_named(&window, "Discard").expect("confirm action");
        assert!(discard.has_css_class("destructive"));
        discard.emit_clicked();
        settle_until("the refusal is shown", || {
            shows(&window, "The service refused")
        });
        assert!(window.is_visible(), "a refusal keeps the dialog open");
        discard.emit_clicked();
        settle_until("the confirmation closes", || !window.is_visible());
        assert_eq!(attempts.get(), 2);
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_notification_opens_only_a_known_objective() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        for (target, selected) in [
            ("unknown", test_fixture::MAIN_OBJECTIVE),
            (
                test_fixture::SECOND_OBJECTIVE,
                test_fixture::SECOND_OBJECTIVE,
            ),
        ] {
            app.open_from_notification(target);
            assert_eq!(
                app.store.state().ui.selected,
                Some(ObjectiveId::new(selected))
            );
        }
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_discard_confirmation_acts_on_its_objective_after_the_selection_moved() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        widgets::find_named(
            app.inspector.root.upcast_ref(),
            &format!("{}disclosure:More actions", widgets::FOCUS_KEY_PREFIX),
        )
        .and_downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
        settle_until("the discard action is shown", || {
            button_named(&app.inspector.root, "Discard Objective").is_some()
        });
        button_named(&app.inspector.root, "Discard Objective")
            .unwrap()
            .emit_clicked();
        settle_until("the confirmation opens", || {
            toplevel("Discard Objective").is_some_and(|w| laid_out(&w))
        });
        app.open_from_notification(test_fixture::SECOND_OBJECTIVE);
        sink.intents.borrow_mut().clear();
        button_named(&toplevel("Discard Objective").unwrap(), "Discard")
            .unwrap()
            .emit_clicked();
        assert_eq!(
            sink.intents.borrow().as_slice(),
            [Intent::Discard {
                objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE)
            }]
        );
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_new_objective_is_created_in_the_repository_its_form_was_opened_for() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let workspace = app.store.state().active_workspace().cloned().unwrap();
        dialogs::new_objective(&app.window, &app.controller);
        settle_until("the form opens", || {
            toplevel("New Objective").is_some_and(|w| laid_out(&w))
        });
        let form = toplevel("New Objective").unwrap();
        let fields = descendants(form.upcast_ref());
        fields
            .iter()
            .find_map(|w| w.downcast_ref::<gtk::Entry>())
            .unwrap()
            .set_text("Title");
        fields
            .iter()
            .find_map(|w| w.downcast_ref::<gtk::TextView>())
            .unwrap()
            .buffer()
            .set_text("Outcome");
        let mut other = workspace.clone();
        other.id = WorkspaceId::new("other");
        app.store.apply(StoreUpdate::WorkspaceOpened(other));
        sink.intents.borrow_mut().clear();
        button_named(&form, "Create Objective")
            .unwrap()
            .emit_clicked();
        assert!(matches!(
            sink.intents.borrow().as_slice(),
            [Intent::CreateObjective { workspace_id, .. }] if workspace_id == &workspace.id
        ));
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_session_sections_show_the_model_and_the_resources_awaiting_approval() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let window = gtk::Window::new();
        let content = widgets::vbox(0);
        content.append(&session::model_picker(&app.controller));
        content.append(&session::resources_section(&app.controller));
        window.set_child(Some(&content));
        window.present();
        settle_until("the session sections are shown", || {
            shows(&content, "ask.js")
                && descendants(content.upcast_ref())
                    .into_iter()
                    .filter_map(|w| w.downcast::<gtk::DropDown>().ok())
                    .any(|d| d.is_mapped())
        });
        window.close();
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_session_tree_offers_the_moves_of_the_picked_entry_once() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_view(MainView::Activity);
        let node = |id: &str, parent: Option<&str>, kind, label: &str| TreeNode {
            entry_id: id.into(),
            parent_id: parent.map(str::to_owned),
            kind,
            label: label.into(),
            bookmark: None,
            depth: 0,
        };
        let mut entries = vec![
            node("0", None, TreeEntryKind::User, "First message"),
            node("1", Some("0"), TreeEntryKind::Assistant, "First answer"),
        ];
        for i in 2..40_u32 {
            let parent = (i - 1).to_string();
            entries.push(node(
                &i.to_string(),
                Some(&parent),
                TreeEntryKind::Assistant,
                &format!("Answer {i}"),
            ));
        }
        let apply_tree = |leaf: &str| {
            app.store
                .apply(StoreUpdate::AgentSession(AgentSessionUpdate::Tree {
                    objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE),
                    tree: SessionTree::ordered(entries.clone(), Some(leaf.into()), false),
                }));
        };
        apply_tree("39");
        let root = app.activity.root.upcast_ref::<gtk::Widget>();
        widgets::find_named(
            root,
            &format!("{}disclosure:Agent settings", widgets::FOCUS_KEY_PREFIX),
        )
        .and_downcast::<gtk::ToggleButton>()
        .unwrap()
        .set_active(true);
        let row = |id: &str| {
            widgets::find_named(root, &format!("{}tree:{id}", widgets::FOCUS_KEY_PREFIX))
                .and_downcast::<gtk::ListBoxRow>()
                .unwrap()
        };
        settle_until("the tree is shown", || {
            shows(&app.activity.root, "Session tree") && laid_out(&row("39"))
        });
        let list = row("39").parent().and_downcast::<gtk::ListBox>().unwrap();
        let scroll = list
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
            .unwrap();
        settle_until("a long tree opens at the current entry", || {
            scroll.vadjustment().value() > 0.0
        });
        // The current entry is picked: there is nowhere to go, and an answer has no Fork.
        assert!(row("39").is_selected());
        assert!(!button_named(root, "Go here").unwrap().is_sensitive());
        assert!(!shows(&app.activity.root, "Fork"));

        list.select_row(Some(&row("0")));
        for action in ["Go here", "Clone", "Fork"] {
            let offered = descendants(root)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk::Button>().ok())
                .filter(|b| b.is_mapped() && b.label().as_deref() == Some(action))
                .count();
            assert_eq!(offered, 1, "{action}");
        }
        sink.intents.borrow_mut().clear();
        button_named(root, "Go here").unwrap().emit_clicked();
        assert!(
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::NavigateSession { entry_id, .. } if entry_id == "0"))
        );
        // The tree that comes back keeps the pick.
        let before = row("0");
        apply_tree("38");
        settle_until("the new tree is shown", || row("0") != before);
        assert!(row("0").is_selected());
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_activity_log_shows_history_and_streamed_text() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        app.controller.set_view(MainView::Activity);
        let id = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
        app.store.apply(StoreUpdate::ActivityPage {
            objective_id: id.clone(),
            items: vec![ActivityItem {
                item_id: ActivityItemId::new("item-1"),
                seq: 1,
                role: ActivityRole::Assistant,
                title: String::new(),
                text: "Reading retry.ts".into(),
                tool_name: None,
                is_error: false,
                truncated: false,
            }],
            has_more: false,
        });
        settle_until("the history is shown", || {
            shows(&app.activity.root, "Reading retry.ts")
        });
        app.store.apply(StoreUpdate::ActivityDelta {
            objective_id: id,
            item_id: ActivityItemId::new("item-1"),
            append_text: " and its tests".into(),
        });
        settle_until("the streamed text is shown", || {
            shows(&app.activity.root, "Reading retry.ts and its tests")
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_full_file_opens_at_its_top_and_keeps_its_place_when_reloaded() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let line_count = 400;
        let show = |path: &str| {
            let text = format!("{path}\n").repeat(line_count);
            app.store.apply(StoreUpdate::FilePage(FilePage {
                objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE),
                basis: Basis::Working,
                path: RepoPath::utf8(path),
                side: Side::New,
                artifact_digest: ArtifactDigest::new(path),
                total_bytes: text.len() as u64,
                offset: 0,
                length: text.len() as u64,
                encoding: FileEncoding::Utf8,
                text: Some(text),
                eof: true,
                version_label: String::new(),
            }));
            // Restoring a position is an idle handler, which runs after layout.
            settle(Duration::from_millis(300));
        };
        let position = app.workbench.viewer.view.vadjustment().unwrap();
        app.controller.set_viewer_mode(ViewerMode::FullFile);
        app.controller.select_file(&RepoPath::utf8("first.txt"));
        show("first.txt");
        settle_until("the first file is laid out", || position.upper() > 3000.0);
        position.set_value(2000.0);

        app.controller.reload_viewer();
        show("first.txt");
        let reloaded = position.value();
        app.controller.select_file(&RepoPath::utf8("second.txt"));
        show("second.txt");
        let opened = position.value();
        app.window.close();
        assert!(
            (reloaded - 2000.0).abs() < 1.0,
            "a reload keeps the place: {reloaded}"
        );
        assert!(opened < 1.0, "another file opens at its top: {opened}");
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_send_error_goes_when_the_message_or_the_objective_changes() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        app.controller.set_view(MainView::Activity);
        settle_until("the composer is shown", || laid_out(&app.activity.composer));
        let refused = || shows(&app.activity.root, "Type a message first");
        app.activity.send();
        assert!(refused());
        app.activity.composer.buffer().set_text("Hello");
        assert!(!refused(), "typing answers the error");

        app.activity.composer.buffer().set_text("");
        app.activity.send();
        assert!(refused());
        for id in [test_fixture::SECOND_OBJECTIVE, test_fixture::MAIN_OBJECTIVE] {
            app.controller.select_objective(&ObjectiveId::new(id));
        }
        settle_until("the composer is shown again", || {
            laid_out(&app.activity.composer)
        });
        assert!(!refused(), "the error belonged to the earlier selection");
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn search_results_open_only_for_a_search_and_say_when_no_workspace_is_open() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let entry = descendants(app.header.root.upcast_ref())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::SearchEntry>().ok())
            .unwrap();
        let results = descendants(app.header.root.upcast_ref())
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Popover>().ok())
            .find(|p| p.has_css_class("search-results"))
            .unwrap();
        entry.emit_by_name::<()>("activate", &[]);
        assert!(!results.is_visible(), "an empty query searches nothing");
        entry.set_text("retry");
        entry.emit_by_name::<()>("activate", &[]);
        assert!(results.is_visible());
        results.popdown();
        settle_until("the results close", || !results.is_visible());
        app.store.update(|s| {
            s.active_workspace = None;
            ((), Vec::new())
        });
        entry.emit_by_name::<()>("activate", &[]);
        settle_until("the search says why it cannot run", || {
            shows(&results, "No repository is open")
        });
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_search_box_returns_to_its_first_width_after_a_narrow_window() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let entry = descendants(app.header.root.upcast_ref())
            .into_iter()
            .find_map(|w| w.downcast::<gtk::SearchEntry>().ok())
            .expect("the search entry");
        let widths = || (entry.width_chars(), entry.max_width_chars());
        let first = widths();
        app.header.set_narrow(true);
        assert_ne!(widths(), first);
        app.header.set_narrow(false);
        assert_eq!(widths(), first);
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_check_error_goes_when_the_corrected_command_runs() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_inspector_tab(InspectorTab::Evidence);
        let root = app.inspector.root.upcast_ref::<gtk::Widget>();
        settle_until("the evidence is shown", || {
            button_named(root, "Run check").is_some()
        });
        let entry = widgets::find_named(
            root,
            &format!("{}evidence:command", widgets::FOCUS_KEY_PREFIX),
        )
        .and_downcast::<gtk::Entry>()
        .unwrap();
        entry.set_text("npm 'test");
        button_named(root, "Run check").unwrap().emit_clicked();
        settle_until("the unclosed quote is explained", || {
            shows(&app.inspector.root, "quote")
        });
        entry.set_text("npm test");
        button_named(root, "Run check").unwrap().emit_clicked();
        assert!(
            sink.intents
                .borrow()
                .iter()
                .any(|i| matches!(i, Intent::Verify { .. }))
        );
        assert!(!shows(&app.inspector.root, "quote"));
        assert_eq!(entry.tooltip_text(), None);
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn the_verification_commands_are_edited_beside_their_presets() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        app.controller.set_inspector_tab(InspectorTab::Evidence);
        let root = app.inspector.root.upcast_ref::<gtk::Widget>();
        const EDIT: &str = "Edit verification commands…";
        settle_until("the evidence is shown", || {
            button_named(root, EDIT).is_some()
        });
        assert!(!shows(root, "Not run for the current candidate"));
        let open = || {
            button_named(root, EDIT).unwrap().emit_clicked();
            let window = toplevel("Verification commands").expect("the dialog opens");
            settle_until("the dialog is laid out", || laid_out(&window));
            window
        };
        let entries = |window: &gtk::Window| -> Vec<gtk::Entry> {
            descendants(window.upcast_ref())
                .into_iter()
                .filter_map(|w| w.downcast().ok())
                .collect()
        };
        let texts = |window: &gtk::Window| -> Vec<String> {
            entries(window).iter().map(|e| e.text().into()).collect()
        };
        let window = open();
        assert_eq!(
            texts(&window),
            ["git diff --check", "npm test -- --runInBand"]
        );
        button_named(&window, "Remove").unwrap().emit_clicked();
        button_named(&window, "Add command").unwrap().emit_clicked();
        entries(&window)[1].set_text("cargo 'test");
        let save = button_named(&window, "Save commands").unwrap();
        save.emit_clicked();
        settle_until("the unclosed quote is explained", || {
            shows(&window, "Command 2: Unclosed single quote")
        });
        entries(&window)[1].set_text("cargo test");
        sink.intents.borrow_mut().clear();
        save.emit_clicked();
        let commands = vec![
            ["npm", "test", "--", "--runInBand"]
                .map(String::from)
                .to_vec(),
            ["cargo", "test"].map(String::from).to_vec(),
        ];
        assert_eq!(
            sink.intents.borrow().as_slice(),
            [Intent::SaveVerificationCommands {
                commands: commands.clone()
            }]
        );
        assert!(!save.is_sensitive(), "one save at a time");
        app.store.apply(StoreUpdate::VerificationCommandsRefused {
            commands: commands.clone(),
            refusal: Refusal {
                code: ReportCode::Rejected(ErrorCode::LimitReached),
                message: "Couldn't save verification commands.".into(),
                details: String::new(),
            },
        });
        settle_until("the refusal is shown in the dialog", || {
            shows(&window, "Couldn't save verification commands.")
        });
        assert_eq!(texts(&window), ["npm test -- --runInBand", "cargo test"]);
        save.emit_clicked();
        let mut settings = app.store.state().settings.clone();
        settings.verification_commands = commands.clone();
        app.store.apply_all(vec![
            StoreUpdate::Settings(settings),
            StoreUpdate::VerificationCommandsSaved(commands),
        ]);
        assert!(!window.is_visible());
        settle_until("the new command is listed as not run", || {
            shows(root, "Not run for the current candidate")
        });
        button_named(root, "cargo test")
            .expect("a preset")
            .emit_clicked();
        sink.intents.borrow_mut().clear();
        button_named(root, "Run check").unwrap().emit_clicked();
        assert!(matches!(
            sink.intents.borrow().as_slice(),
            [Intent::Verify { argv, .. }] if argv == &["cargo", "test"]
        ));

        let window = open();
        for _ in 0..2 {
            button_named(&window, "Remove").unwrap().emit_clicked();
        }
        settle_until("the emptied list says so", || {
            shows(&window, "No commands.")
        });
        window.close();
        assert!(toplevel("Verification commands").is_none());
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn an_extension_dialog_keeps_a_refused_answer_until_the_service_closes_it() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let objective_id = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
        let session = |update| app.store.apply(StoreUpdate::AgentSession(update));
        let open = || {
            session(AgentSessionUpdate::DialogOpened(UiDialog {
                objective_id: objective_id.clone(),
                ui_id: "u".into(),
                generation: 1,
                prompt: UiPrompt::Editor {
                    title: "Describe the change".into(),
                    prefill: "Retry safely".into(),
                },
            }));
        };
        open();
        let window = toplevel("Describe the change").expect("the dialog opens");
        settle_until("the dialog is laid out", || laid_out(&window));
        let answers = || {
            sink.intents
                .borrow()
                .iter()
                .filter_map(|i| match i {
                    Intent::RespondDialog { answer, .. } => Some(answer.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let sent = UiAnswer::Value("Retry safely".into());
        let answer = button_named(&window, "Answer").unwrap();
        answer.emit_clicked();
        answer.emit_clicked();
        assert_eq!(
            answers(),
            std::slice::from_ref(&sent),
            "one answer at a time"
        );
        let refuse = || {
            app.store.apply(StoreUpdate::Refused {
                objective_id: objective_id.clone(),
                surface: ActionSurface::Dialog,
                refusal: Refusal {
                    code: ReportCode::NotSent,
                    message: "Couldn't answer extension dialog.".into(),
                    details: String::new(),
                },
            });
        };
        refuse();
        settle_until("the refusal is shown in the dialog", || {
            shows(&window, "Couldn't answer extension dialog.")
        });
        answer.emit_clicked();
        assert_eq!(answers(), [sent.clone(), sent], "the answer can be resent");
        assert!(window.is_visible());
        session(AgentSessionUpdate::DialogClosed { ui_id: "u".into() });
        assert!(!window.is_visible());

        open();
        let window = toplevel("Describe the change").expect("the dialog opens again");
        window.close();
        assert_eq!(answers().last(), Some(&UiAnswer::Cancel));
        assert!(window.is_visible(), "a cancel waits for the service too");
        refuse();
        window.close();
        assert!(!window.is_visible(), "a refused reader can still leave");
        app.window.close();
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn a_paste_goes_to_the_terminal_it_started_in() {
    gtk::test_synced(|| {
        let (app, sink) = connected(1440, 900);
        let first = ObjectiveId::new(test_fixture::MAIN_OBJECTIVE);
        let second = ObjectiveId::new(test_fixture::SECOND_OBJECTIVE);
        for (id, terminal_id) in [(&first, "first"), (&second, "second")] {
            app.store.apply(StoreUpdate::TerminalOpened {
                objective_id: id.clone(),
                terminal_id: terminal_id.into(),
                mode: TerminalMode::ReadWrite,
                cols: 80,
                rows: 24,
            });
        }
        app.terminal.view.clipboard().set_text("ls");
        app.terminal.paste();
        app.controller.select_objective(&second);
        let inputs = || {
            sink.intents
                .borrow()
                .iter()
                .filter(|i| matches!(i, Intent::TerminalInput { .. }))
                .cloned()
                .collect::<Vec<_>>()
        };
        settle_until("the paste is sent", || !inputs().is_empty());
        app.window.close();
        assert_eq!(
            inputs(),
            [Intent::TerminalInput {
                objective_id: first,
                terminal_id: "first".into(),
                data: "ls".into(),
            }]
        );
    });
}

#[test]
#[ignore = "requires a graphical display"]
fn loading_more_of_a_file_keeps_the_selected_text() {
    gtk::test_synced(|| {
        let (app, _) = connected(1440, 900);
        let basis = Basis::Candidate {
            candidate_id: CandidateId::new("c"),
        };
        app.controller.select_basis(basis.clone());
        let page = |offset: u64, text: &str, eof| {
            app.store.apply(StoreUpdate::FilePage(FilePage {
                objective_id: ObjectiveId::new(test_fixture::MAIN_OBJECTIVE),
                basis: basis.clone(),
                path: RepoPath::utf8("a.txt"),
                side: Side::New,
                artifact_digest: ArtifactDigest::new("a"),
                total_bytes: 14,
                offset,
                length: text.len() as u64,
                encoding: FileEncoding::Utf8,
                text: Some(text.into()),
                eof,
                version_label: String::new(),
            }));
        };
        let viewer = &app.workbench.viewer;
        let buffer = viewer.view.buffer();
        let selected = || {
            let (start, end) = buffer.selection_bounds()?;
            Some(buffer.text(&start, &end, false).to_string())
        };
        app.controller.set_viewer_mode(ViewerMode::FullFile);
        app.controller.select_file(&RepoPath::utf8("a.txt"));
        page(0, "one\ntwo\n", false);
        settle_until("the first page is shown", || {
            button_named(&viewer.root, "Load more").is_some()
        });
        let (start, end) = (buffer.iter_at_offset(4), buffer.iter_at_offset(7));
        buffer.select_range(&end, &start);
        assert_eq!(selected().as_deref(), Some("two"));
        let reference = || {
            let state = app.store.state();
            state.selected_ui().and_then(|ui| ui.selection.clone())
        };
        let before = reference();
        assert!(matches!(&before, Some(Ok(r)) if r.selected_text == "two"));

        page(8, "three\n", true);
        settle_until("the whole file is shown", || {
            button_named(&viewer.root, "Load more").is_none()
        });
        assert_eq!(selected().as_deref(), Some("two"));
        assert_eq!(reference(), before);
        app.window.close();
    });
}
