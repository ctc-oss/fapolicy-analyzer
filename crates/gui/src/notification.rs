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

//! In-window toast, replacing `notification.py`.
//!
//! Shows the oldest notification in the store. Non-error notifications dismiss
//! themselves after [`AUTO_DISMISS`]; errors stay until closed.

use std::time::Duration;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};

use crate::store::{Action, Notification as Item, NotificationKind, Store};

/// Python MainWindow created its toaster with `timer_duration=5`.
pub const AUTO_DISMISS: Duration = Duration::from_secs(5);

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;
    use crate::store::{NotificationId, Subscription};

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(file = "../resources/ui/notification.ui")]
    pub struct Notification {
        #[template_child]
        pub(super) revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub(super) container: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) message: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) message_scroll: TemplateChild<gtk::ScrolledWindow>,
        /// A weak reference never keeps an old page alive after navigation.
        pub(super) return_focus: glib::WeakRef<gtk::Widget>,

        pub(super) store: OnceCell<Store>,
        pub(super) subscription: RefCell<Option<Subscription>>,
        /// The notification currently shown, so close removes the right one.
        pub(super) showing: Cell<Option<NotificationId>>,
        /// Bumped on every change; a timer only fires if it still matches.
        pub(super) generation: Cell<u64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Notification {
        const NAME: &'static str = "FapolicyNotification";
        type Type = super::Notification;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_accessible_role(gtk::AccessibleRole::Status);
            klass.bind_template();
            klass.bind_template_callbacks();
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl Notification {
        #[template_callback]
        fn on_close_clicked(&self) {
            self.obj().dismiss();
        }
    }

    impl ObjectImpl for Notification {
        fn dispose(&self) {
            self.subscription.take();
            self.dispose_template();
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for Notification {}
}

glib::wrapper! {
    pub struct Notification(ObjectSubclass<imp::Notification>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Notification {
    /// Start showing notifications from `store`. Call once.
    pub fn bind(&self, store: &Store) {
        let imp = self.imp();
        if imp.store.set(store.clone()).is_err() {
            log::warn!("notification widget bound twice");
            return;
        }
        // Long paths and hashes should wrap without introducing apparent
        // punctuation, as in Python's configure_literal_label.
        let attrs = pango::AttrList::new();
        attrs.insert(pango::AttrInt::new_insert_hyphens(false));
        imp.message.set_attributes(Some(&attrs));

        if let Some(window) = self.root().and_downcast::<gtk::Window>() {
            let this = self.downgrade();
            window.connect_focus_widget_notify(move |window| {
                if let (Some(this), Some(focus)) = (this.upgrade(), GtkWindowExt::focus(window)) {
                    if !focus.is_ancestor(&this) {
                        this.imp().return_focus.set(Some(&focus));
                    }
                }
            });
        }

        let this = self.downgrade();
        let subscription = store.select(
            |state| state.notifications.front().cloned(),
            move |first| {
                if let Some(this) = this.upgrade() {
                    this.show_item(first.as_ref());
                }
            },
        );
        imp.subscription.replace(Some(subscription));
    }

    fn show_item(&self, item: Option<&Item>) {
        let imp = self.imp();
        let generation = imp.generation.get() + 1;
        imp.generation.set(generation);
        imp.showing.set(item.map(|i| i.id));

        let Some(item) = item else {
            // Keyboard dismissal after copying a message should return to
            // the editor. Leave focus alone if the reader has moved on.
            if let (Some(root), Some(target)) = (self.root(), imp.return_focus.upgrade()) {
                if root.focus().is_some_and(|focus| focus.is_ancestor(self))
                    && target.root().as_ref() == Some(&root)
                {
                    target.grab_focus();
                }
            }
            imp.revealer.set_reveal_child(false);
            return;
        };

        for kind in NotificationKind::ALL {
            imp.container.remove_css_class(kind.css_class());
        }
        imp.container.add_css_class(item.kind.css_class());
        imp.message.set_text(&item.text.replace('\0', "�"));
        // select() observes just the front item. Queuing a second message
        // cannot reset the scroll position of the one being read.
        imp.message.select_region(0, 0);
        imp.message_scroll.vadjustment().set_value(0.0);
        imp.revealer.set_reveal_child(true);

        if item.kind.auto_dismiss() {
            let this = self.downgrade();
            glib::timeout_add_local_once(AUTO_DISMISS, move || {
                if let Some(this) = this.upgrade() {
                    if this.imp().generation.get() == generation {
                        this.dismiss();
                    }
                }
            });
        }
    }

    /// Invoked by the window only after the focused control has had a
    /// chance to handle Escape (for example to cancel an active search).
    pub(crate) fn dismiss_key(&self) -> glib::Propagation {
        if self.imp().showing.get().is_none() {
            return glib::Propagation::Proceed;
        }
        self.dismiss();
        glib::Propagation::Stop
    }

    /// Remove the shown notification from the store; the next one (if any) appears.
    fn dismiss(&self) {
        let imp = self.imp();
        if let (Some(store), Some(id)) = (imp.store.get(), imp.showing.get()) {
            store.dispatch(Action::RemoveNotification(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_errors_require_manual_dismissal() {
        assert_eq!(AUTO_DISMISS.as_millis(), 5_000);
        for kind in NotificationKind::ALL {
            assert_eq!(kind.auto_dismiss(), kind != NotificationKind::Error);
        }
    }

    #[test]
    fn queued_identical_messages_only_replace_the_front_on_dismissal() {
        let store = Store::new();
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = seen.clone();
        let _subscription = store.select(
            |state| state.notifications.front().cloned(),
            move |item| {
                observed
                    .borrow_mut()
                    .push(item.as_ref().map(|note| note.id))
            },
        );
        let first = store
            .notify_user("Repeated", NotificationKind::Error)
            .unwrap();
        let next = store
            .notify_user("Repeated", NotificationKind::Error)
            .unwrap();
        assert_ne!(first, next);
        assert_eq!(*seen.borrow(), [None, Some(first)]);
        store.dispatch(Action::RemoveNotification(first));
        store.dispatch(Action::RemoveNotification(first));
        store.dispatch(Action::RemoveNotification(next));
        assert_eq!(*seen.borrow(), [None, Some(first), Some(next), None]);
    }
}
