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

//! Tool > Trust: the trust database admin page, replacing `database_admin_page.py`.

mod admin;
pub(crate) mod details;
mod list;
mod row;

use gtk::prelude::*;

use crate::i18n::tr;
use crate::page::{Page, PageContext};
use crate::toolbar::{ActionGroups, UiAction};
use crate::trust::TrustKind;

pub use admin::TrustAdmin;

/// Notebook with the system and ancillary trust tabs.
pub struct DatabaseAdminPage {
    notebook: gtk::Notebook,
    ctx: PageContext,
}

impl DatabaseAdminPage {
    pub fn new(ctx: &PageContext) -> DatabaseAdminPage {
        let notebook = gtk::Notebook::new();
        notebook.set_vexpand(true);

        let system = TrustAdmin::new(TrustKind::System, ctx);
        let ancillary = TrustAdmin::new(TrustKind::Ancillary, ctx);
        notebook.append_page(
            &system,
            Some(&gtk::Label::new(Some(&tr("System Trust Database")))),
        );
        notebook.append_page(
            &ancillary,
            Some(&gtk::Label::new(Some(&tr("Ancillary Trust Database")))),
        );
        // the ancillary tab is the one people edit, so it opens first
        notebook.set_current_page(Some(1));

        DatabaseAdminPage {
            notebook,
            ctx: ctx.clone(),
        }
    }
}

impl Page for DatabaseAdminPage {
    fn widget(&self) -> gtk::Widget {
        self.notebook.clone().upcast()
    }

    /// Re-run both trust checks. The Python page re-checked every time it was
    /// opened; here results are kept in the store and refreshed on demand.
    fn actions(&self) -> ActionGroups {
        let trust = self.ctx.trust.clone();
        let refresh = UiAction::new(
            tr("Refresh"),
            tr("Re-check trust against the file system"),
            "view-refresh",
            move || trust.check_all(),
        );
        ActionGroups::new().with_group("trust", [refresh])
    }
}
