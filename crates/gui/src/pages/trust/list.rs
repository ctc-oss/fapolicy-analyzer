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

//! Searchable, sortable, multi-select list of trust entries, replacing
//! `searchable_list.py`, `trust_file_list.py` and `ancillary_trust_file_list.py`.
//!
//! Model chain: ListStore -> FilterListModel (path substring) -> SortListModel
//! (column sorters) -> MultiSelection. Filtering and sorting are incremental so a
//! large system trust list stays responsive while it loads.

use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::row::{order, RowData, TrustRow};
use crate::i18n::tr;
use crate::trust::changes::ChangeMark;
use crate::trust::TrustKind;

type SelectionHandler = Box<dyn Fn(Vec<TrustRow>)>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../../resources/ui/trust_file_list.ui")]
    pub struct TrustFileList {
        #[template_child]
        pub(super) search: TemplateChild<gtk::SearchEntry>,
        #[template_child]
        pub(super) action_buttons: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) view_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) column_view: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub(super) progress_bar: TemplateChild<gtk::ProgressBar>,
        #[template_child]
        pub(super) count_label: TemplateChild<gtk::Label>,

        pub(super) rows: OnceCell<gio::ListStore>,
        pub(super) filter: OnceCell<gtk::CustomFilter>,
        pub(super) filtered: OnceCell<gtk::FilterListModel>,
        pub(super) sorted: OnceCell<gtk::SortListModel>,
        pub(super) selection: OnceCell<gtk::MultiSelection>,
        pub(super) to_restore: RefCell<HashSet<TrustRow>>,
        pub(super) changes_column: OnceCell<gtk::ColumnViewColumn>,
        /// Shared with the filter closure.
        pub(super) query: Rc<RefCell<String>>,
        /// Entries expected when loading completes, for "n / total files".
        pub(super) expected_total: Cell<usize>,
        pub(super) on_selection: RefCell<Option<SelectionHandler>>,
        pub(super) has_selection: Cell<bool>,
        /// Keep the view at the first row while rows stream in, until the user
        /// scrolls or selects. Otherwise GTK keeps the top row anchored and sorted
        /// inserts above it push the view down the list.
        pub(super) pinned_to_top: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrustFileList {
        const NAME: &'static str = "FapolicyTrustFileList";
        type Type = super::TrustFileList;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl TrustFileList {
        #[template_callback]
        fn on_search_changed(&self) {
            if !self.search.text().is_empty() {
                self.obj().apply_query();
                return;
            }
            // Replacing text can synchronously report an empty search before
            // inserting the new text. Only expand the whole list on a real clear.
            let weak = self.obj().downgrade();
            glib::idle_add_local_once(move || {
                if let Some(list) = weak.upgrade() {
                    if list.imp().search.text().is_empty() {
                        list.apply_query();
                    }
                }
            });
        }
    }

    impl ObjectImpl for TrustFileList {
        fn dispose(&self) {
            self.on_selection.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for TrustFileList {}
}

glib::wrapper! {
    pub struct TrustFileList(ObjectSubclass<imp::TrustFileList>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TrustFileList {
    /// `with_changes` adds the "Changes" column (ancillary trust).
    pub fn new(kind: TrustKind, with_changes: bool) -> TrustFileList {
        let list: TrustFileList = glib::Object::new();
        list.setup(kind, with_changes);
        list
    }

    fn setup(&self, kind: TrustKind, with_changes: bool) {
        let imp = self.imp();
        let rows = gio::ListStore::new::<TrustRow>();

        let query = Rc::clone(&imp.query);
        let filter = gtk::CustomFilter::new(move |item| {
            let query = query.borrow();
            query.is_empty()
                || item
                    .downcast_ref::<TrustRow>()
                    .is_some_and(|row| row.data().path().contains(query.as_str()))
        });
        let filtered = gtk::FilterListModel::new(Some(rows.clone()), None::<gtk::Filter>);
        filtered.set_incremental(true);

        let view = &imp.column_view;
        if with_changes {
            let column = column(
                &tr("Changes"),
                false,
                |label, data, _| {
                    label.set_text(&match data.change {
                        Some(ChangeMark::Add) => tr("Add"),
                        Some(ChangeMark::Delete) => tr("Delete"),
                        None => String::new(),
                    });
                    label.set_css_classes(&["trust-cell", "trust-status"]);
                },
                order::change,
                kind,
            );
            column.set_visible(false);
            view.append_column(&column);
            let _ = imp.changes_column.set(column);
        }
        view.append_column(&column(
            &tr("Trust"),
            false,
            |label, data, kind| {
                label.set_markup(data.style(kind).markup);
                label.set_xalign(0.5);
                label.set_css_classes(&["trust-cell", "trust-status"]);
            },
            order::status,
            kind,
        ));
        let source = column(
            &tr(if with_changes {
                "Source"
            } else {
                "Published source"
            }),
            false,
            |label, data, kind| {
                label.set_text(&data.source);
                label.set_tooltip_text(Some(&data.source));
                label.set_css_classes(&["trust-cell", data.style(kind).css_class]);
            },
            order::source,
            kind,
        );
        if !with_changes {
            view.append_column(&source);
        }
        view.append_column(&column(
            &tr("MTime"),
            false,
            |label, data, kind| {
                label.set_text(&data.mtime_text());
                label.set_css_classes(&["trust-cell", data.style(kind).css_class]);
            },
            order::mtime,
            kind,
        ));
        let file_column = column(
            &tr("File"),
            true,
            |label, data, kind| {
                label.set_text(data.path());
                label.set_css_classes(&["trust-cell", data.style(kind).css_class]);
            },
            order::path,
            kind,
        );
        view.append_column(&file_column);
        if with_changes {
            view.append_column(&source);
        }

        let sorted = gtk::SortListModel::new(Some(filtered.clone()), view.sorter());
        sorted.set_incremental(true);
        let selection = gtk::MultiSelection::new(Some(sorted.clone()));
        view.set_model(Some(&selection));
        view.sort_by_column(Some(&file_column), gtk::SortType::Ascending);
        imp.pinned_to_top.set(true);

        // Connected after set_model so it runs after the view re-anchors.
        let this = self.downgrade();
        sorted.connect_items_changed(move |model, _, _, _| {
            if let Some(this) = this.upgrade() {
                if this.imp().pinned_to_top.get() && model.n_items() > 0 {
                    this.imp()
                        .column_view
                        .scroll_to(0, None, gtk::ListScrollFlags::NONE, None);
                }
            }
        });
        if let Some(vadjustment) = view.vadjustment() {
            let this = self.downgrade();
            vadjustment.connect_value_changed(move |adjustment| {
                if let Some(this) = this.upgrade() {
                    if adjustment.value() > 0.0 {
                        this.imp().pinned_to_top.set(false);
                    }
                }
            });
        }

        let this = self.downgrade();
        selection.connect_selection_changed(move |selection, _, _| {
            if let Some(this) = this.upgrade() {
                // A new manual selection supersedes a pending search.
                this.imp().to_restore.borrow_mut().clear();
                if !selection.selection().is_empty() {
                    this.imp().pinned_to_top.set(false);
                }
                this.emit_selection();
            }
        });
        // GtkSelectionModel need not send selection-changed for removed rows.
        // Filtering can remove one or all selected rows without a click.
        let this = self.downgrade();
        selection.connect_items_changed(move |_, _, removed, _| {
            if let Some(this) = this.upgrade() {
                if removed > 0 && this.imp().has_selection.get() {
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

        let this = self.downgrade();
        filtered.connect_pending_notify(move |_| {
            if let Some(this) = this.upgrade() {
                this.restore_selection();
            }
        });
        let this = self.downgrade();
        sorted.connect_pending_notify(move |_| {
            if let Some(this) = this.upgrade() {
                this.restore_selection();
            }
        });

        let _ = imp.rows.set(rows);
        let _ = imp.sorted.set(sorted);
        let _ = imp.filter.set(filter);
        let _ = imp.filtered.set(filtered);
        let _ = imp.selection.set(selection);
        self.update_count();
    }

    fn rows(&self) -> &gio::ListStore {
        self.imp().rows.get().expect("set up in TrustFileList::new")
    }

    /// Replace the contents.
    pub fn reset(&self, rows: &[TrustRow], expected_total: usize) {
        self.imp().to_restore.borrow_mut().clear();
        self.imp().expected_total.set(expected_total);
        self.imp().pinned_to_top.set(true);
        let store = self.rows();
        store.splice(0, store.n_items(), rows);
        self.update_count();
    }

    /// Add more rows (a batch of checked entries).
    pub fn append(&self, rows: &[TrustRow]) {
        self.rows().extend_from_slice(rows);
        self.update_count();
    }

    pub fn set_changes_column_visible(&self, visible: bool) {
        if let Some(column) = self.imp().changes_column.get() {
            column.set_visible(visible);
        }
    }

    /// Show the spinner instead of the (still empty) list.
    pub fn set_loading(&self, loading: bool) {
        self.imp()
            .view_stack
            .set_visible_child_name(if loading { "loader" } else { "list" });
    }

    /// Show load progress; `None` hides the bar.
    pub fn set_progress(&self, percent: Option<u8>) {
        let bar = &self.imp().progress_bar;
        match percent {
            Some(pct) if pct < 100 => {
                bar.set_fraction(f64::from(pct) / 100.0);
                bar.set_text(Some(
                    &tr("Loading trust {pct}% complete...").replace("{pct}", &pct.to_string()),
                ));
                bar.set_visible(true);
            }
            _ => bar.set_visible(false),
        }
    }

    /// Extra buttons next to the search entry (the ancillary "add file" button).
    pub fn add_action_button(&self, button: &impl IsA<gtk::Widget>) {
        self.imp().action_buttons.append(button);
    }

    /// Called with the selected rows (in display order) whenever the selection changes.
    pub fn connect_selection_changed(&self, handler: impl Fn(Vec<TrustRow>) + 'static) {
        self.imp().on_selection.replace(Some(Box::new(handler)));
    }

    pub fn selected_rows(&self) -> Vec<TrustRow> {
        let Some(selection) = self.imp().selection.get() else {
            return Vec::new();
        };
        let selected = selection.selection();
        let Some((rest, first)) = gtk::BitsetIter::init_first(&selected) else {
            return Vec::new();
        };
        std::iter::once(first)
            .chain(rest)
            .filter_map(|position| selection.item(position).and_downcast::<TrustRow>())
            .collect()
    }

    fn emit_selection(&self) {
        let rows = self.selected_rows();
        self.imp().has_selection.set(!rows.is_empty());
        if let Some(handler) = self.imp().on_selection.borrow().as_ref() {
            handler(rows);
        }
    }

    fn apply_query(&self) {
        let imp = self.imp();
        let text = imp.search.text().to_string();
        let change = {
            let previous = imp.query.borrow();
            if text.contains(previous.as_str()) {
                gtk::FilterChange::MoreStrict
            } else if previous.contains(text.as_str()) {
                gtk::FilterChange::LessStrict
            } else {
                gtk::FilterChange::Different
            }
        };
        // An incremental filter can temporarily drop even rows that match.
        // Retain row identity, since different sources may share a file path.
        let mut matches = imp.to_restore.take();
        matches.extend(self.selected_rows());
        matches.retain(|row| row.data().path().contains(&text));
        imp.query.replace(text);
        if let (Some(filter), Some(filtered)) = (imp.filter.get(), imp.filtered.get()) {
            // An empty search needs no per-row filter on initial load or clear.
            if imp.query.borrow().is_empty() {
                filtered.set_filter(None::<&gtk::Filter>);
            } else if filtered.filter().is_none() {
                filtered.set_filter(Some(filter));
            } else {
                filter.changed(change);
            }
        }
        imp.to_restore.replace(matches);
        self.restore_selection();
    }

    fn restore_selection(&self) {
        let imp = self.imp();
        let (Some(filtered), Some(sorted), Some(selection)) =
            (imp.filtered.get(), imp.sorted.get(), imp.selection.get())
        else {
            return;
        };
        if filtered.pending() > 0 || sorted.pending() > 0 {
            return;
        }
        let mut matches = imp.to_restore.take();
        if matches.is_empty() {
            if !imp.has_selection.get() && !selection.selection().is_empty() {
                self.emit_selection();
            }
            return;
        }
        // Moving a selected item can invalidate details without GTK emitting
        // selection-changed again. Reconcile by identity, never by path alone.
        let current = self.selected_rows();
        if current.len() == matches.len() && current.iter().all(|row| matches.contains(row)) {
            self.emit_selection();
            return;
        }
        let selected = gtk::Bitset::new_empty();
        for index in 0..selection.n_items() {
            if let Some(row) = selection.item(index).and_downcast::<TrustRow>() {
                if matches.remove(&row) {
                    selected.add(index);
                    if matches.is_empty() {
                        break;
                    }
                }
            }
        }
        selection.set_selection(&selected, &gtk::Bitset::new_range(0, selection.n_items()));
        self.emit_selection();
    }

    fn update_count(&self) {
        let imp = self.imp();
        let (Some(filtered), Some(rows)) = (imp.filtered.get(), imp.rows.get()) else {
            return;
        };
        let total = imp.expected_total.get().max(rows.n_items() as usize);
        let count = filtered.n_items() as usize;
        imp.count_label.set_text(&count_text(count, total));
    }
}

/// "12 files" or, when filtered or still loading, "12 / 40 files".
fn count_text(count: usize, total: usize) -> String {
    let noun = if total == 1 { tr("file") } else { tr("files") };
    if count == 0 || count == total {
        format!("{count} {noun}")
    } else {
        format!("{count} / {total} {noun}")
    }
}

/// A text column backed by `TrustRow`, with its own sorter.
fn column(
    title: &str,
    expand: bool,
    bind: impl Fn(&gtk::Label, &RowData, TrustKind) + 'static,
    compare: fn(&RowData, &RowData) -> Ordering,
    kind: TrustKind,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            let label = gtk::Label::builder()
                .xalign(0.0)
                .single_line_mode(true)
                .hexpand(true)
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .build();
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(label), Some(row)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<TrustRow>(),
        ) else {
            return;
        };
        bind(&label, row.data(), kind);
    });

    let sorter = gtk::CustomSorter::new(move |a, b| {
        match (a.downcast_ref::<TrustRow>(), b.downcast_ref::<TrustRow>()) {
            (Some(a), Some(b)) => compare(a.data(), b.data()).into(),
            _ => gtk::Ordering::Equal,
        }
    });

    let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    column.set_sorter(Some(&sorter));
    column.set_expand(expand);
    column.set_resizable(true);
    column
}

#[cfg(test)]
mod tests {
    use super::count_text;

    #[test]
    fn count_label() {
        assert_eq!(count_text(0, 0), "0 files");
        assert_eq!(count_text(1, 1), "1 file");
        assert_eq!(count_text(5, 5), "5 files");
        assert_eq!(count_text(3, 5), "3 / 5 files");
        assert_eq!(count_text(0, 5), "0 files");
    }
}
