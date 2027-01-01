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

//! Page toolbar, replacing `action_toolbar.py` and `UIAction` / `UIPage.merge_actions`.
//!
//! GTK4 removed GtkToolbar, so this is a box of flat buttons with the `toolbar`
//! style class, one separator between action groups.

use std::fmt;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

/// Decides whether a toolbar button is enabled.
pub type Sensitivity = Rc<dyn Fn() -> bool>;

/// A toolbar button definition.
#[derive(Clone)]
pub struct UiAction {
    pub name: String,
    pub tooltip: String,
    pub icon: String,
    pub on_activate: Rc<dyn Fn()>,
    /// Evaluated on rebuild and on every `refresh_sensitivity`.
    pub sensitive: Sensitivity,
}

impl UiAction {
    pub fn new(
        name: impl Into<String>,
        tooltip: impl Into<String>,
        icon: impl Into<String>,
        on_activate: impl Fn() + 'static,
    ) -> UiAction {
        UiAction {
            name: name.into(),
            tooltip: tooltip.into(),
            icon: icon.into(),
            on_activate: Rc::new(on_activate),
            sensitive: Rc::new(|| true),
        }
    }

    pub fn with_sensitivity(mut self, sensitive: impl Fn() -> bool + 'static) -> UiAction {
        self.sensitive = Rc::new(sensitive);
        self
    }
}

impl fmt::Debug for UiAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiAction")
            .field("name", &self.name)
            .field("icon", &self.icon)
            .finish_non_exhaustive()
    }
}

/// Named, ordered groups of actions.
#[derive(Clone, Debug, Default)]
pub struct ActionGroups(Vec<(String, Vec<UiAction>)>);

impl ActionGroups {
    pub fn new() -> ActionGroups {
        ActionGroups::default()
    }

    /// Append actions to a group, creating it at the end if needed.
    pub fn with_group(mut self, name: &str, actions: impl IntoIterator<Item = UiAction>) -> Self {
        self.extend_group(name, actions);
        self
    }

    fn extend_group(&mut self, name: &str, actions: impl IntoIterator<Item = UiAction>) {
        match self.0.iter_mut().find(|(group, _)| group == name) {
            Some((_, existing)) => existing.extend(actions),
            None => self
                .0
                .push((name.to_string(), actions.into_iter().collect())),
        }
    }

    /// `self` followed by `other`; groups with the same name are concatenated
    /// in place (same rules as `UIPage.merge_actions`).
    pub fn merge(&self, other: &ActionGroups) -> ActionGroups {
        let mut merged = self.clone();
        for (name, actions) in &other.0 {
            merged.extend_group(name, actions.iter().cloned());
        }
        merged
    }

    pub fn groups(&self) -> impl Iterator<Item = (&str, &[UiAction])> {
        self.0
            .iter()
            .map(|(name, actions)| (name.as_str(), actions.as_slice()))
    }
}

mod imp {
    use std::cell::RefCell;

    use super::*;

    pub(super) struct ButtonBinding {
        pub(super) button: gtk::Button,
        pub(super) group: String,
        pub(super) name: String,
        pub(super) sensitive: Sensitivity,
    }

    #[derive(Default)]
    pub struct ActionToolbar {
        pub(super) buttons: RefCell<Vec<ButtonBinding>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ActionToolbar {
        const NAME: &'static str = "FapolicyActionToolbar";
        type Type = super::ActionToolbar;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BoxLayout>();
            klass.set_accessible_role(gtk::AccessibleRole::Toolbar);
        }
    }

    impl ObjectImpl for ActionToolbar {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.add_css_class("toolbar");
            if let Some(layout) = obj.layout_manager().and_downcast::<gtk::BoxLayout>() {
                layout.set_spacing(4);
            }
        }

        fn dispose(&self) {
            self.obj().remove_all();
        }
    }

    impl WidgetImpl for ActionToolbar {}
}

