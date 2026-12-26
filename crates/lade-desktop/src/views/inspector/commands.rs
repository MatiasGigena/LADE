//! The dialog that edits the service's verification commands, opened beside their presets.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;

use crate::presentation::controller::{Controller, MAX_COMMANDS};
use crate::presentation::state::model::CommandsSave;
use crate::views::widgets::{self, Dialog, hbox, label, set_accessible_label, space, vbox};

struct Row {
    line: gtk::Box,
    number: gtk::Label,
    entry: gtk::Entry,
    remove: gtk::Button,
}

pub(super) struct CommandsDialog {
    shell: Dialog,
    controller: Rc<Controller>,
    list: gtk::Box,
    rows: RefCell<Vec<Row>>,
    empty: gtk::Label,
    add: gtk::Button,
    save: gtk::Button,
    width: i32,
    /// Whether the list just grew by a row that may be out of view.
    grown: Cell<bool>,
}

impl CommandsDialog {
    /// Presents the configured commands for editing. `on_closed` runs once the dialog is left.
    pub(super) fn open(
        opener: &impl IsA<gtk::Widget>,
        controller: &Rc<Controller>,
        on_closed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let shell = Dialog::new(opener, "Verification commands", 560);
        shell.body.append(&label(
            "Every repository shares these commands. Evidence offers them under Run check and lists \
             each one that hasn't run on the current candidate. LADE runs a command only when you \
             start it.",
            &["secondary"],
        ));
        let width = shell.window.default_width();
        let list = vbox(space::ITEM);
        shell.body.append(&list);
        let empty = label("No commands.", &["meta"]);
        list.append(&empty);
        let add = widgets::button("Add command", &[]);
        add.set_halign(gtk::Align::Start);
        shell.body.append(&add);
        shell.body.append(&label(
            "Commands run without a shell. Each program is looked up in /usr/bin and /bin.",
            &["meta"],
        ));
        shell.add_cancel();
        let save = shell.add_button("Save commands", &["primary"]);
        let dialog = Rc::new(Self {
            shell,
            controller: controller.clone(),
            list,
            rows: RefCell::new(Vec::new()),
            empty,
            add,
            save,
            width,
            grown: Cell::new(false),
        });
        let mut lines = controller.verification_command_lines();
        if lines.is_empty() {
            lines.push(String::new());
        }
        for line in &lines {
            dialog.append(line);
        }
        dialog.connect(on_closed);
        dialog.shell.present();
        dialog.focus(0);
        dialog
    }

    fn connect(self: &Rc<Self>, on_closed: impl Fn() + 'static) {
        let this = Rc::downgrade(self);
        self.add.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.grown.set(true);
                this.append("");
                this.fit();
                this.focus(this.rows.borrow().len() - 1);
            }
        });
        let this = Rc::downgrade(self);
        self.save.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.submit();
            }
        });
        if let Some(scroll) = self
            .list
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        {
            let this = Rc::downgrade(self);
            scroll
                .vadjustment()
                .connect_upper_notify(move |adjustment| {
                    if this.upgrade().is_some_and(|this| this.grown.replace(false)) {
                        let adjustment = adjustment.clone();
                        gtk::glib::idle_add_local_once(move || {
                            adjustment.set_value(adjustment.upper());
                        });
                    }
                });
        }
        let controller = self.controller.clone();
        self.shell.window.connect_close_request(move |_| {
            on_closed();
            controller.leave_verification_commands();
            gtk::glib::Propagation::Proceed
        });
    }

    fn append(self: &Rc<Self>, text: &str) {
        let line = hbox(space::ITEM);
        let number = label("", &["meta"]);
        number.set_width_chars(2);
        line.append(&number);
        let entry = gtk::Entry::builder()
            .text(text)
            .placeholder_text("Command, e.g. npm test")
            .hexpand(true)
            .build();
        entry.add_css_class("mono");
        line.append(&entry);
        let remove = widgets::button("Remove", &[]);
        line.append(&remove);
        let (this, removed) = (Rc::downgrade(self), entry.clone());
        remove.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.remove(&removed);
            }
        });
        self.list.append(&line);
        self.rows.borrow_mut().push(Row {
            line,
            number,
            entry,
            remove,
        });
        self.renumber();
    }

    fn remove(&self, entry: &gtk::Entry) {
        let Some(index) = self.rows.borrow().iter().position(|r| &r.entry == entry) else {
            return;
        };
        let row = self.rows.borrow_mut().remove(index);
        let left = self.rows.borrow().len();
        // The focus moves first: removing the focused row would drop it.
        if left == 0 {
            self.add.grab_focus();
        } else {
            self.focus(index.min(left - 1));
        }
        self.list.remove(&row.line);
        self.renumber();
        self.fit();
    }

    fn focus(&self, index: usize) {
        let entry = self.rows.borrow().get(index).map(|r| r.entry.clone());
        if let Some(entry) = entry {
            entry.grab_focus_without_selecting();
            entry.set_position(-1);
        }
    }

    fn renumber(&self) {
        let rows = self.rows.borrow();
        for (row, n) in rows.iter().zip(1..) {
            row.number.set_text(&format!("{n}"));
            set_accessible_label(&row.entry, &format!("Command {n}"));
            set_accessible_label(&row.remove, &format!("Remove command {n}"));
        }
        self.empty.set_visible(rows.is_empty());
        let full = rows.len() >= MAX_COMMANDS;
        self.add.set_sensitive(!full);
        self.add.set_tooltip_text(
            full.then(|| format!("At most {MAX_COMMANDS} commands"))
                .as_deref(),
        );
    }

    /// Resizes the window to its content, which GTK does by itself only when it first opens. The
    /// content scrolls once it reaches the height of the main window.
    fn fit(&self) {
        self.shell.window.set_default_size(self.width, -1);
    }

    fn submit(&self) {
        widgets::clear(&self.shell.error);
        self.shell.error.set_visible(false);
        let lines: Vec<String> = self
            .rows
            .borrow()
            .iter()
            .map(|r| r.entry.text().to_string())
            .collect();
        if let Err(message) = self.controller.save_verification_commands(&lines) {
            self.shell.show_error(&message);
            self.fit();
        }
    }

    /// Follows the save the dialog waits for: it closes once the service has the commands, and a
    /// refusal is shown above the unchanged text.
    pub(super) fn sync(&self, save: &CommandsSave) {
        let saving = matches!(save, CommandsSave::Saving(_));
        self.shell.body.set_sensitive(!saving);
        self.save.set_sensitive(!saving);
        match save {
            CommandsSave::Saved => self.shell.window.close(),
            CommandsSave::Refused(refusal) => {
                self.shell.show_error(&refusal.message);
                self.fit();
                self.save.grab_focus();
            }
            CommandsSave::Idle | CommandsSave::Saving(_) => {}
        }
    }
}
