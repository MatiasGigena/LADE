//! A second launch reaches the window that is already running, over a private session bus.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use gtk4::gio;

const PATIENCE: Duration = Duration::from_secs(20);

/// The running window, killed when the test ends either way.
struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "requires a graphical display"]
fn a_second_launch_opens_its_repository_in_the_running_window() {
    // Starting the private bus unsets DISPLAY in this process.
    let display = std::env::var_os("DISPLAY").expect("a display");
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.up();
    let address = bus.bus_address().expect("a private session bus");
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("single-instance");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let trace = dir.join("trace");
    let launch = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lade-desktop"));
        command
            .args(["--no-spawn", "--runtime-dir"])
            .arg(dir.join("run"))
            .args(args)
            .env("DBUS_SESSION_BUS_ADDRESS", &address)
            .env("DISPLAY", &display)
            .env("XDG_RUNTIME_DIR", &dir)
            .env("XDG_CONFIG_HOME", &dir)
            .env("GTK_A11Y", "none");
        command
    };
    let _window = Window(
        launch(&[])
            .env("LADE_DESKTOP_TRACE", &trace)
            .spawn()
            .unwrap(),
    );
    wait_until("the window is painted", || {
        std::fs::read_to_string(&trace).is_ok_and(|t| t.contains("paint"))
    });
    let second = launch(&["--open", "/some/repository"]).status().unwrap();
    assert!(second.success());
    wait_until("the running window opens the repository", || {
        std::fs::read_to_string(&trace).is_ok_and(|t| t.contains("intent Open workspace"))
    });
}
