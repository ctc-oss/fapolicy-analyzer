// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! The help viewer window (`HelpBrowser`): back / forward, a contents sidebar
//! built from the headings, find in page, and the document in a read-only text
//! view. Links within the guide are followed in place; web and mail links open in
//! the desktop's browser.

use std::cell::{Cell, OnceCell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};

use super::document::{parse, Document, Piece, Style};
use super::{Source, UNAVAILABLE_HTML};
use crate::i18n::tr;

/// Widest an image is shown, in pixels, when the view's width is not known yet.
const MAX_IMAGE_WIDTH: i32 = 640;
const LINK_PREFIX: &str = "link:";
const ANCHOR_PREFIX: &str = "anchor:";

/// A place in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Location {
    source: Source,
    anchor: Option<String>,
}

/// Where a link goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// `#id` in the current document.
    Anchor(String),
    /// Another local HTML document, maybe at an anchor.
    Document(PathBuf, Option<String>),
    /// Anything for the desktop to open (web, mail, other local files).
    External(String),
}

/// Resolve `href` against the directory of the current document.
pub fn resolve_link(href: &str, base: Option<&Path>) -> Option<Target> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    if let Some(anchor) = href.strip_prefix('#') {
        return Some(Target::Anchor(anchor.to_string()));
    }
    let (path, anchor) = match href.split_once('#') {
        Some((path, anchor)) => (path, Some(anchor.to_string())),
        None => (href, None),
    };
    let local = if let Some(file) = path.strip_prefix("file://") {
        PathBuf::from(file)
    } else if path.contains(':') {
        // http:, https:, mailto: ...
        return Some(Target::External(href.to_string()));
    } else {
        base?.join(path)
    };
    let is_html = local
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if is_html {
        Some(Target::Document(local, anchor))
    } else {
        Some(Target::External(
            gio::File::for_path(&local).uri().to_string(),
        ))
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct HelpWindow {
        pub(super) view: OnceCell<gtk::TextView>,
        pub(super) contents: OnceCell<gtk::ListBox>,
        pub(super) back: OnceCell<gtk::Button>,
        pub(super) forward: OnceCell<gtk::Button>,
        pub(super) search_bar: OnceCell<gtk::SearchBar>,
        pub(super) search: OnceCell<gtk::SearchEntry>,
        pub(super) history: RefCell<Vec<Location>>,
        pub(super) position: Cell<usize>,
        /// `href`s of the shown document, indexed by the `link:N` tags.
        pub(super) links: RefCell<Vec<String>>,
        /// Directory of the shown document, for relative links and images.
        pub(super) base: RefCell<Option<PathBuf>>,
        /// The document in the view, so anchors within it do not reload it.
        pub(super) shown: RefCell<Option<Source>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for HelpWindow {
        const NAME: &'static str = "FapolicyHelpWindow";
        type Type = super::HelpWindow;
        type ParentType = gtk::Window;
    }

    impl ObjectImpl for HelpWindow {}
    impl WidgetImpl for HelpWindow {}
    impl WindowImpl for HelpWindow {}
}

glib::wrapper! {
    pub struct HelpWindow(ObjectSubclass<imp::HelpWindow>)
        @extends gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
                    gtk::Root, gtk::ShortcutManager;
}

impl Default for HelpWindow {
    fn default() -> Self {
        HelpWindow::new()
    }
}

impl HelpWindow {
    pub fn new() -> HelpWindow {
        let window: HelpWindow = glib::Object::builder()
            .property("title", tr("Fapolicy Analyzer Help"))
            .property("default-width", 1000)
            .property("default-height", 720)
            .build();
        window.build();
        window
    }

    fn view(&self) -> &gtk::TextView {
        self.imp().view.get().expect("built in HelpWindow::new")
    }

    fn build(&self) {
        let imp = self.imp();

        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.set_tooltip_text(Some(&tr("Back")));
        let forward = gtk::Button::from_icon_name("go-next-symbolic");
        forward.set_tooltip_text(Some(&tr("Forward")));
        let find = gtk::ToggleButton::builder()
            .icon_name("edit-find-symbolic")
            .tooltip_text(tr("Find"))
            .build();
        let header = gtk::HeaderBar::new();
        header.pack_start(&back);
        header.pack_start(&forward);
        header.pack_end(&find);
        self.set_titlebar(Some(&header));

        let view = gtk::TextView::builder()
            .editable(false)
            .cursor_visible(false)
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(24)
            .right_margin(24)
            .top_margin(16)
            .bottom_margin(24)
            .pixels_below_lines(2)
            .build();
        let text_scroll = gtk::ScrolledWindow::builder()
            .child(&view)
            .hexpand(true)
            .vexpand(true)
            .build();

        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr("Find in page"))
            .width_chars(32)
            .build();
        let search_bar = gtk::SearchBar::builder().child(&search).build();
        search_bar.connect_entry(&search);
        search_bar.set_key_capture_widget(Some(self));
        find.bind_property("active", &search_bar, "search-mode-enabled")
            .bidirectional()
            .sync_create()
            .build();

        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&search_bar);
        right.append(&text_scroll);

        let contents = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["navigation-sidebar"])
            .build();
        let contents_scroll = gtk::ScrolledWindow::builder()
            .child(&contents)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(220)
            .build();

        let paned = gtk::Paned::builder()
            .orientation(gtk::Orientation::Horizontal)
            .start_child(&contents_scroll)
            .end_child(&right)
            .shrink_start_child(false)
            .resize_start_child(false)
            .position(250)
            .build();
        self.set_child(Some(&paned));

        let this = self.downgrade();
        back.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.go(-1);
            }
        });
        let this = self.downgrade();
        forward.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.go(1);
            }
        });
        let this = self.downgrade();
        contents.connect_row_activated(move |_, row| {
            if let Some(this) = this.upgrade() {
                // recorded in the history, so Back returns to where the reader was
                let anchor = row.widget_name().to_string();
                if let Some(location) = this.current() {
                    this.open(location.source, Some(anchor));
                }
            }
        });
        let this = self.downgrade();
        search.connect_search_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.find(true, true);
            }
        });
        let this = self.downgrade();
        search.connect_activate(move |_| {
            if let Some(this) = this.upgrade() {
                this.find(false, true);
            }
        });
        let this = self.downgrade();
        search.connect_next_match(move |_| {
            if let Some(this) = this.upgrade() {
                this.find(false, true);
            }
        });
        let this = self.downgrade();
        search.connect_previous_match(move |_| {
            if let Some(this) = this.upgrade() {
                this.find(false, false);
            }
        });

        self.add_link_handling(&view);
        self.add_shortcuts(&find);

        let _ = imp.view.set(view);
        let _ = imp.contents.set(contents);
        let _ = imp.back.set(back);
        let _ = imp.forward.set(forward);
        let _ = imp.search_bar.set(search_bar);
        let _ = imp.search.set(search);
        self.update_navigation();
    }

    fn add_shortcuts(&self, find: &gtk::ToggleButton) {
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        let action = |trigger: &str, run: Box<dyn Fn(&HelpWindow)>| {
            let this = self.downgrade();
            gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(trigger),
                Some(gtk::CallbackAction::new(move |_, _| {
                    if let Some(this) = this.upgrade() {
                        run(&this);
                    }
                    glib::Propagation::Stop
                })),
            )
        };
        shortcuts.add_shortcut(action("<Alt>Left", Box::new(|w| w.go(-1))));
        shortcuts.add_shortcut(action("<Alt>Right", Box::new(|w| w.go(1))));
        let find = find.downgrade();
        shortcuts.add_shortcut(action(
            "<Control>f",
            Box::new(move |_| {
                if let Some(find) = find.upgrade() {
                    find.set_active(true);
                }
            }),
        ));
        self.add_controller(shortcuts);
    }

    /// Clicks on links follow them; the pointer becomes a hand over them.
    fn add_link_handling(&self, view: &gtk::TextView) {
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_PRIMARY)
            .build();
        let this = self.downgrade();
        click.connect_released(move |gesture, _, x, y| {
            let Some(this) = this.upgrade() else {
                return;
            };
            let Some(view) = gesture.widget().and_downcast::<gtk::TextView>() else {
                return;
            };
            if view.buffer().has_selection() {
                return;
            }
            if let Some(href) = this.link_at(&view, x, y) {
                this.follow(&href);
            }
        });
        view.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        let this = self.downgrade();
        motion.connect_motion(move |controller, x, y| {
            let (Some(this), Some(view)) = (
                this.upgrade(),
                controller.widget().and_downcast::<gtk::TextView>(),
            ) else {
                return;
            };
            let over_link = this.link_at(&view, x, y).is_some();
            view.set_cursor_from_name(Some(if over_link { "pointer" } else { "text" }));
        });
        view.add_controller(motion);
    }

    fn link_at(&self, view: &gtk::TextView, x: f64, y: f64) -> Option<String> {
        // truncation to whole pixels is intended
        let (bx, by) =
            view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let iter = view.iter_at_location(bx, by)?;
        let index = iter.tags().iter().find_map(|tag| {
            tag.name().and_then(|n| {
                n.strip_prefix(LINK_PREFIX)
                    .and_then(|i| i.parse::<usize>().ok())
            })
        })?;
        self.imp().links.borrow().get(index).cloned()
    }

    // ---- navigation --------------------------------------------------------

    /// Show `source` (at `anchor`), adding it to the history.
    pub fn open(&self, source: Source, anchor: Option<String>) {
        let imp = self.imp();
        {
            let mut history = imp.history.borrow_mut();
            let keep = if history.is_empty() {
                0
            } else {
                imp.position.get() + 1
            };
            history.truncate(keep);
            history.push(Location { source, anchor });
            imp.position.set(history.len() - 1);
        }
        self.show_current();
    }

    fn go(&self, step: isize) {
        let imp = self.imp();
        let len = imp.history.borrow().len();
        let Some(next) = imp.position.get().checked_add_signed(step) else {
            return;
        };
        if next < len {
            imp.position.set(next);
            self.show_current();
        }
    }

    fn update_navigation(&self) {
        let imp = self.imp();
        let len = imp.history.borrow().len();
        let position = imp.position.get();
        if let Some(back) = imp.back.get() {
            back.set_sensitive(len > 0 && position > 0);
        }
        if let Some(forward) = imp.forward.get() {
            forward.set_sensitive(position + 1 < len);
        }
    }

    fn current(&self) -> Option<Location> {
        let imp = self.imp();
        imp.history.borrow().get(imp.position.get()).cloned()
    }

    fn show_current(&self) {
        self.update_navigation();
        let Some(location) = self.current() else {
            return;
        };
        let same_document = self.shown_source().as_ref() == Some(&location.source);
        if !same_document {
            let (html, base) = match &location.source {
                Source::File(path) => match fs::read_to_string(path) {
                    Ok(html) => (html, path.parent().map(Path::to_path_buf)),
                    Err(e) => {
                        log::warn!("cannot load {}: {e}", path.display());
                        (UNAVAILABLE_HTML.to_string(), None)
                    }
                },
                Source::Unavailable => (UNAVAILABLE_HTML.to_string(), None),
            };
            self.imp().base.replace(base);
            self.render(&parse(&html));
            self.imp().shown.replace(Some(location.source.clone()));
        }
        match location.anchor {
            Some(anchor) => self.scroll_to_anchor(&anchor),
            None => {
                let view = self.view().clone();
                glib::idle_add_local_once(move || {
                    let buffer = view.buffer();
                    view.scroll_to_iter(&mut buffer.start_iter(), 0.0, false, 0.0, 0.0);
                });
            }
        }
    }

    fn shown_source(&self) -> Option<Source> {
        self.imp().shown.borrow().clone()
    }

    fn scroll_to_anchor(&self, anchor: &str) {
        let view = self.view().clone();
        let name = format!("{ANCHOR_PREFIX}{anchor}");
        glib::idle_add_local_once(move || {
            if let Some(mark) = view.buffer().mark(&name) {
                view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
            } else {
                log::debug!("help anchor {name} not found");
            }
        });
    }

    fn follow(&self, href: &str) {
        let base = self.imp().base.borrow().clone();
        match resolve_link(href, base.as_deref()) {
            Some(Target::Anchor(anchor)) => {
                if let Some(location) = self.current() {
                    self.open(location.source, Some(anchor));
                }
            }
            Some(Target::Document(path, anchor)) => self.open(Source::File(path), anchor),
            Some(Target::External(uri)) => {
                let this = self.downgrade();
                gtk::UriLauncher::new(&uri).launch(
                    Some(self),
                    None::<&gio::Cancellable>,
                    move |result| {
                        if let Err(e) = result {
                            log::warn!("could not open {uri}: {e}");
                            // show the address so it can be copied elsewhere
                            if let Some(this) = this.upgrade() {
                                gtk::AlertDialog::builder()
                                    .modal(true)
                                    .message(tr("The link could not be opened"))
                                    .detail(&uri)
                                    .buttons([tr("OK")])
                                    .build()
                                    .show(Some(&this));
                            }
                        }
                    },
                );
            }
            None => {}
        }
    }

    // ---- find --------------------------------------------------------------

    /// Select the next (or previous) match of the search text, wrapping around.
    fn find(&self, from_start: bool, forward: bool) {
        let Some(entry) = self.imp().search.get() else {
            return;
        };
        let needle = entry.text().to_string();
        let view = self.view();
        let buffer = view.buffer();
        if needle.is_empty() {
            let start = buffer.start_iter();
            buffer.select_range(&start, &start);
            return;
        }
        let flags = gtk::TextSearchFlags::CASE_INSENSITIVE | gtk::TextSearchFlags::TEXT_ONLY;
        let (sel_start, sel_end) = buffer
            .selection_bounds()
            .unwrap_or_else(|| (buffer.start_iter(), buffer.start_iter()));
        let found = if forward {
            let from = if from_start {
                buffer.start_iter()
            } else {
                sel_end
            };
            from.forward_search(&needle, flags, None)
                .or_else(|| buffer.start_iter().forward_search(&needle, flags, None))
        } else {
            sel_start
                .backward_search(&needle, flags, None)
                .or_else(|| buffer.end_iter().backward_search(&needle, flags, None))
        };
        match found {
            Some((mut start, end)) => {
                entry.remove_css_class("error");
                buffer.select_range(&start, &end);
                view.scroll_to_iter(&mut start, 0.1, false, 0.0, 0.0);
            }
            None => entry.add_css_class("error"),
        }
    }

    // ---- rendering ---------------------------------------------------------

    fn render(&self, doc: &Document) {
        let table = gtk::TextTagTable::new();
        let buffer = gtk::TextBuffer::new(Some(&table));
        add_base_tags(&table);
        for (i, _) in doc.links.iter().enumerate() {
            table.add(
                &gtk::TextTag::builder()
                    .name(format!("{LINK_PREFIX}{i}"))
                    .foreground("#3584e4")
                    .underline(pango::Underline::Single)
                    .build(),
            );
        }
        let view = self.view();
        view.set_buffer(Some(&buffer));

        let base = self.imp().base.borrow().clone();
        // fit images and rules to the text width so nothing scrolls sideways
        let available = view.width() - view.left_margin() - view.right_margin() - 16;
        let max_width = if available > 200 {
            available.min(1000)
        } else {
            MAX_IMAGE_WIDTH
        };
        let rule_width = max_width;
        for piece in &doc.pieces {
            let mut end = buffer.end_iter();
            match piece {
                Piece::Text(text, style) => {
                    let names = tag_names(style);
                    let tags: Vec<gtk::TextTag> =
                        names.iter().filter_map(|n| table.lookup(n)).collect();
                    let refs: Vec<&gtk::TextTag> = tags.iter().collect();
                    buffer.insert_with_tags(&mut end, text, &refs);
                }
                Piece::Anchor(id) => {
                    let name = format!("{ANCHOR_PREFIX}{id}");
                    if buffer.mark(&name).is_none() {
                        buffer.create_mark(Some(&name), &end, true);
                    }
                }
                Piece::Image { src, alt } => match image(base.as_deref(), src, max_width) {
                    Some(picture) => {
                        let anchor = buffer.create_child_anchor(&mut end);
                        view.add_child_at_anchor(&picture, &anchor);
                    }
                    None => {
                        let italic = table.lookup("italic");
                        let text = format!("[{}]", if alt.is_empty() { src } else { alt });
                        match italic {
                            Some(tag) => buffer.insert_with_tags(&mut end, &text, &[&tag]),
                            None => buffer.insert(&mut end, &text),
                        }
                    }
                },
                Piece::Rule => {
                    let separator = gtk::Separator::builder()
                        .orientation(gtk::Orientation::Horizontal)
                        .width_request(rule_width)
                        .margin_top(6)
                        .margin_bottom(6)
                        .build();
                    let anchor = buffer.create_child_anchor(&mut end);
                    view.add_child_at_anchor(&separator, &anchor);
                }
            }
        }
        self.imp().links.replace(doc.links.clone());
        self.render_contents(doc);
    }

    fn render_contents(&self, doc: &Document) {
        let Some(contents) = self.imp().contents.get() else {
            return;
        };
        contents.remove_all();
        for heading in doc.headings.iter().filter(|h| h.level <= 3) {
            let label = gtk::Label::builder()
                .label(&heading.text)
                .xalign(0.0)
                .wrap(true)
                .margin_start(6 + 14 * i32::from(heading.level.saturating_sub(1)))
                .margin_top(2)
                .margin_bottom(2)
                .build();
            if heading.level == 1 {
                label.add_css_class("heading");
            }
            let row = gtk::ListBoxRow::builder()
                .child(&label)
                .name(&heading.anchor)
                .build();
            contents.append(&row);
        }
    }
}

