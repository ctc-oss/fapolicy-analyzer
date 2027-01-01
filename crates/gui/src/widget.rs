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

//! Helpers for custom widgets.

use gtk::prelude::*;

/// Unparent every child of a custom (non-container) widget. Call from `dispose`.
///
/// `dispose_template()` only releases template children bound with an `id`; an
/// unnamed top-level child would stay parented and leak with its whole subtree
/// (GTK warns "Finalizing ..., but it still has children left").
pub fn unparent_children(widget: &impl IsA<gtk::Widget>) {
    while let Some(child) = widget.first_child() {
        child.unparent();
    }
}
