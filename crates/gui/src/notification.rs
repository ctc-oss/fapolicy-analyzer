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

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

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
            imp.revealer.set_reveal_child(false);
            return;
        };

        for kind in NotificationKind::ALL {
            imp.container.remove_css_class(kind.css_class());
        }
        imp.container.add_css_class(item.kind.css_class());
        imp.message.set_label(&item.text);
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

    /// Remove the shown notification from the store; the next one (if any) appears.
    fn dismiss(&self) {
        let imp = self.imp();
        if let (Some(store), Some(id)) = (imp.store.get(), imp.showing.get()) {
            store.dispatch(Action::RemoveNotification(id));
        }
    }
}
