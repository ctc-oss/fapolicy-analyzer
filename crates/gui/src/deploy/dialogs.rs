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

//! Deployment dialogs: confirmation (confirm_deployment_dialog.py), change
//! details (the rules/config/filter difference dialogs) and the keep-or-revert
//! countdown (deploy_revert_dialog.py).

use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::summary::{ChangeRow, DeploySummary, Document, Side, TextDiff};
use crate::i18n::tr;

/// Seconds before an unanswered "Keep these changes?" reverts (`cancel_time`).
pub const REVERT_SECONDS: u32 = 30;

/// Translate a msgid from a glade file and tidy its indentation for display.
/// The msgids keep the original line breaks and leading spaces so existing
/// translations still match.
fn glade_text(msgid: &str) -> String {
    tr(msgid)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the user chose in the confirmation dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Confirmed {
    /// "Save As..." an archive of fapolicyd's data before deploying.
    pub save_state: bool,
}

mod row {
    use std::cell::OnceCell;

    use super::*;

    #[derive(Default)]
    pub struct ChangeItem {
        pub(super) row: OnceCell<ChangeRow>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChangeItem {
        const NAME: &'static str = "FapolicyDeployChangeItem";
        type Type = super::ChangeItem;
    }

    impl ObjectImpl for ChangeItem {}
}

glib::wrapper! {
    pub struct ChangeItem(ObjectSubclass<row::ChangeItem>);
}

impl ChangeItem {
    fn new(row: ChangeRow) -> ChangeItem {
        let item: ChangeItem = glib::Object::new();
        let _ = item.imp().row.set(row);
        item
    }

    fn row(&self) -> &ChangeRow {
        self.imp()
            .row
            .get()
            .expect("ChangeItem is always constructed through ChangeItem::new")
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../../resources/ui/confirm_deployment_dialog.ui")]
    pub struct ConfirmDeploymentDialog {
        #[template_child]
        pub(super) message: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) changes_view: TemplateChild<gtk::ColumnView>,
        #[template_child]
        pub(super) save_state: TemplateChild<gtk::CheckButton>,
        #[template_child]
        pub(super) details_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) no_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) yes_button: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ConfirmDeploymentDialog {
        const NAME: &'static str = "FapolicyConfirmDeploymentDialog";
        type Type = super::ConfirmDeploymentDialog;
        type ParentType = gtk::Window;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.add_binding_action(
                gtk::gdk::Key::Escape,
                gtk::gdk::ModifierType::empty(),
                "window.close",
            );
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for ConfirmDeploymentDialog {
        fn dispose(&self) {
            self.dispose_template();
        }
    }

    impl WidgetImpl for ConfirmDeploymentDialog {}
    impl WindowImpl for ConfirmDeploymentDialog {}
}

glib::wrapper! {
    pub struct ConfirmDeploymentDialog(ObjectSubclass<imp::ConfirmDeploymentDialog>)
        @extends gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
                    gtk::Root, gtk::ShortcutManager;
}

impl ConfirmDeploymentDialog {
    fn new(parent: &impl IsA<gtk::Window>, summary: &DeploySummary) -> ConfirmDeploymentDialog {
        let dialog: ConfirmDeploymentDialog = glib::Object::builder()
            .property("transient-for", parent)
            .build();
        let imp = dialog.imp();
        imp.message.set_text(&glade_text(
            "Are you sure you wish to deploy your changes\n                  to the fapolicyd?\n                  The service will restart only if it is running.\n                ",
        ));
        imp.save_state.set_label(Some(&glade_text(
            "\"Save As...\" fapolicyd data and\n                      configuration to archive prior to deployment.\n                    ",
        )));
        dialog.fill_changes(&summary.rows);

        for (document, diff) in &summary.diffs {
            let button = gtk::Button::with_label(&document.details_title());
            let (document, diff, this) = (*document, diff.clone(), dialog.downgrade());
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    show_diff(&this, document, &diff);
                }
            });
            imp.details_box.append(&button);
        }
        dialog
    }

    fn fill_changes(&self, rows: &[ChangeRow]) {
        let store = gio::ListStore::new::<ChangeItem>();
        let items: Vec<ChangeItem> = rows.iter().cloned().map(ChangeItem::new).collect();
        store.extend_from_slice(&items);

        let view = &self.imp().changes_view;
        let action = text_column(
            &tr("Action"),
            false,
            |row| row.action.label(),
            |a, b| {
                a.action
                    .cmp(&b.action)
                    .then_with(|| a.change.cmp(&b.change))
            },
        );
        let change = text_column(
            &tr("Change"),
            true,
            |row| row.change.clone(),
            |a, b| a.change.cmp(&b.change),
        );
        view.append_column(&action);
        view.append_column(&change);
        let sorted = gtk::SortListModel::new(Some(store), view.sorter());
        view.set_model(Some(&gtk::NoSelection::new(Some(sorted))));
    }

    /// Show the dialog; resolves to `Some` when the user chose Yes.
    pub async fn run(parent: &impl IsA<gtk::Window>, summary: &DeploySummary) -> Option<Confirmed> {
        let dialog = ConfirmDeploymentDialog::new(parent, summary);
        let imp = dialog.imp();
        let (tx, rx) = async_channel::bounded::<Option<Confirmed>>(1);

        let send = tx.clone();
        let save_state = imp.save_state.clone();
        imp.yes_button.connect_clicked(move |_| {
            let _ = send.try_send(Some(Confirmed {
                save_state: save_state.is_active(),
            }));
        });
        let send = tx.clone();
        imp.no_button.connect_clicked(move |_| {
            let _ = send.try_send(None);
        });
        dialog.connect_close_request(move |_| {
            let _ = tx.try_send(None);
            glib::Propagation::Proceed
        });

        dialog.present();
        let choice = rx.recv().await.unwrap_or(None);
        dialog.destroy();
        choice
    }
}

