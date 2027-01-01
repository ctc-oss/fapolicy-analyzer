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

//! "Rules View" (rules_list_view.py) and "Status Information"
//! (rules_status_info.py / editor_status_info.py).

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;

use crate::i18n::tr;
use crate::pages::tree::{self, NodeData, TreeList, TreeNode};
use crate::rules::{RuleItem, Severity};
use crate::textdoc::{status_lines, Diagnostic};

fn rule_class(rule: &RuleItem) -> &'static str {
    match rule.worst() {
        Some(Severity::Error) => "rule-error",
        Some(Severity::Warning) => "rule-warning",
        Some(Severity::Info) => "rule-info",
        None => "rule-normal",
    }
}

fn message_class(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "msg-error",
        Severity::Warning => "msg-warning",
        Severity::Info => "msg-info",
    }
}

/// Origins (files) with their rules, and each rule's messages under it.
/// `query` keeps rules whose text or file name contains it (case-sensitive,
/// like the Python search).
pub fn rule_nodes(rules: &[RuleItem], query: &str) -> Vec<TreeNode> {
    let mut roots = Vec::new();
    let mut current: Option<(String, Vec<TreeNode>)> = None;

    let flush = |current: &mut Option<(String, Vec<TreeNode>)>, roots: &mut Vec<TreeNode>| {
        if let Some((origin, children)) = current.take() {
            if !children.is_empty() {
                roots.push(TreeNode::new(
                    NodeData {
                        label: format!("[{origin}]"),
                        css_classes: vec!["rule-origin"],
                        key: format!("origin:{origin}"),
                        ..NodeData::default()
                    },
                    children,
                ));
            }
        }
    };

    for rule in rules {
        if current.as_ref().is_none_or(|(o, _)| *o != rule.origin) {
            flush(&mut current, &mut roots);
            current = Some((rule.origin.clone(), Vec::new()));
        }
        if !query.is_empty() && !rule.text.contains(query) && !rule.origin.contains(query) {
            continue;
        }
        let messages = rule
            .messages
            .iter()
            .map(|(severity, message)| {
                TreeNode::new(
                    NodeData {
                        label: format!("[{}] {message}", severity.letter()),
                        css_classes: vec![message_class(*severity)],
                        key: format!("msg:{}:{message}", rule.id),
                        rule_id: Some(rule.id),
                        ..NodeData::default()
                    },
                    Vec::new(),
                )
            })
            .collect();
        if let Some((_, children)) = current.as_mut() {
            children.push(TreeNode::new(
                NodeData {
                    label: rule.text.clone(),
                    prefix: rule.id.to_string(),
                    css_classes: vec![rule_class(rule)],
                    key: format!("rule:{}", rule.id),
                    rule_id: Some(rule.id),
                },
                messages,
            ));
        }
    }
    flush(&mut current, &mut roots);
    roots
}

/// Policy diagnostics include sets even when every rule row is valid.
pub fn status_nodes(diagnostics: &[Diagnostic]) -> Vec<TreeNode> {
    tree::status_nodes(
        status_lines(diagnostics),
        &tr("rule syntax error(s)"),
        "status",
    )
}

/// Search box, rule tree and count (`RulesListView` on a `SearchableList`).
#[derive(Clone)]
pub struct RulesView {
    root: gtk::Box,
    tree: TreeList,
    rules: Rc<RefCell<Vec<RuleItem>>>,
    search: gtk::SearchEntry,
    count: gtk::Label,
}