glib::wrapper! {
    pub struct ActionToolbar(ObjectSubclass<imp::ActionToolbar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for ActionToolbar {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl ActionToolbar {
    pub fn new() -> ActionToolbar {
        ActionToolbar::default()
    }

    /// Replace all buttons with the given groups.
    pub fn rebuild(&self, groups: &ActionGroups) {
        // The action being activated can synchronously replace its own
        // button (e.g. Stop while profiling from the Rules page). Clear
        // toolbar focus first so GTK never tries to traverse an unparented
        // button while a notification is visible. Preserve editor focus.
        let focused = self.root().and_then(|root| {
            let focus = root.focus()?;
            if !focus.is_ancestor(self) {
                return None;
            }
            let previous = self
                .imp()
                .buttons
                .borrow()
                .iter()
                .find(|b| b.button == focus)
                .map(|b| (b.group.clone(), b.name.clone()));
            root.set_focus(gtk::Widget::NONE);
            previous
        });
        self.remove_all();
        let mut buttons = Vec::new();
        for (index, (group, actions)) in groups.groups().enumerate() {
            if index > 0 {
                gtk::Separator::new(gtk::Orientation::Vertical).set_parent(self);
            }
            for action in actions {
                let button = self.create_button(action);
                button.set_parent(self);
                buttons.push(imp::ButtonBinding {
                    button,
                    group: group.to_owned(),
                    name: action.name.clone(),
                    sensitive: Rc::clone(&action.sensitive),
                });
            }
        }
        let restore = focused.and_then(|(group, name)| {
            buttons
                .iter()
                .find(|b| b.group == group && b.name == name && b.button.is_sensitive())
                .map(|b| b.button.clone())
        });
        self.imp().buttons.replace(buttons);
        if let Some(button) = restore {
            button.grab_focus();
        }
    }

    /// Re-evaluate every button's sensitivity.
    pub fn refresh_sensitivity(&self) {
        for binding in self.imp().buttons.borrow().iter() {
            binding.button.set_sensitive((binding.sensitive)());
        }
    }

    fn remove_all(&self) {
        self.imp().buttons.borrow_mut().clear();
        while let Some(child) = self.first_child() {
            child.unparent();
        }
    }

    fn create_button(&self, action: &UiAction) -> gtk::Button {
        // Icon above label, like a GTK3 toolbar in "both" style.
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        let theme = gtk::IconTheme::for_display(&self.display());
        if let Some(icon) = toolbar_icon(&action.icon, |name| theme.has_icon(name)) {
            content.append(&gtk::Image::from_icon_name(&icon));
        }
        content.append(&gtk::Label::new(Some(&action.name)));

        let button = gtk::Button::builder()
            .child(&content)
            .tooltip_text(&action.tooltip)
            .sensitive((action.sensitive)())
            .has_frame(false)
            .build();
        let on_activate = Rc::clone(&action.on_activate);
        button.connect_clicked(move |_| on_activate());
        button
    }
}

/// Keep the original artwork where available. Recent Adwaita versions
/// ship many of these actions only as symbolic icons.
fn toolbar_icon(icon: &str, has_icon: impl Fn(&str) -> bool) -> Option<String> {
    if has_icon(icon) {
        return Some(icon.to_owned());
    }
    if !icon.ends_with("-symbolic") {
        let symbolic = format!("{icon}-symbolic");
        if has_icon(&symbolic) {
            return Some(symbolic);
        }
    }
    if icon == "system-software-update" && has_icon("software-update-available-symbolic") {
        return Some("software-update-available-symbolic".to_owned());
    }
    log::warn!("No toolbar icon available for {icon}");
    has_icon("image-missing").then(|| "image-missing".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_prefers_original_then_symbolic_artwork() {
        assert_eq!(
            toolbar_icon("edit-clear", |_| true).as_deref(),
            Some("edit-clear")
        );
        for name in [
            "edit-clear",
            "view-refresh",
            "applications-science",
            "emblem-default",
            "media-seek-forward",
        ] {
            let symbolic = format!("{name}-symbolic");
            assert_eq!(toolbar_icon(name, |i| i == symbolic), Some(symbolic));
        }
        let update = "software-update-available-symbolic";
        assert_eq!(
            toolbar_icon("system-software-update", |i| i == update).as_deref(),
            Some(update)
        );
    }

    #[test]
    fn toolbar_degrades_to_placeholder_then_text() {
        assert_eq!(
            toolbar_icon("unknown", |i| i == "image-missing").as_deref(),
            Some("image-missing")
        );
        assert_eq!(
            toolbar_icon("unknown-symbolic", |i| i == "unknown-symbolic-symbolic"),
            None
        );
    }

    fn action(name: &str) -> UiAction {
        UiAction::new(name, "", "", || {})
    }

    fn names(groups: &ActionGroups) -> Vec<(String, Vec<String>)> {
        groups
            .groups()
            .map(|(g, a)| (g.to_string(), a.iter().map(|a| a.name.clone()).collect()))
            .collect()
    }

    #[test]
    fn merge_concatenates_matching_groups() {
        let base = ActionGroups::new().with_group("actions", [action("Deploy")]);
        let page = ActionGroups::new()
            .with_group("actions", [action("Refresh")])
            .with_group("rules", [action("Validate"), action("Save")]);

        assert_eq!(
            names(&base.merge(&page)),
            vec![
                ("actions".into(), vec!["Deploy".into(), "Refresh".into()]),
                ("rules".into(), vec!["Validate".into(), "Save".into()]),
            ]
        );
    }

    #[test]
    fn merge_leaves_inputs_untouched() {
        let base = ActionGroups::new().with_group("actions", [action("Deploy")]);
        let _ = base.merge(&ActionGroups::new().with_group("actions", [action("Refresh")]));
        assert_eq!(
            names(&base),
            vec![("actions".into(), vec!["Deploy".into()])]
        );
    }
}
