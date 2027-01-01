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

//! The four searchable lists of the policy analysis page, replacing
//! `searchable_list.py`, `acl_list.py`, `subject_list.py` and `object_list.py`.
//!
//! Users and groups are a single-selection ListView; subjects and objects a
//! multi-selection ColumnView with the trust / access columns. Rows are replaced
//! as a whole by the page, which passes the keys to keep selected, so the
//! selection survives a refresh the way the Python `__populate_list` reselected
//! rows. Only selections made by the user are reported back.

use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use crate::analysis::records::text;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib, graphene};

use crate::analysis::markup::{object_look, subject_look, RowLook};
use crate::analysis::{Acl, ObjectRow, SubjectRow};
use crate::i18n::tr;

/// Which list this is; decides columns, selection mode and count label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListKind {
    Users,
    Groups,
    Subjects,
    Objects,
}

impl ListKind {
    fn is_acl(self) -> bool {
        matches!(self, ListKind::Users | ListKind::Groups)
    }

    /// "1 user", "3 files"
    fn count_text(self, count: usize) -> String {
        let (one, many) = match self {
            ListKind::Users => ("user", "users"),
            ListKind::Groups => ("group", "groups"),
            ListKind::Subjects | ListKind::Objects => ("file", "files"),
        };
        format!("{count} {}", tr(if count == 1 { one } else { many }))
    }
}

/// One row of any of the lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowData {
    Acl(Acl),
    Subject(SubjectRow, RowLook),
    Object(ObjectRow, RowLook),
}

impl RowData {
    pub fn subject(row: SubjectRow) -> RowData {
        let look = subject_look(&row);
        RowData::Subject(row, look)
    }

    pub fn object(row: ObjectRow) -> RowData {
        let look = object_look(&row);
        RowData::Object(row, look)
    }

    /// Identity for keeping the selection across reloads.
    pub fn key(&self) -> String {
        match self {
            RowData::Acl(acl) => acl.id.to_string(),
            RowData::Subject(row, _) => row.file.clone(),
            RowData::Object(row, _) => format!("{} {}", row.observation, row.file),
        }
    }

    /// Text the search entry matches (name or path).
    fn search_text(&self) -> &str {
        match self {
            RowData::Acl(acl) => &acl.name,
            RowData::Subject(row, _) => &row.file,
            RowData::Object(row, _) => &row.file,
        }
    }

    fn look(&self) -> Option<&RowLook> {
        match self {
            RowData::Acl(_) => None,
            RowData::Subject(_, look) | RowData::Object(_, look) => Some(look),
        }
    }

    pub fn acl(&self) -> Option<&Acl> {
        match self {
            RowData::Acl(acl) => Some(acl),
            _ => None,
        }
    }

    /// Path of a subject or object row.
    pub fn file(&self) -> Option<&str> {
        match self {
            RowData::Acl(_) => None,
            RowData::Subject(row, _) => Some(&row.file),
            RowData::Object(row, _) => Some(&row.file),
        }
    }
}

mod row {
    use super::*;

    #[derive(Default)]
    pub struct AnalysisRow {
        pub(super) data: OnceCell<RowData>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AnalysisRow {
        const NAME: &'static str = "FapolicyAnalysisRow";
        type Type = super::AnalysisRow;
    }

    impl ObjectImpl for AnalysisRow {}
}

glib::wrapper! {
    pub struct AnalysisRow(ObjectSubclass<row::AnalysisRow>);
}

impl AnalysisRow {
    fn new(data: RowData) -> AnalysisRow {
        let row: AnalysisRow = glib::Object::new();
        let _ = row.imp().data.set(data);
        row
    }

