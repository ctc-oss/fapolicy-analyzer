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

import logging
from locale import gettext as _
from typing import Sequence

import gi

import fapolicy_analyzer.ui.strings as strings
from fapolicy_analyzer.ui.actions import (
    NotificationType,
    add_notification,
    apply_changesets,
    request_ancillary_trust,
)
from fapolicy_analyzer.ui.ancillary_trust_file_list import AncillaryTrustFileList
from fapolicy_analyzer.ui.changeset_wrapper import Changeset, TrustChangeset
from fapolicy_analyzer.ui.remove_deleted_dialog import RemoveDeletedDialog
from fapolicy_analyzer.ui.store import dispatch, get_system_feature
from fapolicy_analyzer.ui.trust_file_details import (
    TrustFileDetails,
    has_check,
    is_missing,
)
from fapolicy_analyzer.ui.ui_widget import UIConnectedWidget

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


class AncillaryTrustDatabaseAdmin(UIConnectedWidget):
    def __init__(self):
        super().__init__(get_system_feature(), on_next=self.on_next_system)
        self._changesets: Sequence[Changeset] = []
        self.__loading = False
        self.__loading_timestamp = None
        self.__loading_percent = -1
        self._selection = []
        self._read_only = False
        self.source_error = Gtk.Label(xalign=0, selectable=True, wrap=True)
        self.source_error.set_max_width_chars(45)
        self.source_error.set_no_show_all(True)
        self.get_object("leftBox").pack_start(self.source_error, False, False, 4)

        self.trust_file_list = AncillaryTrustFileList(trust_func=self.__load_trust)
        self.trust_file_list.trust_selection_changed += self.on_trust_selection_changed
        self.trust_file_list.files_added += self.on_files_added
        self.trust_file_list.files_deleted += self.on_files_deleted
        self.get_object("leftBox").pack_start(
            self.trust_file_list.get_ref(), True, True, 0
        )

        self.trustFileDetails = TrustFileDetails()
        self.get_object("rightBox").pack_start(
            self.trustFileDetails.get_ref(), True, True, 0
        )

    def __load_trust(self):
        self.__loading = True
        self.__loading_percent = -1
        dispatch(request_ancillary_trust())

    def __apply_changeset(self, changeset):
        if not self._read_only:
            dispatch(apply_changesets(changeset))

    def add_trusted_files(self, *files, destination=None):
        changeset = TrustChangeset()
        for file in files:
            changeset.add(file, destination)
        self.__apply_changeset(changeset)

    def delete_trusted_files(self, *files):
        changeset = TrustChangeset()
        for file in files:
            changeset.delete(file)
        self.__apply_changeset(changeset)

    def _can_trust(self):
        return (
            not self._read_only
            and bool(self._selection)
            and all(has_check(t, "D") for t in self._selection)
        )

    def _can_untrust(self):
        return (
            not self._read_only
            and bool(self._selection)
            and all(has_check(t, "T") or is_missing(t) for t in self._selection)
        )

    def on_trust_selection_changed(self, trusts):
        self._selection = trusts or []
        self.get_object("trustBtn").set_sensitive(self._can_trust())
        self.get_object("untrustBtn").set_sensitive(self._can_untrust())
        if trusts:
            self.trustFileDetails.render(trusts[-1], "at")
        else:
            self.trustFileDetails.clear()

    def on_files_deleted(self, files):
        if files:
            self.delete_trusted_files(*files)

    def on_files_added(self, files, destination=None):
        if files:
            self.add_trusted_files(*files, destination=destination)

    def on_trustBtn_clicked(self, *args):
        if self._can_trust():
            changeset = TrustChangeset()
            for record in self._selection:
                changeset.add(record.path, self.trust_file_list.destination(record))
            self.__apply_changeset(changeset)

    def on_untrustBtn_clicked(self, *args):
        if not self._can_untrust():
            return
        records = self._selection
        missing = [t.path for t in records if is_missing(t)]
        if missing:
            removeDialog = RemoveDeletedDialog(deleted=missing).get_ref()
            resp = removeDialog.run()
            removeDialog.destroy()
            if resp != Gtk.ResponseType.YES:
                return

        changeset = TrustChangeset()
        for record in records:
            changeset.delete(record.path, self.trust_file_list.destination(record))
        self.__apply_changeset(changeset)

    def _show_source_errors(self, errors):
        self._read_only = bool(errors)
        self.source_error.set_visible(self._read_only)
        self.trust_file_list.get_object("actionButtons").set_sensitive(
            not self._read_only
        )
        if errors:
            self.source_error.set_text(
                _("Trust sources are read-only. Correct the problem and reload.")
                + "\n"
                + errors[0]
            )
            self.source_error.set_tooltip_text("\n".join(errors))
            self.get_object("trustBtn").set_sensitive(False)
            self.get_object("untrustBtn").set_sensitive(False)

    def on_next_system(self, system):
        def started_loading(state):
            return (
                self.__loading
                and state.loading
                and state.percent_complete >= 0
                and (
                    self.__loading_percent == -1
                    or (state.percent_complete == 0 and self.__loading_timestamp != state.timestamp)
                )
            )

        def still_loading(state):
            return (
                self.__loading
                and state.loading
                and state.percent_complete > 0
                and self.__loading_percent != state.percent_complete
            )

        def done_loading(state):
            return (
                self.__loading
                and not state.loading
                and state.percent_complete >= 100
                and self.__loading_percent >= 100
            )

        current = getattr(system.get("system"), "system", None)
        if current is not None:
            self._show_source_errors(list(current.trust_source_errors()))
            self.trust_file_list.directory = current.trust_directory()
            self.trust_file_list.add_button.fragments = list(current.trust_fragments())

        changeset_state = system.get("changesets")
        trust_state = system.get("ancillary_trust")

        # if changesets have changes request a new ancillary trust
        if self._changesets != changeset_state.changesets:
            self._changesets = changeset_state.changesets
            self.trust_file_list.set_changesets(self._changesets)
            self.__load_trust()

        # if there was an error loading show appropriate notification
        if trust_state.error and self.__loading:
            self.__loading = False
            logging.error(
                "%s: %s", strings.ANCILLARY_TRUST_LOAD_ERROR, trust_state.error
            )
            dispatch(
                add_notification(
                    strings.ANCILLARY_TRUST_LOAD_ERROR, NotificationType.ERROR
                )
            )
        elif started_loading(trust_state):
            self.__loading_timestamp = trust_state.timestamp
            self.__loading_percent = (
                trust_state.percent_complete if trust_state.percent_complete >= 0 else 0
            )
            self.trust_file_list.set_loading(True)
            self.trust_file_list.init_list(trust_state.trust_count)
            self.trust_file_list.append_trust(trust_state.trust)
        elif still_loading(trust_state):
            self.__loading_percent = trust_state.percent_complete
            self.trust_file_list.append_trust(trust_state.last_set_completed)
        elif done_loading(trust_state):
            self.__loading = False
            self.__loading_percent = 100
