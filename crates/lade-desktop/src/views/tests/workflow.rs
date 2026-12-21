//! The first-release workflow through the real window, transport and service: open a repository,
//! define an Objective, start the agent, instruct it, freeze, check, approve, integrate and clean
//! up. Every step goes through the widgets a person uses, found by their label rather than by
//! screen position, and waits on what the service and Git report rather than on time.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::capture::shoot;
use super::{button_named, descendants, settle_within, shows};
use crate::Transport;
use crate::presentation::state::model::{ConnectionState, Lifecycle};
use crate::presentation::state::store::{InspectorTab, MainView, PresentationState};
use crate::transport::connection::Config;
use crate::transport::tests::{TempDir, fixture_repo, laded, private_dir, serve};
use crate::views::*;

/// How long the service and the scripted agent may take for one step.
const SERVICE: Duration = Duration::from_secs(60);

fn live_app(runtime: &Path, repo: &Path) -> (Rc<App>, Rc<Transport>) {
    load_css();
    let application = gtk::Application::builder()
        .application_id(format!(
            "dev.lade.Desktop.Workflow{}",
            glib::uuid_string_random().replace('-', "")
        ))
        .flags(gtk::gio::ApplicationFlags::NON_UNIQUE)
        .build();
    application
        .register(None::<&gtk::gio::Cancellable>)
        .unwrap();
    // As `main` wires the window, with the service already running.
    let store = Store::new(PresentationState::new(ConnectionState::Connecting));
    let updates = crate::transport::bridge::connect(&store, 1024);
    let transport = Rc::new(Transport::new());
    let app = App::new(
        &application,
        store,
        transport.clone(),
        Environment::default(),
    );
    transport
        .start(
            Config {
                runtime_dir: runtime.to_path_buf(),
                spawn: None,
                open: Some(repo.to_path_buf()),
            },
            updates,
        )
        .unwrap();
    app.load_initial();
    app.window.set_default_size(1440, 900);
    app.present();
    (app, transport)
}

/// Every mapped window: the main window and any dialog it opened.
fn windows() -> Vec<gtk::Window> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .filter(gtk::prelude::WidgetExt::is_mapped)
        .collect()
}

/// Waits for an enabled button labelled `label` in any window, then clicks it.
fn click(label: &str) {
    let mut found = None;
    settle_within(&format!("an enabled “{label}” button"), SERVICE, || {
        found = windows()
            .iter()
            .find_map(|w| button_named(w, label).filter(gtk::prelude::WidgetExt::is_sensitive));
        found.is_some()
    });
    found.expect("found above").emit_clicked();
}

/// Waits until some window shows `text`.
fn wait_shown(text: &str) {
    settle_within(&format!("“{text}” is shown"), SERVICE, || {
        windows().iter().any(|w| shows(w, text))
    });
}

fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    settle_within(what, SERVICE, &mut condition);
}

fn type_into(view: &gtk::TextView, text: &str) {
    view.buffer().set_text(text);
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn worktree(state: &Path) -> Option<PathBuf> {
    fs::read_dir(state.join("worktrees"))
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| p.is_dir())
}

fn worktree_file_is(state: &Path, text: &str) -> bool {
    worktree(state)
        .is_some_and(|d| fs::read_to_string(d.join("hello.txt")).is_ok_and(|t| t == text))
}

/// Saves a screenshot of the main window when `LADE_CAPTURE_DIR` is set.
fn evidence(app: &App, name: &str) {
    if let Some(dir) = std::env::var_os("LADE_CAPTURE_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).unwrap();
        shoot(
            app.window.upcast_ref::<gtk::Window>(),
            &dir,
            &format!("workflow-{name}"),
        );
    }
}

/// Where the workflow runs: the service's state directory and the repository it works on.
struct Places {
    state: PathBuf,
    repo: PathBuf,
}

/// Waits until the service reports the selected Objective in `lifecycle`.
fn wait_lifecycle(app: &App, lifecycle: Lifecycle) {
    wait_for(&format!("the service reports {lifecycle:?}"), || {
        app.store
            .state()
            .selected_detail()
            .is_some_and(|d| d.summary.lifecycle == lifecycle)
    });
}

fn define_objective(app: &App) {
    dialogs::new_objective(&app.window, &app.controller);
    let form = || {
        windows()
            .into_iter()
            .find(|w| w.title().as_deref() == Some("New Objective"))
    };
    wait_for("the Objective form opens", || form().is_some());
    let fields = descendants(form().expect("Objective form").upcast_ref());
    fields
        .iter()
        .find_map(|w| w.clone().downcast::<gtk::Entry>().ok())
        .expect("title field")
        .set_text("Greeting file");
    let outcome = fields
        .iter()
        .find_map(|w| w.clone().downcast::<gtk::TextView>().ok())
        .expect("outcome field");
    type_into(&outcome, "hello.txt says hi");
    click("Create Objective");
    wait_for("the Objective is selected", || {
        app.store.state().selected_detail().is_some()
    });
}

