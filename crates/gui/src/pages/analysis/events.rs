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

//! All Events keeps one source row per imported observation. Filters and
//! sorters change presentation only. The selected row points into the log.

use std::cell::{Cell, Ref, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::PolicyAnalysisPage;
use crate::analysis::records::{Column, Login, Query, Record};
use crate::i18n::tr;

pub(super) struct EventList {
    rows: gio::ListStore,
    query: Rc<RefCell<Query>>,
    filter: gtk::CustomFilter,
    filtered: gtk::FilterListModel,
    sorted: gtk::SortListModel,
    selection: gtk::SingleSelection,
    choices: RefCell<Vec<Login>>,
    resetting: Cell<bool>,
    select_first: Cell<bool>,
}

fn record(object: &glib::Object) -> Option<Ref<'_, Record>> {
    object
        .downcast_ref::<glib::BoxedAnyObject>()?
        .try_borrow()
        .ok()
}

fn column(field: Column, width: i32) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            let label = gtk::Label::builder()
                .xalign(0.0)
                .ellipsize(gtk::pango::EllipsizeMode::End)
                .build();
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(label), Some(object)) =
            (item.child().and_downcast::<gtk::Label>(), item.item())
        {
            if let Some(row) = record(&object) {
                label.set_text(row.cell(field));
                label.set_tooltip_text(Some(row.cell(field)));
            }
        }
    });
    let sorter = gtk::CustomSorter::new(move |a, b| match (record(a), record(b)) {
        (Some(a), Some(b)) => a.compare(&b, field).into(),
        _ => gtk::Ordering::Equal,
    });
    let column = gtk::ColumnViewColumn::new(Some(&field.title()), Some(factory));
    column.set_sorter(Some(&sorter));
    column.set_resizable(true);
    column.set_fixed_width(width);
    column.set_expand(matches!(
        field,
        Column::Time | Column::Subject | Column::Object
    ));
    column
}

impl EventList {
    fn selected(&self) -> Option<usize> {
        let object = self.selection.selected_item()?;
        record(&object).map(|r| r.index)
    }
}

impl PolicyAnalysisPage {
    fn events(&self) -> &EventList {
        self.imp().events.get().expect("event list initialized")
    }

    pub(super) fn build_events(&self) {
        let imp = self.imp();
        for (field, width) in Column::ALL
            .into_iter()
            .zip([124, 105, 64, 154, 90, 90, 145, 160])
        {
            imp.events_view.append_column(&column(field, width));
        }
        let rows = gio::ListStore::new::<glib::BoxedAnyObject>();
        let query = Rc::new(RefCell::new(Query::default()));
        let active = query.clone();
        let filter = gtk::CustomFilter::new(move |object| {
            record(object).is_some_and(|row| row.matches(&active.borrow()))
        });
        let filtered = gtk::FilterListModel::new(Some(rows.clone()), Some(filter.clone()));
        filtered.set_incremental(true);
        let sorted = gtk::SortListModel::new(Some(filtered.clone()), imp.events_view.sorter());
        sorted.set_incremental(true);
        let selection = gtk::SingleSelection::new(Some(sorted.clone()));
        imp.events_view.set_model(Some(&selection));

        let this = self.downgrade();
        selection.connect_selected_item_notify(move |_| {
            if let Some(page) = this.upgrade() {
                page.show_event();
            }
        });
        let this = self.downgrade();
        filtered.connect_items_changed(move |_, _, _, _| {
            if let Some(page) = this.upgrade() {
                page.update_summary();
            }
        });
        let this = self.downgrade();
        filtered.connect_pending_notify(move |_| {
            if let Some(page) = this.upgrade() {
                page.select_first_event();
            }
        });
        let this = self.downgrade();
        sorted.connect_pending_notify(move |_| {
            if let Some(page) = this.upgrade() {
                page.select_first_event();
            }
        });
        let _ = imp.events.set(EventList {
            rows,
            query,
            filter,
            filtered,
            sorted,
            selection,
            choices: RefCell::default(),
            resetting: Cell::default(),
            select_first: Cell::default(),
        });
        let this = self.downgrade();
        imp.login.connect_selected_notify(move |_| {
            if let Some(page) = this.upgrade() {
                page.filter_events();
            }
        });
        let this = self.downgrade();
        imp.event_search.connect_search_changed(move |_| {
            if let Some(page) = this.upgrade() {
                page.filter_events();
            }
        });
        let this = self.downgrade();
        imp.go_to_rule.connect_clicked(move |_| {
            if let Some(page) = this.upgrade() {
                let state = page.imp().state.borrow();
                let link = page
                    .events()
                    .selected()
                    .and_then(|i| state.log.as_ref()?.rule_link(i));
                drop(state);
                if let Some(link) = link {
                    page.open_rule(link);
                }
            }
        });
        if let Some(popover) = imp.import_details.popover() {
            let this = self.downgrade();
            popover.connect_show(move |_| {
                if let Some(page) = this.upgrade() {
                    page.imp().diagnostics.grab_focus();
                }
            });
        }
    }

