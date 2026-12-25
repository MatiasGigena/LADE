//! The file viewer: a diff or a full file of the selected Change Set entry, with its version line
//! and the selection that feedback drafts anchor to.

use std::cell::{Cell, RefCell};
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::rc::Rc;

use gtk::glib;
use gtk4 as gtk;
use sourceview5::prelude::*;

use super::widgets::{
    self, MessageKind, hbox, inline_message, label, set_accessible_description,
    set_accessible_label, space, vbox,
};
use crate::presentation::controller::Controller;
use crate::presentation::state::model::{
    FileContent, FileDiff, FileEncoding, Load, PageError, Side,
};
use crate::presentation::state::store::{Change, ViewerContent, ViewerKey, ViewerMode};
use crate::presentation::text::format;
use crate::presentation::text::map::{self, TextPos, ViewLine, ViewLineKind};
use crate::presentation::text::syntax::{self, Highlight};

const CODE_SCHEME: &str = include_str!("../assets/code-scheme.xml");
const SELECTION_HINT: &str = "Select text to add feedback.";
const FILE_CHANGED: &str = "This file changed since it was opened. Refresh to load it again.";
const CODE_SCHEME_ID: &str = "lade-code";

fn code_scheme() -> Option<sourceview5::StyleScheme> {
    let dir = glib::user_runtime_dir().join("lade-desktop").join("styles");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .ok()?;
    let path = dir.join(format!("{CODE_SCHEME_ID}.xml"));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(CODE_SCHEME) {
        let staged = dir.join(format!("{CODE_SCHEME_ID}.xml.{}", std::process::id()));
        std::fs::write(&staged, CODE_SCHEME).ok()?;
        std::fs::rename(&staged, &path).ok()?;
    }
    let manager = sourceview5::StyleSchemeManager::new();
    manager.set_search_path(&[dir.to_str()?]);
    manager.scheme(CODE_SCHEME_ID)
}

pub struct Viewer {
    pub root: gtk::Box,
    controller: Rc<Controller>,
    path_label: gtk::Label,
    diff_toggle: gtk::ToggleButton,
    file_toggle: gtk::ToggleButton,
    pub add_feedback: gtk::Button,
    selection_label: gtk::Label,
    toolbar: gtk::Box,
    stack: gtk::Stack,
    pub view: sourceview5::View,
    buffer: sourceview5::Buffer,
    message: gtk::Box,
    footer: gtk::Box,
    old_numbers: sourceview5::GutterRendererText,
    new_numbers: sourceview5::GutterRendererText,
    signs: sourceview5::GutterRendererText,
    lines: Rc<RefCell<Vec<ViewLine>>>,
    /// What the text in the buffer was rendered from.
    shown: RefCell<Option<ViewerKey>>,
    updating: Rc<Cell<bool>>,
    on_add_feedback: RefCell<Option<Rc<dyn Fn()>>>,
    highlight: Cell<Highlight>,
}

fn number_renderer(
    lines: &Rc<RefCell<Vec<ViewLine>>>,
    side: Side,
) -> sourceview5::GutterRendererText {
    let renderer = sourceview5::GutterRendererText::new();
    renderer.add_css_class("gutter-number");
    renderer.set_xalign(1.0);
    renderer.set_xpad(6);
    let lines = lines.clone();
    renderer.connect_query_data(move |r, _, line| {
        let text = lines
            .borrow()
            .get(line as usize)
            .and_then(|l| l.number(side))
            .map(|n| n.to_string())
            .unwrap_or_default();
        r.set_text(&text);
    });
    renderer
}

const STYLE: &str = include_str!("../assets/style.css");

fn token(name: &str) -> &'static str {
    STYLE
        .lines()
        .find_map(|line| {
            line.strip_prefix("@define-color ")?
                .strip_prefix(name)?
                .strip_prefix(' ')?
                .strip_suffix(';')
        })
        .unwrap_or("black")
}

