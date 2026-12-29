# Copyright Concurrent Technologies Corporation 2021
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.

from locale import gettext as _

import gi
from fapolicy_analyzer.events import Events

from fapolicy_analyzer.ui import strings
from fapolicy_analyzer.ui.file_chooser_dialog import FileChooserDialog
from fapolicy_analyzer.ui.ui_widget import UIBuilderWidget

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


class AddFileButton(UIBuilderWidget, Events):
    __events__ = ["files_added"]

    def __init__(self):
        UIBuilderWidget.__init__(self)
        Events.__init__(self)
        self.fragments = None
        self.dialog = self.get_object("fileChooserDialog")

    def addFileButton_clicked(self, *args):
        fcd = FileChooserDialog(
            title=strings.ADD_FILE_LABEL,
            parent=self.get_ref().get_toplevel(),
            action_button=Gtk.STOCK_ADD,
        )
        if self.fragments is not None:
            box = Gtk.Box(spacing=8)
            box.pack_start(Gtk.Label(label=_("Trust destination")), False, False, 0)
            choice = Gtk.ComboBoxText.new_with_entry()
            choice.append_text(_("Primary trust file"))
            for name in self.fragments:
                choice.append_text(name)
            choice.set_active(0)
            choice.set_tooltip_text(_("Select a file or enter a new name in trust.d"))
            box.pack_start(choice, True, True, 0)
            box.show_all()
            fcd.set_extra_widget(box)
        # Validate the entire selection in the transactional Rust changeset.
        files = fcd.get_filenames()
        if files:
            if self.fragments is None:
                self.files_added(files)
            else:
                name = "" if choice.get_active() == 0 else choice.get_active_text()
                if name or choice.get_active() == 0:
                    self.files_added(files, name)
        fcd.destroy()