fn text_column(
    title: &str,
    expand: bool,
    text: fn(&ChangeRow) -> String,
    compare: fn(&ChangeRow, &ChangeRow) -> std::cmp::Ordering,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&gtk::Label::builder().xalign(0.0).build()));
        }
    });
    factory.connect_bind(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let (Some(label), Some(change)) = (
            item.child().and_downcast::<gtk::Label>(),
            item.item().and_downcast::<ChangeItem>(),
        ) {
            label.set_text(&text(change.row()));
        }
    });
    let sorter = gtk::CustomSorter::new(move |a, b| {
        match (
            a.downcast_ref::<ChangeItem>(),
            b.downcast_ref::<ChangeItem>(),
        ) {
            (Some(a), Some(b)) => compare(a.row(), b.row()).into(),
            _ => gtk::Ordering::Equal,
        }
    });
    let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    column.set_sorter(Some(&sorter));
    column.set_expand(expand);
    column.set_resizable(true);
    column
}

/// The two panes preserve source order and can be searched independently.
/// Mark changed lines in bold, so the preview works with a dark theme too.
fn diff_pane(heading: &str, diff: &TextDiff, side: Side) -> gtk::Box {
    let label = gtk::Label::builder()
        .label(tr(heading))
        .xalign(0.0)
        .css_classes(["heading"])
        .build();
    let search = gtk::SearchEntry::new();
    let view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .left_margin(8)
        .top_margin(8)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .child(&view)
        .has_frame(true)
        .overlay_scrolling(false)
        .vexpand(true)
        .hexpand(true)
        .build();
    let pane = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .build();
    pane.append(&label);
    pane.append(&search);
    pane.append(&scroll);

    let diff = diff.clone();
    let buffer = view.buffer();
    let emphasis = buffer.create_tag(Some("changed"), &[("weight", &700)]);
    let render = move |query: &str| {
        let rows = diff.pane(side, query);
        buffer.set_text(&rows.text);
        if let Some(tag) = &emphasis {
            for range in rows.emphasis {
                if let (Ok(start), Ok(end)) = (i32::try_from(range.start), i32::try_from(range.end))
                {
                    buffer.apply_tag(
                        tag,
                        &buffer.iter_at_offset(start),
                        &buffer.iter_at_offset(end),
                    );
                }
            }
        }
        // GtkTextView defers scrolling to a mark until the layout is ready.
        if let Ok(offset) = i32::try_from(rows.first_change) {
            buffer.place_cursor(&buffer.iter_at_offset(offset));
            view.scroll_to_mark(&buffer.get_insert(), 0.0, true, 0.0, 0.25);
        }
    };
    render("");
    search.connect_search_changed(move |entry| render(&entry.text()));
    pane
}