/// Tags for a text style (all defined by `add_base_tags`).
fn tag_names(style: &Style) -> Vec<String> {
    let mut names = Vec::new();
    if style.heading > 0 {
        names.push(format!("h{}", style.heading.min(6)));
    }
    if style.bold {
        names.push("bold".into());
    }
    if style.italic {
        names.push("italic".into());
    }
    if style.pre {
        names.push("pre".into());
    } else if style.code {
        names.push("code".into());
    }
    if style.quote {
        names.push("quote".into());
    }
    if style.indent > 0 {
        names.push(format!("indent{}", style.indent.min(6)));
    }
    if let Some(link) = style.link {
        names.push(format!("{LINK_PREFIX}{link}"));
    }
    names
}

fn add_base_tags(table: &gtk::TextTagTable) {
    const BOLD: i32 = 700;
    let faint = "rgba(127,127,127,0.18)";
    let scales = [1.8, 1.5, 1.25, 1.1, 1.0, 1.0];
    for (i, scale) in scales.into_iter().enumerate() {
        table.add(
            &gtk::TextTag::builder()
                .name(format!("h{}", i + 1))
                .scale(scale)
                .weight(BOLD)
                .pixels_above_lines(if i < 2 { 14 } else { 8 })
                .pixels_below_lines(4)
                .build(),
        );
    }
    table.add(&gtk::TextTag::builder().name("bold").weight(BOLD).build());
    table.add(
        &gtk::TextTag::builder()
            .name("italic")
            .style(pango::Style::Italic)
            .build(),
    );
    table.add(
        &gtk::TextTag::builder()
            .name("code")
            .family("monospace")
            .background(faint)
            .build(),
    );
    table.add(
        &gtk::TextTag::builder()
            .name("pre")
            .family("monospace")
            .paragraph_background(faint)
            .left_margin(40)
            .wrap_mode(gtk::WrapMode::Char)
            .build(),
    );
    table.add(
        &gtk::TextTag::builder()
            .name("quote")
            .style(pango::Style::Italic)
            .left_margin(48)
            .build(),
    );
    for depth in 1..=6 {
        table.add(
            &gtk::TextTag::builder()
                .name(format!("indent{depth}"))
                .left_margin(24 + 22 * depth)
                .indent(-14)
                .build(),
        );
    }
}