impl RulesView {
    pub fn new() -> RulesView {
        // origins open, rules (and their messages) closed, as in the Python view
        let tree = TreeList::new(|data| data.key.starts_with("origin:"));
        let search = gtk::SearchEntry::builder().hexpand(true).build();
        let count = gtk::Label::builder()
            .xalign(0.0)
            .margin_start(6)
            .margin_top(2)
            .margin_bottom(2)
            .build();
        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(4)
            .margin_start(4)
            .margin_end(4)
            .margin_top(4)
            .margin_bottom(4)
            .build();
        root.append(&search);
        root.append(&tree);
        root.append(&gtk::Frame::builder().child(&count).build());

        let view = RulesView {
            root,
            tree,
            rules: Rc::default(),
            search,
            count,
        };
        // The search entry owns this closure. Capturing the entire view
        // would keep the entry, its parent and every policy row alive.
        let tree = view.tree.clone();
        let count = view.count.clone();
        let rules = Rc::clone(&view.rules);
        view.search.connect_search_changed(move |search| {
            Self::render_current(&tree, &count, &rules.borrow(), &search.text());
        });
        view
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    pub fn render(&self, rules: Vec<RuleItem>) {
        self.rules.replace(rules);
        Self::render_current(
            &self.tree,
            &self.count,
            &self.rules.borrow(),
            &self.search.text(),
        );
    }

    fn render_current(tree: &TreeList, count: &gtk::Label, rules: &[RuleItem], query: &str) {
        let nodes = rule_nodes(rules, query);
        let shown: usize = nodes.iter().map(|node| node.children().len()).sum();
        tree.set_roots(nodes);
        let noun = if shown == 1 { tr("Rule") } else { tr("Rules") };
        count.set_text(&format!("{shown} {noun}"));
    }

    pub fn highlight_rule(&self, rule_id: usize) -> bool {
        if !self.search.text().is_empty() {
            self.search.set_text("");
        }
        self.tree.highlight_rule(rule_id)
    }
}

impl Default for RulesView {
    fn default() -> Self {
        RulesView::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: usize, origin: &str, text: &str, messages: Vec<(Severity, &str)>) -> RuleItem {
        RuleItem {
            id,
            text: text.into(),
            origin: origin.into(),
            messages: messages
                .into_iter()
                .map(|(s, m)| (s, m.to_string()))
                .collect(),
        }
    }

    fn rules() -> Vec<RuleItem> {
        vec![
            rule(1, "a.rules", "allow perm=open all : all", vec![]),
            rule(2, "a.rules", "allow bogus", vec![(Severity::Error, "bad")]),
            rule(
                3,
                "b.rules",
                "deny perm=any all : all",
                vec![(Severity::Warning, "dup")],
            ),
        ]
    }

    #[test]
    fn groups_by_origin_with_messages() {
        let nodes = rule_nodes(&rules(), "");
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].data().label, "[a.rules]");
        let a_rules: Vec<_> = nodes[0]
            .children()
            .iter()
            .map(|n| n.data().clone())
            .collect();
        assert_eq!(a_rules.len(), 2);
        assert_eq!(a_rules[1].css_classes, vec!["rule-error"]);
        assert_eq!(nodes[0].children()[1].children()[0].data().label, "[e] bad");
        assert_eq!(
            nodes[1].children()[0].data().css_classes,
            vec!["rule-warning"]
        );
    }

    #[test]
    fn search_drops_empty_origins() {
        let nodes = rule_nodes(&rules(), "deny");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].data().label, "[b.rules]");
        assert_eq!(rule_nodes(&rules(), "b.rules").len(), 1);
    }

    #[test]
    fn status_counts() {
        let nodes = status_nodes(&[
            Diagnostic {
                severity: Severity::Error,
                message: "a.rules:4: bad set".into(),
                line: Some(4),
            },
            Diagnostic {
                severity: Severity::Warning,
                message: "rule 3: b.rules:1: dup".into(),
                line: Some(6),
            },
        ]);
        assert_eq!(nodes[0].data().label, "1 rule syntax error(s)");
        assert_eq!(nodes[1].data().label, "1 warning(s) found");
        assert_eq!(nodes[2].data().label, "0 informational message(s)");
        assert_eq!(nodes[2].data().css_classes, vec!["rule-normal"]);
        assert_eq!(nodes[0].children()[0].data().label, "a.rules:4: bad set");
    }
}
