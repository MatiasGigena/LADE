//! Desktop notifications through GIO, and the action that opens the Objective one names.

use gtk::gio;
use gtk::prelude::*;
use gtk4 as gtk;

use crate::presentation::state::attention::{AttentionRequest, Notifier};

pub const OPEN_OBJECTIVE_ACTION: &str = "open-objective";
const FREEDESKTOP_SERVICE: &str = "org.freedesktop.Notifications";
const GTK_SERVICE: &str = "org.gtk.Notifications";

pub struct DesktopNotifier {
    app: gtk::Application,
}

impl DesktopNotifier {
    pub fn new(app: &gtk::Application) -> Self {
        Self { app: app.clone() }
    }
}

/// Whether a notification service is running, or is one the bus starts on the first notification.
fn service_available(bus: &gio::DBusConnection) -> Result<(), String> {
    let lists = |method: &str, names: &[&str]| {
        bus.call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            method,
            None,
            Some(&<(Vec<String>,)>::static_variant_type()),
            gio::DBusCallFlags::NONE,
            500,
            None::<&gio::Cancellable>,
        )
        .ok()
        .and_then(|reply| reply.get::<(Vec<String>,)>())
        .is_some_and(|(listed,)| listed.iter().any(|n| names.contains(&n.as_str())))
    };
    // GIO uses the GTK service only while it runs, and starts the freedesktop one.
    if lists("ListNames", &[FREEDESKTOP_SERVICE, GTK_SERVICE])
        || lists("ListActivatableNames", &[FREEDESKTOP_SERVICE])
    {
        Ok(())
    } else {
        Err("no notification service is running".to_owned())
    }
}

impl Notifier for DesktopNotifier {
    fn notify(&self, request: &AttentionRequest) -> Result<(), String> {
        let bus = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>)
            .map_err(|_| "no desktop session bus".to_owned())?;
        service_available(&bus)?;
        if !self.app.is_registered() {
            return Err("the application is not registered on the session bus".to_owned());
        }
        let notification = gio::Notification::new(&request.title);
        notification.set_body(Some(&request.body));
        notification.set_priority(gio::NotificationPriority::Normal);
        notification.set_default_action_and_target_value(
            &format!("app.{OPEN_OBJECTIVE_ACTION}"),
            Some(&request.objective_id.as_str().to_variant()),
        );
        self.app.send_notification(
            Some(&format!("objective-{}", request.objective_id.as_str())),
            &notification,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;

    /// A private session bus, killed when the test ends either way.
    struct Bus(Child, String);

    impl Bus {
        fn start(service_dir: &std::path::Path) -> Self {
            let config = service_dir.join("bus.conf");
            std::fs::write(
                &config,
                format!(
                    "<busconfig><type>session</type><listen>unix:tmpdir=/tmp</listen>\
                     <servicedir>{}</servicedir><policy context=\"default\">\
                     <allow send_destination=\"*\" eavesdrop=\"true\"/>\
                     <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                    service_dir.display()
                ),
            )
            .unwrap();
            let mut daemon = Command::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("dbus-daemon");
            let mut address = String::new();
            BufReader::new(daemon.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            Self(daemon, address.trim().to_owned())
        }

        fn connect(&self) -> gio::DBusConnection {
            gio::DBusConnection::for_address_sync(
                &self.1,
                gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                    | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                None,
                None::<&gio::Cancellable>,
            )
            .unwrap()
        }
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    #[ignore = "requires a D-Bus daemon"]
    fn a_notification_service_counts_once_it_runs_or_can_be_started() {
        let dir = std::env::temp_dir().join(format!("lade-bus-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bus = Bus::start(&dir);
        let connection = bus.connect();
        assert!(service_available(&connection).is_err());
        let owner = bus.connect();
        owner
            .call_sync(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                "org.freedesktop.DBus",
                "RequestName",
                Some(&(GTK_SERVICE, 0_u32).to_variant()),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                None::<&gio::Cancellable>,
            )
            .unwrap();
        assert_eq!(service_available(&connection), Ok(()));

        std::fs::write(
            dir.join("notifications.service"),
            format!("[D-BUS Service]\nName={FREEDESKTOP_SERVICE}\nExec=/bin/false\n"),
        )
        .unwrap();
        let bus = Bus::start(&dir);
        assert_eq!(service_available(&bus.connect()), Ok(()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