fn instruct_agent(app: &App, places: &Places) {
    app.controller.set_view(MainView::Activity);
    click("Start agent");
    wait_for("the agent is ready for a message", || {
        app.activity.composer.is_mapped() && button_named(&app.window, "Send").is_some()
    });
    type_into(&app.activity.composer, "lade-fixture: write hello.txt hi");
    click("Send");
    wait_for("the agent writes hello.txt in the worktree", || {
        worktree_file_is(&places.state, "hi")
    });
    assert!(
        !places.repo.join("hello.txt").exists(),
        "the shared checkout was written"
    );
}

fn freeze_and_check(app: &App, places: &Places) {
    app.controller.set_view(MainView::Workbench);
    app.controller.set_inspector_tab(InspectorTab::Overview);
    click("Freeze for review");
    wait_lifecycle(app, Lifecycle::Frozen);
    assert!(
        git(
            &places.repo,
            &["for-each-ref", "--format=%(subject)", "refs/heads/lade/"],
        )
        .contains("LADE candidate"),
        "a candidate commit on the Objective branch"
    );
    let tree = worktree(&places.state).expect("worktree");
    assert_eq!(
        git(&tree, &["status", "--porcelain"]),
        "",
        "worktree clean once the service reports the freeze"
    );
    evidence(app, "04-frozen");

    app.controller.set_inspector_tab(InspectorTab::Evidence);
    let mut command = None;
    wait_for("the check command field", || {
        command = descendants(app.window.upcast_ref())
            .into_iter()
            .filter(gtk::Widget::is_mapped)
            .filter_map(|w| w.downcast::<gtk::Entry>().ok())
            .find(|e| {
                e.placeholder_text()
                    .is_some_and(|p| p.starts_with("Command, e.g."))
            });
        command.is_some()
    });
    command
        .expect("found above")
        .set_text("sh -c \"test -f hello.txt\"");
    click("Run check");
    wait_shown("Passed");
}

fn approve_and_integrate(app: &App, places: &Places, base: &str) {
    let repo = &places.repo;
    app.controller.set_inspector_tab(InspectorTab::Overview);
    click("Approve Candidate 1");
    click("Integrate into main");
    click("Integrate");
    wait_lifecycle(app, Lifecycle::Integrated);
    assert!(
        git(repo, &["log", "-1", "--format=%s", "main"]).contains("Greeting file"),
        "the squash commit is on main"
    );
    assert_eq!(git(repo, &["rev-parse", "main^"]), base, "one commit ahead");
    assert_eq!(
        git(repo, &["diff", "--name-only", base, "main"]),
        "hello.txt"
    );
    assert_eq!(fs::read_to_string(repo.join("hello.txt")).unwrap(), "hi");
    assert_eq!(
        git(repo, &["status", "--porcelain"]),
        "",
        "main checkout clean"
    );
}

fn clean_up(places: &Places) {
    click("Clean up branch and worktree");
    click("Clean up");
    wait_for("the branch and worktree are removed", || {
        worktree(&places.state).is_none()
            && git(&places.repo, &["branch", "--list", "lade/*"]).is_empty()
    });
    assert!(
        git(
            &places.repo,
            &["for-each-ref", "--format=%(refname)", "refs/lade/retain/"],
        )
        .contains("candidate-"),
        "candidate retention refs kept"
    );
}

#[test]
#[ignore = "requires a graphical display and a built laded"]
fn first_release_workflow_through_the_window_and_the_service() {
    let Some(laded) = laded() else { return };
    let tmp = TempDir::new("workflow");
    let runtime = tmp.0.join("run");
    private_dir(&runtime);
    let places = Places {
        state: tmp.0.join("state"),
        repo: fixture_repo(&tmp.0.join("repo")),
    };
    let base = git(&places.repo, &["rev-parse", "main"]);
    let _service = serve(&laded, &places.state, &runtime);
    gtk::test_synced(move || {
        let (app, _transport) = live_app(&runtime, &places.repo);
        wait_for("the workspace opens", || {
            app.store.state().active_workspace().is_some()
        });
        evidence(&app, "01-workspace-open");
        define_objective(&app);
        evidence(&app, "02-objective-defined");
        instruct_agent(&app, &places);
        evidence(&app, "03-agent-wrote");
        freeze_and_check(&app, &places);
        evidence(&app, "05-check-passed");
        approve_and_integrate(&app, &places, &base);
        evidence(&app, "06-integrated");
        clean_up(&places);
        evidence(&app, "07-cleaned-up");
        app.window.close();
    });
}
