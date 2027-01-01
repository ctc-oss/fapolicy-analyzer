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

//! A read-only tree of labelled rows (GtkTreeListModel + GtkListView), used by
//! the Rules View and the Status Information panes in place of GtkTreeStore
//! views, plus the Status Information rows (`editor_status_info.py`).
//!
//! Expanded/collapsed state is remembered by row key across re-renders, as the
//! Python views did with their "collapsed" column.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::i18n::tr;
use crate::rules::Severity;

/// Contents of one row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeData {
    pub label: String,
    /// Optional text in a leading column (the rule id).
    pub prefix: String,
    /// Style classes for the label (see resources/css/rules.css).
    pub css_classes: Vec<&'static str>,
    /// Stable identity for remembering expansion, e.g. "origin:a.rules", "rule:12".
    pub key: String,
    /// Rule id for rows that belong to a rule (for highlighting).
    pub rule_id: Option<usize>,
}

mod node {
    use super::*;

    #[derive(Default)]
    pub struct TreeNode {
        pub(super) data: OnceCell<NodeData>,
        pub(super) children: OnceCell<Vec<super::TreeNode>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TreeNode {
        const NAME: &'static str = "FapolicyTreeNode";
        type Type = super::TreeNode;
    }

    impl ObjectImpl for TreeNode {}
}

glib::wrapper! {
    pub struct TreeNode(ObjectSubclass<node::TreeNode>);
}

impl TreeNode {
    pub fn new(data: NodeData, children: Vec<TreeNode>) -> TreeNode {
        let node: TreeNode = glib::Object::new();
        let _ = node.imp().data.set(data);
        let _ = node.imp().children.set(children);
        node
    }

    pub fn data(&self) -> &NodeData {
        self.imp()
            .data
            .get()
            .expect("TreeNode is always constructed through TreeNode::new")
    }

    pub(crate) fn children(&self) -> &[TreeNode] {
        self.imp()
            .children
            .get()
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
}

/// Which rows start expanded the first time their key is seen.
pub type DefaultExpanded = fn(&NodeData) -> bool;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct TreeList {
        pub(super) list: OnceCell<gtk::ListView>,
        pub(super) selection: OnceCell<gtk::SingleSelection>,
        pub(super) default_expanded: OnceCell<DefaultExpanded>,
        /// Keys of expandable rows currently expanded.
        pub(super) expanded: RefCell<HashSet<String>>,
        /// Keys of expandable rows the user has seen (their state is remembered).
        pub(super) seen: RefCell<HashSet<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TreeList {
        const NAME: &'static str = "FapolicyTreeList";
        type Type = super::TreeList;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for TreeList {
        fn dispose(&self) {
            crate::widget::unparent_children(&*self.obj());
        }
    }

    impl WidgetImpl for TreeList {}
}

glib::wrapper! {
    pub struct TreeList(ObjectSubclass<imp::TreeList>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TreeList {
    pub fn new(default_expanded: DefaultExpanded) -> TreeList {
        let tree: TreeList = glib::Object::builder()
            .property("vexpand", true)
            .property("hexpand", true)
            .build();
        let _ = tree.imp().default_expanded.set(default_expanded);

        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let prefix = gtk::Label::builder()
                .xalign(1.0)
                .width_chars(4)
                .css_classes(["tree-prefix"])
                .build();
            let label = gtk::Label::builder().xalign(0.0).hexpand(true).build();
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&prefix);
            row.append(&label);
            let expander = gtk::TreeExpander::builder().child(&row).build();
            item.set_child(Some(&expander));
        });
        factory.connect_bind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let Some(row) = item.item().and_downcast::<gtk::TreeListRow>() else {
                return;
            };
            let Some(node) = row.item().and_downcast::<TreeNode>() else {
                return;
            };
            let Some(expander) = item.child().and_downcast::<gtk::TreeExpander>() else {
                return;
            };
            expander.set_list_row(Some(&row));
            let Some(content) = expander.child().and_downcast::<gtk::Box>() else {
                return;
            };
            let data = node.data();
            if let Some(prefix) = content.first_child().and_downcast::<gtk::Label>() {
                prefix.set_text(&data.prefix);
                prefix.set_visible(!data.prefix.is_empty());
                if let Some(label) = prefix.next_sibling().and_downcast::<gtk::Label>() {
                    label.set_text(&data.label);
                    label.set_css_classes(&data.css_classes);
                    // the prefix shares the row's color and weight
                    let mut classes = data.css_classes.clone();
                    classes.push("tree-prefix");
                    prefix.set_css_classes(&classes);
                }
            }
        });