fn sign_renderer(lines: &Rc<RefCell<Vec<ViewLine>>>) -> sourceview5::GutterRendererText {
    let renderer = sourceview5::GutterRendererText::new();
    renderer.add_css_class("gutter-sign");
    renderer.set_xalign(0.5);
    renderer.set_xpad(4);
    let lines = lines.clone();
    let sign = |ink: &str, sign: &str| {
        format!(
            "<span foreground=\"{}\" weight=\"bold\">{sign}</span>",
            token(ink)
        )
    };
    let (add, del) = (sign("add_ink", "+"), sign("del_ink", "−"));
    renderer.connect_query_data(move |r, _, line| {
        let markup = match lines.borrow().get(line as usize).map(|l| l.kind) {
            Some(ViewLineKind::Add) => add.as_str(),
            Some(ViewLineKind::Del) => del.as_str(),
            _ => " ",
        };
        r.set_markup(markup);
    });
    renderer
}

/// The read-only code buffer, with the added, deleted and separator line tags.
fn code_buffer() -> sourceview5::Buffer {
    let buffer = sourceview5::Buffer::new(None);
    buffer.set_highlight_syntax(false);
    buffer.set_highlight_matching_brackets(false);
    buffer.set_style_scheme(code_scheme().as_ref());
    let table = buffer.tag_table();
    for (name, fill) in [("add", "add_fill"), ("del", "del_fill")] {
        table.add(
            &gtk::TextTag::builder()
                .name(name)
                .paragraph_background(token(fill))
                .build(),
        );
    }
    table.add(
        &gtk::TextTag::builder()
            .name("sep")
            .foreground(token("ink_metadata"))
            .build(),
    );
    buffer.connect_highlight_updated(|buffer, _, _| {
        let table = buffer.tag_table();
        if let Some(sep) = table.lookup("sep")
            && sep.priority() < table.size() - 1
        {
            sep.set_priority(table.size() - 1);
        }
    });
    buffer
}

/// The monospace, read-only view over `buffer`.
fn code_view(buffer: &sourceview5::Buffer) -> sourceview5::View {
    let view = sourceview5::View::with_buffer(buffer);
    view.set_editable(false);
    view.set_cursor_visible(true);
    view.set_monospace(true);
    view.set_show_line_numbers(false);
    view.set_highlight_current_line(false);
    view.set_tab_width(4);
    view.set_pixels_above_lines(3);
    view.set_pixels_below_lines(3);
    view.set_left_margin(8);
    view.set_wrap_mode(gtk::WrapMode::None);
    view.add_css_class("code-view");
    view
}

/// Where a byte range of the file on `side` is in the buffer that shows `lines`.
fn byte_range(
    buffer: &sourceview5::Buffer,
    lines: &[ViewLine],
    side: Side,
    (start, end): (u64, u64),
) -> Option<(gtk::TextIter, gtk::TextIter)> {
    let iter = |byte| {
        let pos = map::position_at(lines, side, byte)?;
        buffer.iter_at_line_offset(
            i32::try_from(pos.line).ok()?,
            i32::try_from(pos.char_offset).ok()?,
        )
    };
    Some((iter(start)?, iter(end)?))
}

