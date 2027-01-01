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

    #[derive(Default)]
    pub struct ActionToolbar {
        pub(super) buttons: RefCell<Vec<(gtk::Button, Sensitivity)>>,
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
        self.remove_all();
        let mut buttons = Vec::new();
        for (index, (_, actions)) in groups.groups().enumerate() {
            if index > 0 {
                gtk::Separator::new(gtk::Orientation::Vertical).set_parent(self);
            }
            for action in actions {
                let button = self.create_button(action);
                button.set_parent(self);
                buttons.push((button, Rc::clone(&action.sensitive)));
            }
        }
        self.imp().buttons.replace(buttons);
    }

    /// Re-evaluate every button's sensitivity.
    pub fn refresh_sensitivity(&self) {
        for (button, sensitive) in self.imp().buttons.borrow().iter() {
            button.set_sensitive(sensitive());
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
        if let Some(icon) = self.lookup_icon(&action.icon) {
            content.append(&gtk::Image::from_icon_name(icon));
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

    /// The icon if the theme has it, else `image-missing`, else none (text only).
    fn lookup_icon<'a>(&self, icon: &'a str) -> Option<&'a str> {
        let theme = gtk::IconTheme::for_display(&self.display());
        if theme.has_icon(icon) {
            return Some(icon);
        }
        log::warn!("Unable to load image {icon} falling back to 'image-missing' icon.");
        theme.has_icon("image-missing").then_some("image-missing")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