        let selection = gtk::SingleSelection::builder()
            .autoselect(false)
            .can_unselect(true)
            .build();
        let list = gtk::ListView::builder()
            .model(&selection)
            .factory(&factory)
            .css_classes(["rules-tree"])
            .build();
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&list)
            .vexpand(true)
            .hexpand(true)
            .build();
        scrolled.set_parent(&tree);
        let _ = tree.imp().list.set(list);
        let _ = tree.imp().selection.set(selection);
        tree
    }

    fn selection(&self) -> &gtk::SingleSelection {
        self.imp().selection.get().expect("set up in TreeList::new")
    }

    fn model(&self) -> Option<gtk::TreeListModel> {
        self.selection()
            .model()
            .and_downcast::<gtk::TreeListModel>()
    }

    /// Replace the rows, keeping the expanded/collapsed state of known keys.
    pub fn set_roots(&self, roots: Vec<TreeNode>) {
        self.remember_expansion();

        let store = gio::ListStore::new::<TreeNode>();
        store.extend_from_slice(&roots);
        let model = gtk::TreeListModel::new(store, false, false, |item| {
            let node = item.downcast_ref::<TreeNode>()?;
            if node.children().is_empty() {
                return None;
            }
            let children = gio::ListStore::new::<TreeNode>();
            children.extend_from_slice(node.children());
            Some(children.upcast())
        });
        self.selection().set_model(Some(&model));
        self.restore_expansion(&model);
    }

    /// Record the state of every visible expandable row.
    fn remember_expansion(&self) {
        let Some(model) = self.model() else {
            return;
        };
        let imp = self.imp();
        let mut expanded = imp.expanded.borrow_mut();
        let mut seen = imp.seen.borrow_mut();
        for position in 0..model.n_items() {
            let Some(row) = model.row(position) else {
                continue;
            };
            if !row.is_expandable() {
                continue;
            }
            let Some(node) = row.item().and_downcast::<TreeNode>() else {
                continue;
            };
            let key = node.data().key.clone();
            if row.is_expanded() {
                expanded.insert(key.clone());
            } else {
                expanded.remove(&key);
            }
            seen.insert(key);
        }
    }

    fn should_expand(&self, data: &NodeData) -> bool {
        let imp = self.imp();
        if imp.seen.borrow().contains(&data.key) {
            imp.expanded.borrow().contains(&data.key)
        } else {
            imp.default_expanded.get().is_some_and(|f| f(data))
        }
    }

    fn restore_expansion(&self, model: &gtk::TreeListModel) {
        // Expanding a row inserts its children right after it, so walking
        // forward visits them too.
        let mut position = 0;
        while position < model.n_items() {
            if let Some(row) = model.row(position) {
                if let Some(node) = row.item().and_downcast::<TreeNode>() {
                    if row.is_expandable() && self.should_expand(node.data()) {
                        row.set_expanded(true);
                    }
                }
            }
            position += 1;
        }
    }

    /// Select and scroll to the first row of a rule, expanding its parents.
    /// Returns whether the rule was found.
    pub fn highlight_rule(&self, rule_id: usize) -> bool {
        let Some(model) = self.model() else {
            return false;
        };
        let mut position = 0;
        while position < model.n_items() {
            if let Some(row) = model.row(position) {
                if let Some(node) = row.item().and_downcast::<TreeNode>() {
                    let data = node.data();
                    if data.rule_id == Some(rule_id) {
                        self.selection().set_selected(position);
                        if let Some(list) = self.imp().list.get() {
                            list.scroll_to(position, gtk::ListScrollFlags::SELECT, None);
                        }
                        return true;
                    }
                    // look inside collapsed containers that hold the rule
                    if row.is_expandable()
                        && !row.is_expanded()
                        && node
                            .children()
                            .iter()
                            .any(|c| c.data().rule_id == Some(rule_id))
                    {
                        row.set_expanded(true);
                    }
                }
            }
            position += 1;
        }
        false
    }
}

/// The three severity groups of a Status Information pane, each with its message
/// lines. `error_header` names what was invalid ("invalid rule(s) found");
/// `key` keeps each pane's expansion state separate.
pub fn status_nodes(
    groups: Vec<(Severity, Vec<String>)>,
    error_header: &str,
    key: &str,
) -> Vec<TreeNode> {
    groups
        .into_iter()
        .map(|(severity, lines)| {
            let class = if lines.is_empty() {
                "rule-normal"
            } else {
                match severity {
                    Severity::Error => "rule-error",
                    Severity::Warning => "rule-warning",
                    Severity::Info => "rule-info",
                }
            };
            let header = match severity {
                Severity::Error => error_header.to_string(),
                Severity::Warning => tr("warning(s) found"),
                Severity::Info => tr("informational message(s)"),
            };
            let children = lines
                .into_iter()
                .enumerate()
                .map(|(i, line)| {
                    TreeNode::new(
                        NodeData {
                            key: format!("{key}-line:{}:{i}:{line}", severity.letter()),
                            label: line,
                            css_classes: vec![class],
                            ..NodeData::default()
                        },
                        Vec::new(),
                    )
                })
                .collect::<Vec<_>>();
            TreeNode::new(
                NodeData {
                    label: format!("{} {header}", children.len()),
                    css_classes: vec![class],
                    key: format!("{key}:{}", severity.letter()),
                    ..NodeData::default()
                },
                children,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_groups() {
        let nodes = status_nodes(
            vec![
                (Severity::Error, vec!["Invalid: a=b".into()]),
                (Severity::Warning, vec![]),
                (Severity::Info, vec![]),
            ],
            "invalid config(s) found",
            "status",
        );
        assert_eq!(nodes[0].data().label, "1 invalid config(s) found");
        assert_eq!(nodes[0].data().css_classes, vec!["rule-error"]);
        assert_eq!(nodes[0].children()[0].data().label, "Invalid: a=b");
        assert_eq!(nodes[1].data().label, "0 warning(s) found");
        assert_eq!(nodes[1].data().css_classes, vec!["rule-normal"]);
    }
}