impl Viewer {
    pub fn new(controller: &Rc<Controller>) -> Rc<Self> {
        let root = vbox(0);
        root.add_css_class("viewer");

        let toolbar = hbox(space::GROUP);
        toolbar.add_css_class("viewer-toolbar");
        let path_label = widgets::line_label(
            "",
            &["mono", "viewer-path"],
            gtk::pango::EllipsizeMode::Start,
        );
        path_label.set_hexpand(true);
        toolbar.append(&path_label);
        let modes = hbox(0);
        modes.add_css_class("segmented");
        let diff_toggle = gtk::ToggleButton::with_label("Diff");
        let file_toggle = gtk::ToggleButton::with_label("Full file");
        file_toggle.set_group(Some(&diff_toggle));
        diff_toggle.set_active(true);
        modes.append(&diff_toggle);
        modes.append(&file_toggle);
        set_accessible_label(&modes, "Viewer mode");
        toolbar.append(&modes);
        let add_feedback = widgets::button("Add feedback", &[]);
        add_feedback.set_sensitive(false);
        toolbar.append(&add_feedback);
        root.append(&toolbar);

        let buffer = code_buffer();
        let view = code_view(&buffer);
        let lines: Rc<RefCell<Vec<ViewLine>>> = Rc::new(RefCell::new(Vec::new()));
        let gutter = sourceview5::prelude::ViewExt::gutter(&view, gtk::TextWindowType::Left);
        let old_numbers = number_renderer(&lines, Side::Old);
        let new_numbers = number_renderer(&lines, Side::New);
        let signs = sign_renderer(&lines);
        gutter.insert(&old_numbers, 0);
        gutter.insert(&new_numbers, 1);
        gutter.insert(&signs, 2);
        let digits = GutterRendererTextExt::measure(&old_numbers, "00000").0;
        old_numbers.set_width_request(digits + 12);
        new_numbers.set_width_request(digits + 12);
        signs.set_width_request(GutterRendererTextExt::measure(&signs, "−").0 + 12);

        let scroll = gtk::ScrolledWindow::builder()
            .child(&view)
            .vexpand(true)
            .hexpand(true)
            .min_content_height(180)
            .overlay_scrolling(false)
            .build();
        scroll.add_css_class("code-scroll");
        let message = vbox(space::GROUP);
        message.add_css_class("viewer-message");
        message.set_valign(gtk::Align::Start);
        let stack = gtk::Stack::new();
        stack.add_named(&scroll, Some("text"));
        stack.add_named(&message, Some("message"));
        stack.set_vexpand(true);
        root.append(&stack);
        let selection_label = label("", &["meta", "selection-line"]);
        selection_label.set_wrap(false);
        selection_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        root.append(&selection_label);
        let footer = hbox(space::GROUP);
        footer.add_css_class("viewer-footer");
        root.append(&footer);

        let viewer = Rc::new(Self {
            root,
            controller: controller.clone(),
            path_label,
            diff_toggle,
            file_toggle,
            add_feedback,
            selection_label,
            toolbar,
            stack,
            view,
            buffer,
            message,
            footer,
            old_numbers,
            new_numbers,
            signs,
            lines,
            shown: RefCell::new(None),
            updating: Rc::new(Cell::new(false)),
            on_add_feedback: RefCell::new(None),
            highlight: Cell::new(Highlight::NoLanguage),
        });
        viewer.connect();
        viewer.render();
        viewer
    }

    pub fn set_on_add_feedback(&self, handler: Rc<dyn Fn()>) {
        *self.on_add_feedback.borrow_mut() = Some(handler);
    }