/// A picture for a local image, scaled down to `max_width`. The pixels are
/// scaled (not just the widget) because a text view lays child widgets out at
/// their natural size, which for a picture is the image's own size.
fn image(base: Option<&Path>, src: &str, max_width: i32) -> Option<gtk::Picture> {
    use gtk::gdk_pixbuf::Pixbuf;

    if src.contains("://") {
        // remote images are not fetched
        return None;
    }
    let path = base?.join(src);
    let (_, width, _) = Pixbuf::file_info(&path)?;
    let pixbuf = if width > max_width {
        Pixbuf::from_file_at_scale(&path, max_width, -1, true)
    } else {
        Pixbuf::from_file(&path)
    }
    .map_err(|e| log::debug!("help image {}: {e}", path.display()))
    .ok()?;
    let picture = gtk::Picture::for_paintable(&gdk::Texture::for_pixbuf(&pixbuf));
    picture.set_can_shrink(false);
    Some(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let base = Path::new("/usr/share/help/C/fapolicy-analyzer");
        assert_eq!(
            resolve_link("#usage", Some(base)),
            Some(Target::Anchor("usage".into()))
        );
        assert_eq!(
            resolve_link("Other.html#x", Some(base)),
            Some(Target::Document(base.join("Other.html"), Some("x".into())))
        );
        assert_eq!(
            resolve_link("https://example.com/a#b", Some(base)),
            Some(Target::External("https://example.com/a#b".into()))
        );
        assert_eq!(
            resolve_link("media/a.png", Some(base)),
            Some(Target::External(
                "file:///usr/share/help/C/fapolicy-analyzer/media/a.png".into()
            ))
        );
        assert_eq!(resolve_link("relative.html", None), None);
        assert_eq!(resolve_link("  ", Some(base)), None);
    }

    #[test]
    fn style_tags() {
        let style = Style {
            heading: 2,
            code: true,
            pre: true,
            indent: 9,
            link: Some(3),
            ..Style::default()
        };
        assert_eq!(tag_names(&style), vec!["h2", "pre", "indent6", "link:3"]);
    }
}
