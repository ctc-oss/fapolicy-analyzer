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
use std::path::PathBuf;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};

use super::document::{Document, Piece, Style};
use super::loader::{load, resolve_link, Page, Target};
use super::Source;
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

/// Inline media must request the *displayed* width because TextView lays
/// out anchored children at their natural size.
struct Media {
    widget: gtk::Widget,
    width: i32,
    height: i32,
}

fn fit(width: i32, height: i32, available: i32) -> (i32, i32) {
    let target = width.min(available.max(1));
    let scaled = i64::from(height) * i64::from(target) / i64::from(width);
    (target, (scaled as i32).max(1))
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
        pub(super) generation: Cell<u64>,
        pub(super) media: RefCell<Vec<Media>>,
        pub(super) resize_pending: Cell<bool>,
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

        let this = self.downgrade();
        text_scroll
            .hadjustment()
            .connect_page_size_notify(move |_| {
                let Some(window) = this.upgrade() else { return };
                // A new size request during GTK allocation invalidates its
                // pending scrollbar snapshot. Coalesce changes after layout.
                if !window.imp().resize_pending.replace(true) {
                    let weak = window.downgrade();
                    glib::idle_add_local_once(move || {
                        if let Some(window) = weak.upgrade() {
                            window.imp().resize_pending.set(false);
                            window.size_media(window.view().width());
                        }
                    });
                }
            });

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
        shortcuts.add_shortcut(action("<Control>w", Box::new(|w| w.close())));
        let find = find.downgrade();
        shortcuts.add_shortcut(action(
            "<Control>f",
            Box::new(move |window| {
                if let Some(find) = find.upgrade() {
                    find.set_active(true);
                    if let Some(entry) = window.imp().search.get() {
                        entry.grab_focus();
                        entry.select_region(0, -1);
                    }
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
        let imp = self.imp();
        let generation = imp.generation.get().wrapping_add(1);
        imp.generation.set(generation);
        let same = imp.shown.borrow().as_ref() == Some(&location.source);
        self.view().set_sensitive(same);
        if let Some(contents) = imp.contents.get() {
            contents.set_sensitive(same);
        }
        if same {
            self.scroll_to(location.anchor);
            return;
        }
        let this = self.downgrade();
        glib::spawn_future_local(async move {
            let source = location.source.clone();
            let page = gio::spawn_blocking(move || load(source)).await;
            let Some(this) = this.upgrade() else { return };
            let imp = this.imp();
            if imp.generation.get() != generation || !this.is_visible() {
                return;
            }
            let page = page.unwrap_or_else(|_| load(Source::Unavailable));
            imp.base.replace(page.base.clone());
            this.render(&page);
            imp.shown.replace(Some(location.source));
            this.view().set_sensitive(true);
            if let Some(contents) = imp.contents.get() {
                contents.set_sensitive(true);
            }
            this.scroll_to(location.anchor);
        });
    }

    fn scroll_to(&self, anchor: Option<String>) {
        let generation = self.imp().generation.get();
        let this = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(this) = this.upgrade() else { return };
            if generation != this.imp().generation.get() {
                return;
            }
            let view = this.view();
            let buffer = view.buffer();
            if let Some(id) = anchor.filter(|id| !id.is_empty()) {
                if let Some(mark) = buffer.mark(&format!("{ANCHOR_PREFIX}{id}")) {
                    view.scroll_to_mark(&mark, 0.0, true, 0.0, 0.0);
                    log::debug!("Help anchor {id}");
                } else {
                    log::debug!("Help anchor {id} not found");
                }
            } else {
                view.scroll_to_iter(&mut buffer.start_iter(), 0.0, true, 0.0, 0.0);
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
        entry.remove_css_class("error");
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
                log::debug!("Help match at character {}", start.offset());
                buffer.select_range(&start, &end);
                view.scroll_to_iter(&mut start, 0.1, false, 0.0, 0.0);
            }
            None => {
                buffer.place_cursor(&sel_start);
                entry.add_css_class("error");
                log::debug!("Help search has no match");
            }
        }
    }

    // ---- rendering ---------------------------------------------------------

    fn size_media(&self, width: i32) {
        let view = self.view();
        let available = if width > 0 {
            (width - view.left_margin() - view.right_margin() - 16).max(1)
        } else {
            MAX_IMAGE_WIDTH
        };
        for item in self.imp().media.borrow().iter() {
            let (w, h) = fit(item.width, item.height, available);
            item.widget.set_size_request(w, h);
        }
    }

    fn render(&self, page: &Page) {
        let doc = &page.document;
        let table = gtk::TextTagTable::new();
        let buffer = gtk::TextBuffer::new(Some(&table));
        add_base_tags(&table);
        let foreground = self.color();
        let link = if foreground.green() > 0.5 {
            "#99c1f1"
        } else {
            "#1a5fb4"
        };
        for (i, _) in doc.links.iter().enumerate() {
            table.add(
                &gtk::TextTag::builder()
                    .name(format!("{LINK_PREFIX}{i}"))
                    .foreground(link)
                    .underline(pango::Underline::Single)
                    .build(),
            );
        }
        let view = self.view();
        view.set_buffer(Some(&buffer));

        let mut media = Vec::new();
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
                Piece::Image { src, alt } => match page.images.get(src) {
                    Some(image) => {
                        let item = picture(image, alt);
                        let anchor = buffer.create_child_anchor(&mut end);
                        view.add_child_at_anchor(&item.widget, &anchor);
                        media.push(item);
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
                        .margin_top(6)
                        .margin_bottom(6)
                        .build();
                    let anchor = buffer.create_child_anchor(&mut end);
                    view.add_child_at_anchor(&separator, &anchor);
                    media.push(Media {
                        widget: separator.upcast(),
                        width: 1000,
                        height: 1,
                    });
                }
            }
        }
        self.imp().media.replace(media);
        self.size_media(view.width());
        self.imp().links.replace(doc.links.clone());
        self.render_contents(doc);
        log::debug!(
            "Help rendered {} headings, {} images, {} links",
            doc.headings.len(),
            page.images.len(),
            doc.links.len()
        );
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

/// Scale at draw time so resizing the window does not reload the document
/// or reset history. Accessibility clients can read the original alt text.
fn picture(image: &super::loader::Image, alt: &str) -> Media {
    let pixels = image.pixels();
    let (width, height) = (pixels.width(), pixels.height());
    let area = gtk::DrawingArea::builder()
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    area.update_property(&[gtk::accessible::Property::Label(alt)]);
    area.set_draw_func(move |_, cr, w, h| {
        cr.scale(
            f64::from(w) / f64::from(width),
            f64::from(h) / f64::from(height),
        );
        cr.set_source_pixbuf(&pixels, 0., 0.);
        let _ = cr.paint();
    });
    Media {
        widget: area.upcast(),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrink_large_images_when_the_document_pane_narrows() {
        assert_eq!(fit(1000, 750, 440), (440, 330));
        assert_eq!(fit(140, 60, 440), (140, 60));
        assert_eq!(fit(900, 1, 0), (1, 1));
    }

    #[test]
    fn links() {
        use std::path::Path;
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