    fn connect(self: &Rc<Self>) {
        for (toggle, mode) in [
            (&self.diff_toggle, ViewerMode::Diff),
            (&self.file_toggle, ViewerMode::FullFile),
        ] {
            let this = Rc::downgrade(self);
            toggle.connect_toggled(move |t| {
                if let Some(this) = this.upgrade()
                    && t.is_active()
                    && !this.updating.get()
                {
                    this.controller.set_viewer_mode(mode);
                }
            });
        }
        let this = Rc::downgrade(self);
        self.add_feedback.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                let handler = this.on_add_feedback.borrow().clone();
                if let Some(handler) = handler {
                    handler();
                }
            }
        });
        let this = Rc::downgrade(self);
        self.buffer.connect_mark_set(move |buffer, _, mark| {
            let Some(this) = this.upgrade() else { return };
            if this.updating.get() {
                return;
            }
            if mark == &buffer.get_insert() || mark == &buffer.selection_bound() {
                this.selection_changed();
            }
        });
    }

    fn selection_changed(&self) {
        let mapped = self.buffer.selection_bounds().map(|(a, b)| {
            let pos = |i: &gtk::TextIter| {
                TextPos::new(
                    usize::try_from(i.line()).unwrap_or(0),
                    usize::try_from(i.line_offset()).unwrap_or(0),
                )
            };
            map::map_selection(&self.lines.borrow(), pos(&a), pos(&b))
        });
        self.controller.set_viewer_selection(mapped);
    }

    pub fn refresh(&self, changes: &[Change]) {
        if changes
            .iter()
            .any(|c| matches!(c, Change::Viewer | Change::Selection))
        {
            self.render();
        } else if changes.iter().any(|c| matches!(c, Change::Changes(_)))
            && self.open_file().is_none()
        {
            self.render_no_file();
        }
        if changes.iter().any(|c| {
            matches!(
                c,
                Change::ViewerSelection | Change::Viewer | Change::Selection | Change::Detail(_)
            )
        }) {
            self.render_selection();
        }
    }

    /// The file open in the viewer, if it belongs to the selected Objective.
    fn open_file(&self) -> Option<ViewerKey> {
        let state = self.controller.store.state();
        let key = state.viewer.key.as_ref()?;
        (Some(&key.objective_id) == state.ui.selected.as_ref()).then(|| key.clone())
    }

    fn show_message(&self, title: &str, body: &str) {
        widgets::clear(&self.message);
        self.message.set_valign(gtk::Align::Start);
        self.message
            .append(&widgets::heading(title, "empty-heading"));
        if !body.is_empty() {
            self.message.append(&label(body, &["secondary"]));
        }
        self.stack.set_visible_child_name("message");
    }

    fn set_lines(&self, lines: Vec<ViewLine>, key: &ViewerKey) {
        self.updating.set(true);
        let text = lines
            .iter()
            .map(|l| l.display.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let language = sourceview5::LanguageManager::default()
            .guess_language(Some(syntax::file_name(&key.path.display)), None);
        let highlight = Highlight::decide(language.is_some(), text.len(), lines.len());
        self.highlight.set(highlight);
        self.buffer.set_highlight_syntax(false);
        self.buffer.set_language(None);
        self.buffer.set_text(&text);
        if highlight == Highlight::On {
            self.buffer.set_language(language.as_ref());
            self.buffer.set_highlight_syntax(true);
        }
        for (index, line) in lines.iter().enumerate() {
            let tag = match line.kind {
                ViewLineKind::Add => "add",
                ViewLineKind::Del => "del",
                ViewLineKind::Separator => "sep",
                _ => continue,
            };
            // GTK addresses lines with i32; a line past that range has no iterator either.
            let Ok(index) = i32::try_from(index) else {
                break;
            };
            let Some(start) = self.buffer.iter_at_line(index) else {
                continue;
            };
            let end = self
                .buffer
                .iter_at_line(index + 1)
                .unwrap_or_else(|| self.buffer.end_iter());
            self.buffer.apply_tag_by_name(tag, &start, &end);
        }
        *self.lines.borrow_mut() = lines;
        *self.shown.borrow_mut() = Some(key.clone());
        self.buffer.place_cursor(&self.buffer.start_iter());
        let diff = key.mode == ViewerMode::Diff;
        self.old_numbers.set_visible(diff || key.side == Side::Old);
        self.new_numbers.set_visible(diff || key.side == Side::New);
        self.signs.set_visible(diff);
        self.view.queue_draw();
        self.updating.set(false);
        self.stack.set_visible_child_name("text");
    }

    fn render(&self) {
        widgets::clear(&self.footer);
        self.footer.set_visible(false);
        let key = self.open_file();
        let state = self.controller.store.state();
        let detail = state.selected_detail().cloned();
        let mode = state.selected_ui().map_or(ViewerMode::Diff, |u| u.mode);
        self.updating.set(true);
        match mode {
            ViewerMode::Diff => self.diff_toggle.set_active(true),
            ViewerMode::FullFile => self.file_toggle.set_active(true),
        }
        self.updating.set(false);
        let Some(key) = key else {
            drop(state);
            self.render_no_file();
            return;
        };
        self.toolbar.set_visible(true);
        self.path_label.set_text(&key.path.display);
        self.path_label.set_tooltip_text(Some(&key.path.display));
        let basis = format::basis_label(&key.basis, detail.as_ref());
        let content = state.viewer.content.clone();
        drop(state);
        let a11y = match key.mode {
            ViewerMode::Diff => format!(
                "Diff of {}, {basis}. Added and removed lines are marked + and − in the gutter.",
                key.path.display
            ),
            ViewerMode::FullFile => format!(
                "Full file {}, {basis}, {}",
                key.path.display,
                format::side_label(key.side)
            ),
        };
        set_accessible_label(&self.view, &a11y);
        match content {
            ViewerContent::Empty | ViewerContent::Loading => {
                self.show_message("Loading…", "");
            }
            ViewerContent::Failed(message) => self.render_failed(&message),
            ViewerContent::Diff(diff) => self.render_diff(&key, &diff),
            ViewerContent::File(content) => self.render_file(&key, &content),
        }
    }

    fn render_no_file(&self) {
        self.path_label.set_text("");
        self.root.set_sensitive(true);
        self.toolbar.set_visible(false);
        self.selection_label.set_visible(false);
        widgets::clear(&self.message);
        self.message.set_valign(gtk::Align::Fill);
        // Until the Change Set has loaded there is no file to choose.
        let state = self.controller.store.state();
        let selected = state.ui.selected.as_ref();
        if matches!(
            selected.and_then(|id| state.changes.get(id)),
            Some(Load::Loaded(_))
        ) {
            self.message.append(&widgets::empty_state(
                "Select a file to inspect",
                "",
                &[],
                None,
            ));
        }
        self.stack.set_visible_child_name("message");
    }

    fn render_failed(&self, message: &str) {
        widgets::clear(&self.message);
        self.message.set_valign(gtk::Align::Start);
        self.message
            .append(&inline_message(MessageKind::Error, message, None));
        self.stack.set_visible_child_name("message");
        let retry = widgets::button("Retry", &[]);
        let controller = self.controller.clone();
        retry.connect_clicked(move |_| controller.refresh_changes());
        self.message.append(&retry);
    }

    fn render_diff(&self, key: &ViewerKey, diff: &FileDiff) {
        if diff.binary {
            self.show_message(
                "Binary file — not shown as text",
                "LADE does not render binary content. Its retained identity is listed in Evidence; open it outside LADE if you need to inspect it.",
            );
            return;
        }
        if diff.hunks.is_empty() {
            self.show_message(
                "No textual changes",
                "Only the mode, type or name changed. Switch to Full file to read the content.",
            );
            return;
        }
        self.set_lines(map::diff_lines(diff), key);
        self.show_highlight_note();
        if diff.truncated {
            let note = inline_message(
                MessageKind::Warning,
                "The service truncated this diff. Open Full file to page through every byte.",
                None,
            );
            note.set_hexpand(true);
            self.footer.append(&note);
            self.footer.set_visible(true);
        }
    }

    fn render_file(&self, key: &ViewerKey, content: &FileContent) {
        if content.encoding == FileEncoding::Binary {
            self.show_message(
                &format!(
                    "Binary file — {} bytes, not shown as text",
                    content.total_bytes
                ),
                &content.version_label,
            );
            return;
        }
        let scroll = self
            .stack
            .child_by_name("text")
            .and_downcast::<gtk::ScrolledWindow>();
        // Only a reload or another page of the same file keeps the reader's place.
        let same_file = self.shown.borrow().as_ref() == Some(key);
        let position = scroll
            .as_ref()
            .filter(|_| same_file)
            .map_or(0.0, |s| s.vadjustment().value());
        self.set_lines(map::file_lines(content), key);
        self.restore_selection(content);
        if !content.eof {
            let shown = label(
                &format!(
                    "Showing {} of {}",
                    format::byte_size(content.loaded_bytes),
                    format::byte_size(content.total_bytes)
                ),
                &["meta"],
            );
            shown.set_hexpand(true);
            self.footer.append(&shown);
        }
        self.show_highlight_note();
        if let Some(error) = &content.next_page_error {
            let (kind, text) = match error {
                PageError::Failed(message) => (MessageKind::Error, message.as_str()),
                PageError::FileChanged => (MessageKind::Warning, FILE_CHANGED),
            };
            let error = inline_message(kind, text, None);
            error.set_hexpand(true);
            self.footer.append(&error);
        }
        if !content.eof {
            let changed = content.next_page_error == Some(PageError::FileChanged);
            let more = widgets::button(if changed { "Refresh" } else { "Load more" }, &[]);
            widgets::set_focus_key(&more, "viewer:load-more");
            let controller = self.controller.clone();
            more.connect_clicked(move |_| {
                if changed {
                    controller.refresh_changes();
                } else {
                    controller.load_more();
                }
            });
            self.footer.append(&more);
            self.footer.set_visible(true);
        }
        if let Some(scroll) = scroll {
            glib::idle_add_local_once(move || scroll.vadjustment().set_value(position));
        }
        self.schedule_reveal(key, content);
    }

    /// Highlights the stored selection again, which replacing the text removed.
    fn restore_selection(&self, content: &FileContent) {
        let state = self.controller.store.state();
        let Some(Ok(reference)) = state.selected_ui().and_then(|u| u.selection.as_ref()) else {
            return;
        };
        if reference.artifact_digest != content.artifact_digest {
            return;
        }
        let range = (reference.byte_start, reference.byte_end);
        if let Some((from, to)) =
            byte_range(&self.buffer, &self.lines.borrow(), content.side, range)
        {
            self.updating.set(true);
            self.buffer.select_range(&to, &from);
            self.updating.set(false);
        }
    }

    /// Selects and scrolls to the byte range the controller asked to reveal in this file, once
    /// the new lines are laid out.
    fn schedule_reveal(&self, key: &ViewerKey, content: &FileContent) {
        let Some(range) = self.controller.take_reveal(key, content.loaded_bytes) else {
            return;
        };
        let (view, buffer, lines) = (self.view.clone(), self.buffer.clone(), self.lines.clone());
        let side = content.side;
        glib::idle_add_local_once(move || {
            if let Some((from, to)) = byte_range(&buffer, &lines.borrow(), side, range) {
                buffer.select_range(&from, &to);
                view.scroll_to_mark(&buffer.get_insert(), 0.1, true, 0.0, 0.3);
            }
        });
    }

    fn show_highlight_note(&self) {
        if let Some(note) = self.highlight.get().note() {
            self.footer.append(&label(&note, &["meta"]));
            self.footer.set_visible(true);
        }
    }

    fn render_selection(&self) {
        let file_open = self.open_file().is_some();
        let state = self.controller.store.state();
        let detail = state.selected_detail();
        let has_session = detail.is_some_and(|d| d.session.is_some());
        let selection = state.selected_ui().and_then(|u| u.selection.clone());
        let (text, details, enabled) = match selection {
            None => (SELECTION_HINT.to_owned(), None, false),
            Some(Err(reason)) => (reason, None, false),
            Some(Ok(reference)) => (
                format!("Selection: {}", format::reference_label(&reference, detail)),
                Some(format::reference_details(&reference, detail)),
                has_session,
            ),
        };
        self.selection_label.set_text(&text);
        self.selection_label.set_visible(file_open);
        self.selection_label
            .set_tooltip_text(Some(details.as_deref().unwrap_or(&text)));
        self.add_feedback.set_sensitive(enabled);
        let reason = if enabled {
            "Add a feedback draft for the selected text".to_owned()
        } else if !has_session {
            "No Agent Session to address — start the agent first".to_owned()
        } else {
            text.clone()
        };
        self.add_feedback.set_tooltip_text(Some(&reason));
        set_accessible_description(&self.add_feedback, &reason);
    }
}

#[cfg(test)]
mod tests {
    use super::token;

    #[test]
    fn diff_colours_are_the_stylesheet_tokens() {
        for name in ["add_ink", "del_ink", "add_fill", "del_fill", "ink_metadata"] {
            let value = token(name);
            assert_ne!(value, "black", "{name} is a style.css token");
            assert!(
                gtk4::gdk::RGBA::parse(value).is_ok(),
                "{name} = {value} parses as a colour"
            );
        }
        assert_eq!(token("add_ink"), "#5BD08F");
        assert_eq!(token("missing_token"), "black");
    }
}