pub fn show_diff(parent: &impl IsA<gtk::Window>, document: Document, diff: &TextDiff) {
    let (title, previous, new) = match document {
        Document::Rules => ("Rule Differences", "Previous Rules", "New Rules"),
        Document::Config => ("Config Differences", "Previous Config", "New Config"),
        Document::Filter => ("Trust Filter Differences", "Previous Filter", "New Filter"),
    };
    let panes = gtk::Box::builder()
        .homogeneous(true)
        .spacing(12)
        .vexpand(true)
        .build();
    panes.append(&diff_pane(previous, diff, Side::Previous));
    panes.append(&diff_pane(new, diff, Side::New));
    let close = gtk::Button::builder()
        .label(crate::strings::ok())
        .halign(gtk::Align::End)
        .action_name("window.close")
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();
    content.append(&panes);
    content.append(&close);
    let window = gtk::Window::builder()
        .title(tr(title))
        .transient_for(parent)
        .modal(true)
        .destroy_with_parent(true)
        .default_width(940)
        .default_height(600)
        .child(&content)
        .focus_widget(&close)
        .build();
    crate::dialogs::close_on_escape(&window);
    window.present();
}

fn seconds_left(seconds: u32, elapsed: Duration) -> u32 {
    seconds.saturating_sub(u32::try_from(elapsed.as_secs()).unwrap_or(u32::MAX))
}

/// "Keep these changes?" with a countdown; resolves to `true` to keep. Closing
/// the window or letting the countdown run out reverts, as in the Python UI.
pub async fn keep_changes(parent: &impl IsA<gtk::Window>, seconds: u32) -> bool {
    let countdown = gtk::Label::builder().xalign(0.0).build();
    let set_countdown = {
        let countdown = countdown.clone();
        move |left: u32| {
            countdown.set_text(
                &tr("Reverting to previous settings in {i+1} seconds")
                    .replace("{i+1}", &left.to_string()),
            )
        }
    };
    set_countdown(seconds);

    let title = gtk::Label::builder()
        .label(tr("Keep these changes?"))
        .xalign(0.0)
        .css_classes(["title-3"])
        .build();
    let no = gtk::Button::with_label(&tr("No"));
    let yes = gtk::Button::builder()
        .label(tr("Yes"))
        .css_classes(["suggested-action"])
        .build();
    let buttons = gtk::Box::builder()
        .spacing(6)
        .halign(gtk::Align::End)
        .build();
    buttons.append(&no);
    buttons.append(&yes);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_start(16)
        .margin_end(16)
        .margin_top(16)
        .margin_bottom(16)
        .build();
    content.append(&title);
    content.append(&countdown);
    content.append(&buttons);

    let window = gtk::Window::builder()
        .title(tr("Keep these changes?"))
        .transient_for(parent)
        .modal(true)
        .resizable(false)
        .child(&content)
        .default_widget(&yes)
        .build();
    crate::dialogs::close_on_escape(&window);

    // A delayed main-loop tick must not extend the Keep deadline. Check it
    // again on the affirmative action in case that event beats the timer.
    let start = Instant::now();
    let left = move || seconds_left(seconds, start.elapsed());
    let (tx, rx) = async_channel::bounded::<bool>(1);
    let send = tx.clone();
    yes.connect_clicked(move |_| {
        let _ = send.try_send(left() > 0);
    });
    let send = tx.clone();
    no.connect_clicked(move |_| {
        let _ = send.try_send(false);
    });
    let send = tx.clone();
    window.connect_close_request(move |_| {
        let _ = send.try_send(false);
        glib::Propagation::Stop
    });

    window.present();
    let timer = glib::timeout_add_local(Duration::from_secs(1), move || {
        let remaining = left();
        if remaining == 0 {
            let _ = tx.try_send(false);
        } else {
            set_countdown(remaining);
        }
        glib::ControlFlow::Continue
    });
    let keep = rx.recv().await.unwrap_or(false);
    timer.remove();
    window.destroy();
    keep
}

#[cfg(test)]
mod tests {
    use super::{glade_text, seconds_left, Duration, REVERT_SECONDS};

    #[test]
    fn delayed_ticks_do_not_extend_the_revert_deadline() {
        assert_eq!(REVERT_SECONDS, 30);
        for (millis, left) in [(0, 30), (8500, 22), (29999, 1), (30000, 0), (61000, 0)] {
            assert_eq!(
                seconds_left(REVERT_SECONDS, Duration::from_millis(millis)),
                left
            );
        }
    }

    #[test]
    fn glade_text_normalizes_indentation() {
        assert_eq!(
            glade_text("Are you sure\n                  to the fapolicyd?\n                "),
            "Are you sure\nto the fapolicyd?"
        );
    }
}