    pub fn data(&self) -> &RowData {
        self.imp()
            .data
            .get()
            .expect("AnalysisRow is always constructed through AnalysisRow::new")
    }
}

type RowsHandler = Box<dyn Fn(Vec<RowData>)>;
type RowHandler = Box<dyn Fn(RowData)>;
/// Rows under the pointer (selected), and where the click was, in list coordinates.
type ContextHandler = Box<dyn Fn(&AnalysisList, Vec<RowData>, f64, f64)>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct AnalysisList {
        pub(super) kind: OnceCell<ListKind>,
        pub(super) search: OnceCell<gtk::SearchEntry>,
        pub(super) action_buttons: OnceCell<gtk::Box>,
        pub(super) stack: OnceCell<gtk::Stack>,
        pub(super) count: OnceCell<gtk::Label>,
        pub(super) rows: OnceCell<gio::ListStore>,
        pub(super) filter: OnceCell<gtk::CustomFilter>,
        pub(super) filtered: OnceCell<gtk::FilterListModel>,
        pub(super) selection: OnceCell<gtk::SelectionModel>,
        pub(super) query: Rc<RefCell<String>>,
        /// Set while rows or selection change programmatically.
        pub(super) quiet: Cell<bool>,
        pub(super) on_selection: RefCell<Option<RowsHandler>>,
        pub(super) on_activate: RefCell<Option<RowHandler>>,
        pub(super) on_context: RefCell<Option<ContextHandler>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for AnalysisList {
        const NAME: &'static str = "FapolicyAnalysisList";
        type Type = super::AnalysisList;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for AnalysisList {
        fn dispose(&self) {
            self.on_selection.take();
            self.on_activate.take();
            self.on_context.take();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for AnalysisList {}
}

glib::wrapper! {
    pub struct AnalysisList(ObjectSubclass<imp::AnalysisList>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl AnalysisList {
    pub fn new(kind: ListKind) -> AnalysisList {
        let list: AnalysisList = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .build();
        list.setup(kind);
        list
    }

    fn setup(&self, kind: ListKind) {
        let imp = self.imp();
        let _ = imp.kind.set(kind);

        let rows = gio::ListStore::new::<AnalysisRow>();
        let query = Rc::clone(&imp.query);
        let filter = gtk::CustomFilter::new(move |item| {
            let query = query.borrow();
            query.is_empty()
                || item
                    .downcast_ref::<AnalysisRow>()
                    .is_some_and(|row| row.data().search_text().contains(query.as_str()))
        });
        let filtered = gtk::FilterListModel::new(Some(rows.clone()), Some(filter.clone()));

        let (view, selection): (gtk::Widget, gtk::SelectionModel) = if kind.is_acl() {
            let sorter = gtk::CustomSorter::new(|a, b| {
                compare_rows(a, b, |a, b| match (a.acl(), b.acl()) {
                    (Some(a), Some(b)) => a.name.cmp(&b.name),
                    _ => Ordering::Equal,
                })
            });
            let sorted = gtk::SortListModel::new(Some(filtered.clone()), Some(sorter));
            let selection = gtk::SingleSelection::builder()
                .model(&sorted)
                .autoselect(false)
                .can_unselect(true)
                .build();
            let view = gtk::ListView::builder()
                .model(&selection)
                .factory(&self.acl_factory())
                .build();
            let this = self.downgrade();
            view.connect_activate(move |_, position| {
                if let Some(this) = this.upgrade() {
                    this.activate_position(position);
                }
            });
            (view.upcast(), selection.upcast())
        } else {
            let view = gtk::ColumnView::builder()
                .show_column_separators(true)
                .enable_rubberband(true)
                .css_classes(["trust-list"])
                .build();
            self.add_file_columns(&view, kind);
            let sorted = gtk::SortListModel::new(Some(filtered.clone()), view.sorter());
            let selection = gtk::MultiSelection::new(Some(sorted));
            view.set_model(Some(&selection));
            let this = self.downgrade();
            view.connect_activate(move |_, position| {
                if let Some(this) = this.upgrade() {
                    this.activate_position(position);
                }
            });
            (view.upcast(), selection.upcast())
        };

        let this = self.downgrade();
        selection.connect_selection_changed(move |_, _, _| {
            if let Some(this) = this.upgrade() {
                if !this.imp().quiet.get() {
                    this.emit_selection();
                }
            }
        });
        let this = self.downgrade();
        filtered.connect_items_changed(move |_, _, _, _| {
            if let Some(this) = this.upgrade() {
                this.update_count();
            }
        });

        let search = gtk::SearchEntry::builder().hexpand(true).build();
        let this = self.downgrade();
        search.connect_search_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.apply_query();
            }
        });
        let action_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let header = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        header.append(&search);
        header.append(&action_buttons);

        let scrolled = gtk::ScrolledWindow::builder()
            .child(&view)
            .has_frame(true)
            .vexpand(true)
            .build();
        let loader = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(8)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        loader.append(
            &gtk::Spinner::builder()
                .spinning(true)
                .width_request(32)
                .height_request(32)
                .build(),
        );
        loader.append(&gtk::Label::new(Some(&tr("Loading..."))));
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&scrolled, Some("list"));
        stack.add_named(&loader, Some("loader"));
        stack.set_visible_child_name("list");

        let count = gtk::Label::builder()
            .xalign(0.0)
            .margin_start(6)
            .margin_end(6)
            .margin_top(2)
            .margin_bottom(2)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_start(2)
            .margin_end(2)
            .margin_top(2)
            .margin_bottom(2)
            .build();
        root.append(&header);
        root.append(&stack);
        root.append(&gtk::Frame::builder().child(&count).build());
        root.set_parent(self);

        let _ = imp.search.set(search);
        let _ = imp.action_buttons.set(action_buttons);
        let _ = imp.stack.set(stack);
        let _ = imp.count.set(count);
        let _ = imp.rows.set(rows);
        let _ = imp.filter.set(filter);
        let _ = imp.filtered.set(filtered);
        let _ = imp.selection.set(selection);
        self.update_count();
    }

    pub fn kind(&self) -> ListKind {
        *self.imp().kind.get().expect("set in AnalysisList::new")
    }

    fn selection(&self) -> &gtk::SelectionModel {
        self.imp()
            .selection
            .get()
            .expect("set in AnalysisList::new")
    }

    fn acl_factory(&self) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        let this = self.downgrade();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let label = gtk::Label::builder()
                .xalign(0.0)
                .margin_start(6)
                .margin_top(2)
                .margin_bottom(2)
                .build();
            if let Some(this) = this.upgrade() {
                this.add_context_gesture(&label, item);
            }
            item.set_child(Some(&label));
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            if let (Some(label), Some(row)) = (
                item.child().and_downcast::<gtk::Label>(),
                item.item().and_downcast::<AnalysisRow>(),
            ) {
                if let RowData::Acl(acl) = row.data() {
                    label.set_text(&text(&acl.name));
                }
            }
        });
        factory
    }

    fn add_file_columns(&self, view: &gtk::ColumnView, kind: ListKind) {
        if kind == ListKind::Objects {
            view.append_column(&self.column(
                &tr("Rule"),
                false,
                |label, data| {
                    if let RowData::Object(row, _) = data {
                        label
                            .set_text(&row.rule_id.map_or_else(|| "—".into(), |id| id.to_string()));
                    }
                    label.set_xalign(0.5);
                    label.set_css_classes(&["trust-cell", "trust-status"]);
                },
                |a, b| match (a, b) {
                    (RowData::Object(a, _), RowData::Object(b, _)) => a.rule_id.cmp(&b.rule_id),
                    _ => Ordering::Equal,
                },
            ));
        }
        view.append_column(&self.column(
            &tr("Current trust"),
            false,
            |label, data| {
                if let Some(look) = data.look() {
                    label.set_markup(&look.trust);
                }
                label.set_xalign(0.5);
                label.set_css_classes(&["trust-cell", "trust-status"]);
            },
            |a, b| match (a, b) {
                (RowData::Subject(a, _), RowData::Subject(b, _)) => a.trust.cmp(&b.trust),
                (RowData::Object(a, _), RowData::Object(b, _)) => a.trust.cmp(&b.trust),
                _ => Ordering::Equal,
            },
        ));
        if kind == ListKind::Objects {
            view.append_column(&self.column(
                &tr("Perm"),
                false,
                |label, data| {
                    if let RowData::Object(row, _) = data {
                        label.set_text(&text(&row.perm));
                    }
                    label.set_xalign(0.5);
                    label.set_css_classes(&["trust-cell", "trust-status"]);
                },
                |a, b| match (a, b) {
                    (RowData::Object(a, _), RowData::Object(b, _)) => a.perm.cmp(&b.perm),
                    _ => Ordering::Equal,
                },
            ));
        }
        view.append_column(&self.column(
            &tr("Access"),
            false,
            |label, data| {
                if let Some(look) = data.look() {
                    label.set_markup(&look.access);
                }
                label.set_xalign(0.5);
                label.set_css_classes(&["trust-cell", "trust-status"]);
            },
            |a, b| match (a, b) {
                (RowData::Subject(a, _), RowData::Subject(b, _)) => a.access.cmp(&b.access),
                (RowData::Object(a, _), RowData::Object(b, _)) => a.access.cmp(&b.access),
                _ => Ordering::Equal,
            },
        ));
        let file = self.column(
            &tr("File"),
            true,
            |label, data| {
                label.set_text(&text(data.file().unwrap_or_default()));
                if let Some(look) = data.look() {
                    label.set_css_classes(&["trust-cell", look.css_class]);
                }
            },
            |a, b| a.file().cmp(&b.file()),
        );
        view.append_column(&file);
        view.sort_by_column(Some(&file), gtk::SortType::Ascending);
    }

    /// A text column with its own sorter; every cell shows the row tooltip.
    fn column(
        &self,
        title: &str,
        expand: bool,
        bind: impl Fn(&gtk::Label, &RowData) + 'static,
        compare: impl Fn(&RowData, &RowData) -> Ordering + 'static,
    ) -> gtk::ColumnViewColumn {
        let factory = gtk::SignalListItemFactory::new();
        let this = self.downgrade();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let label = gtk::Label::builder()
                .xalign(0.0)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .build();
            if let Some(this) = this.upgrade() {
                this.add_context_gesture(&label, item);
            }
            item.set_child(Some(&label));
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(label), Some(row)) = (
                item.child().and_downcast::<gtk::Label>(),
                item.item().and_downcast::<AnalysisRow>(),
            ) else {
                return;
            };
            let data = row.data();
            bind(&label, data);
            label.set_tooltip_text(data.look().map(|l| l.tooltip.as_str()));
        });
        let sorter = gtk::CustomSorter::new(move |a, b| compare_rows(a, b, &compare));
        let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        column.set_sorter(Some(&sorter));
        column.set_expand(expand);
        column.set_resizable(true);
        column
    }

    /// Right click on a cell: select its row unless it is already selected, then
    /// hand the selected rows to the context handler.
    fn add_context_gesture(&self, cell: &gtk::Label, item: &gtk::ListItem) {
        let gesture = gtk::GestureClick::builder()
            .button(gtk::gdk::BUTTON_SECONDARY)
            .build();
        let this = self.downgrade();
        let item = item.downgrade();
        gesture.connect_pressed(move |gesture, _, x, y| {
            let (Some(this), Some(item)) = (this.upgrade(), item.upgrade()) else {
                return;
            };
            let Some(widget) = gesture.widget() else {
                return;
            };
            let position = item.position();
            if position == gtk::INVALID_LIST_POSITION {
                return;
            }
            let selection = this.selection();
            if !selection.is_selected(position) {
                selection.select_item(position, true);
            }
            let point = widget
                .compute_point(&this, &graphene::Point::new(x as f32, y as f32))
                .unwrap_or_else(|| graphene::Point::new(0.0, 0.0));
            let rows = this.selected();
            let handler = this.imp().on_context.borrow();
            if let Some(handler) = handler.as_ref() {
                handler(&this, rows, f64::from(point.x()), f64::from(point.y()));
            }
        });
        cell.add_controller(gesture);
    }

    fn activate_position(&self, position: u32) {
        let Some(row) = self
            .selection()
            .item(position)
            .and_downcast::<AnalysisRow>()
        else {
            return;
        };
        if let Some(handler) = self.imp().on_activate.borrow().as_ref() {
            handler(row.data().clone());
        }
    }

    /// Replace the rows, reselecting those whose key is in `keep` (in order),
    /// without reporting it as a user selection. Returns the keys now selected.
    pub fn set_rows(&self, rows: Vec<RowData>, keep: &[String]) -> Vec<String> {
        let imp = self.imp();
        imp.quiet.set(true);
        let objects: Vec<AnalysisRow> = rows.into_iter().map(AnalysisRow::new).collect();
        if let Some(store) = imp.rows.get() {
            store.splice(0, store.n_items(), &objects);
        }
        let selected = self.reselect(keep);
        imp.quiet.set(false);
        self.update_count();
        selected
    }

    // Scan the visible model once even for a large multiselection. A path
    // alone cannot identify an object observed more than once.
    fn reselect(&self, keep: &[String]) -> Vec<String> {
        let selection = self.selection();
        selection.unselect_all();
        if keep.is_empty() {
            return Vec::new();
        }
        let mut positions: std::collections::HashMap<_, _> =
            keep.iter().map(|key| (key.as_str(), None)).collect();
        let mut remaining = positions.len();
        for position in 0..selection.n_items() {
            let Some(row) = selection.item(position).and_downcast::<AnalysisRow>() else {
                continue;
            };
            if let Some(slot) = positions.get_mut(row.data().key().as_str()) {
                if slot.replace(position).is_some() {
                    continue;
                }
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        let mut selected = Vec::new();
        let multi = !self.kind().is_acl();
        for key in keep {
            if let Some(Some(position)) = positions.get(key.as_str()) {
                selection.select_item(*position, !multi);
                selected.push(key.clone());
                if !multi {
                    break;
                }
            }
        }
        selected
    }

    /// Clear the selection, reporting it like a user change (the Python
    /// `unselect_all_rows` fired `selection_changed`).
    pub fn unselect_all(&self) {
        if !self.selected().is_empty() {
            self.selection().unselect_all();
        }
    }

    /// Selected rows in display order.
    pub fn selected(&self) -> Vec<RowData> {
        let selection = self.selection();
        let bits = selection.selection();
        let Some((rest, first)) = gtk::BitsetIter::init_first(&bits) else {
            return Vec::new();
        };
        std::iter::once(first)
            .chain(rest)
            .filter_map(|p| selection.item(p).and_downcast::<AnalysisRow>())
            .map(|row| row.data().clone())
            .collect()
    }

    pub fn set_loading(&self, loading: bool) {
        if let Some(stack) = self.imp().stack.get() {
            stack.set_visible_child_name(if loading { "loader" } else { "list" });
        }
    }

    pub fn add_action_button(&self, button: &impl IsA<gtk::Widget>) {
        if let Some(buttons) = self.imp().action_buttons.get() {
            buttons.append(button);
        }
    }

    pub fn connect_selection_changed(&self, handler: impl Fn(Vec<RowData>) + 'static) {
        self.imp().on_selection.replace(Some(Box::new(handler)));
    }

    /// Double click / Enter on a row.
    pub fn connect_activate(&self, handler: impl Fn(RowData) + 'static) {
        self.imp().on_activate.replace(Some(Box::new(handler)));
    }

    pub fn connect_context_menu(
        &self,
        handler: impl Fn(&AnalysisList, Vec<RowData>, f64, f64) + 'static,
    ) {
        self.imp().on_context.replace(Some(Box::new(handler)));
    }

    fn emit_selection(&self) {
        let rows = self.selected();
        if let Some(handler) = self.imp().on_selection.borrow().as_ref() {
            handler(rows);
        }
    }

    fn apply_query(&self) {
        let imp = self.imp();
        let Some(search) = imp.search.get() else {
            return;
        };
        imp.query.replace(search.text().to_string());
        if let Some(filter) = imp.filter.get() {
            // A filtered row can leave the GTK model without emitting
            // selection-changed. Clear dependent panes in that case too.
            let keep = self.selected().iter().map(RowData::key).collect::<Vec<_>>();
            imp.quiet.set(true);
            filter.changed(gtk::FilterChange::Different);
            let selected = self.reselect(&keep);
            imp.quiet.set(false);
            if selected != keep {
                self.emit_selection();
            }
        }
    }

    fn update_count(&self) {
        let imp = self.imp();
        if let (Some(count), Some(filtered)) = (imp.count.get(), imp.filtered.get()) {
            count.set_text(&self.kind().count_text(filtered.n_items() as usize));
        }
    }
}

fn compare_rows(
    a: &glib::Object,
    b: &glib::Object,
    compare: impl Fn(&RowData, &RowData) -> Ordering,
) -> gtk::Ordering {
    match (
        a.downcast_ref::<AnalysisRow>(),
        b.downcast_ref::<AnalysisRow>(),
    ) {
        (Some(a), Some(b)) => compare(a.data(), b.data()).into(),
        _ => gtk::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_object_rows_have_distinct_selection_keys() {
        use crate::analysis::{Access, FileTrust};
        let observation = |index| {
            RowData::object(ObjectRow {
                observation: index,
                file: "/same path".into(),
                trust: FileTrust::UNKNOWN,
                access: Access::Unknown,
                perm: "?".into(),
                rule_id: None,
                link: None,
            })
        };
        let (first, second) = (observation(0), observation(1));
        assert_ne!(first.key(), second.key());
        assert_eq!(first.file(), second.file());
    }

    #[test]
    fn counts() {
        assert_eq!(ListKind::Users.count_text(1), "1 user");
        assert_eq!(ListKind::Groups.count_text(0), "0 groups");
        assert_eq!(ListKind::Objects.count_text(2), "2 files");
    }
}