    pub(super) fn load_records(&self, records: Vec<Record>) {
        let imp = self.imp();
        let list = self.events();
        list.resetting.set(true);
        list.select_first.set(false);
        let rows = records
            .into_iter()
            .map(glib::BoxedAnyObject::new)
            .collect::<Vec<_>>();
        list.rows.splice(0, list.rows.n_items(), &rows);
        let state = imp.state.borrow();
        let log = state.log.as_deref();
        let lines = log.map(|log| log.diagnostics()).unwrap_or_default();
        let messages = lines.join("\n");
        let buffer = imp.diagnostics.buffer();
        buffer.set_text(&messages);
        buffer.place_cursor(&buffer.start_iter());
        imp.import_details.set_label(
            &tr("Import details ({count} sampled)").replace("{count}", &lines.len().to_string()),
        );
        imp.import_details.set_visible(!lines.is_empty());
        let first = lines.first().cloned().unwrap_or_else(|| {
            if log.is_some_and(|log| log.is_empty()) {
                tr("No usable fapolicyd events were found.")
            } else {
                String::new()
            }
        });
        imp.first_diagnostic.set_text(&first);
        imp.first_diagnostic
            .set_tooltip_text(Some(if messages.is_empty() {
                &first
            } else {
                &messages
            }));
        imp.first_diagnostic.set_visible(!first.is_empty());
        list.resetting.set(false);
    }

    pub(super) fn reset_event_filters(&self) {
        let imp = self.imp();
        let list = self.events();
        list.resetting.set(true);
        imp.import_details.popdown();
        let choices = {
            let state = imp.state.borrow();
            state
                .log
                .as_ref()
                .map(|log| log.logins(state.since))
                .unwrap_or_default()
        };
        let labels = gtk::StringList::new(&[&tr("All")]);
        for choice in &choices {
            labels.append(&choice.label());
        }
        list.choices.replace(choices);
        imp.login.set_model(Some(&labels));
        imp.login.set_selected(0);
        imp.event_search.set_text("");
        list.resetting.set(false);
        self.filter_events();
    }

    fn filter_events(&self) {
        let imp = self.imp();
        let list = self.events();
        if list.resetting.get() {
            return;
        }
        {
            let mut query = list.query.borrow_mut();
            query.since = self.since();
            query.login = imp
                .login
                .selected()
                .checked_sub(1)
                .and_then(|index| list.choices.borrow().get(index as usize).cloned());
            query.set_search(&imp.event_search.text());
        }
        list.filter.changed(gtk::FilterChange::Different);
        list.select_first.set(true);
        self.select_first_event();
        self.update_summary();
    }

    // An incremental filter can leave the old first row in place temporarily.
    // Select once the new order has settled. Header clicks keep the selection.
    fn select_first_event(&self) {
        let list = self.events();
        if list.filtered.pending() != 0
            || list.sorted.pending() != 0
            || !list.select_first.replace(false)
        {
            return;
        }
        if list.selection.n_items() > 0 {
            list.selection.set_selected(0);
        }
        self.show_event();
    }

    fn update_summary(&self) {
        let list = self.events();
        if list.resetting.get() {
            return;
        }
        let imp = self.imp();
        let summary = imp
            .state
            .borrow()
            .log
            .as_ref()
            .map(|log| log.summary(list.filtered.n_items()))
            .unwrap_or_default();
        imp.summary.set_text(&summary);
    }

    pub(super) fn show_event(&self) {
        let imp = self.imp();
        let list = self.events();
        if list.resetting.get() {
            return;
        }
        let state = imp.state.borrow();
        let mut enabled = false;
        let details = list
            .selected()
            .and_then(|index| {
                let log = state.log.as_ref()?;
                enabled = log.rule_link(index).is_some();
                log.evidence(index, &state.trust)
            })
            .unwrap_or_default();
        drop(state);
        imp.go_to_rule.set_sensitive(enabled);
        let buffer = imp.event_details.buffer();
        buffer.set_text(&details);
        buffer.place_cursor(&buffer.start_iter());
    }
}
