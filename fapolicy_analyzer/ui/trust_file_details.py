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
from time import localtime, strftime

import fapolicy_analyzer.ui.strings as strings
from fapolicy_analyzer.ui.ui_widget import UIBuilderWidget, configure_literal_label

_MESSAGES = {
    "st": {
        "T": strings.SYSTEM_TRUSTED_FILE_MESSAGE,
        "D": strings.SYSTEM_DISCREPANCY_FILE_MESSAGE,
        "?": strings.SYSTEM_UNKNOWN_FILE_MESSAGE,
    },
    "at": {
        "T": strings.ANCILLARY_TRUSTED_FILE_MESSAGE,
        "D": strings.ANCILLARY_DISCREPANCY_FILE_MESSAGE,
        "?": strings.ANCILLARY_UNKNOWN_FILE_MESSAGE,
    },
}


def source_label(record):
    if record.source_id is None:
        return record.source
    return f"{record.source} ({record.source_id})"


def is_missing(record):
    return record.is_verifiable and record.status.upper() == "U"


def has_check(record, status):
    return (
        record.is_verifiable
        and record.status.upper() == status
        and record.actual is not None
        and record.algorithm is not None
    )


def _status_message(record, database):
    if record and record.diagnostic:
        return record.diagnostic
    if record and is_missing(record):
        return _("The file is missing.")
    if record and record.status.upper() == "E":
        return _("The file could not be read.")
    messages = _MESSAGES.get(database, {})
    status = record.status.upper() if record else "?"
    return messages.get(status, messages.get("?", strings.UNKNOWN_FILE_MESSAGE))


def _metadata(data, algorithm):
    unknown = _("Unknown")
    return _("Size: {size}\n{algorithm}: {digest}").format(
        size=data.size if data and data.size is not None else unknown,
        algorithm=algorithm or _("Unknown algorithm"),
        digest=data.hash if data and data.hash else unknown,
    )


class TrustFileDetails(UIBuilderWidget):
    def __init__(self):
        super().__init__()
        for name in ("inDatabaseView", "onFileSystemView", "fileTrustStatusView"):
            configure_literal_label(self.get_object(name))

    def render(self, record, database, path=None):
        """Display the checker's snapshot. Never probe a selected path from GTK."""
        algorithm = record.algorithm if record else None
        source = source_label(record) if record else _("Unknown")
        if record and not record.is_verifiable and record.raw_value is not None:
            stored = _("Key: {key}\nSource: {source}\nValue: {value}").format(
                key=record.path, source=source, value=record.raw_value
            )
        else:
            stored = _("File: {path}\nSource: {source}\n").format(
                path=record.path if record else path, source=source
            ) + _metadata(record, algorithm)
        self.set_in_database_view(stored)

        actual = record.actual if record else None
        checked = _metadata(actual, algorithm)
        if actual is not None:
            modified = strftime("%Y-%m-%d %H:%M:%S %Z", localtime(actual.last_modified))
            checked += _("\nModified: {time}").format(time=modified)
        self.set_on_file_system_view(checked)
        self.set_trust_status(_status_message(record, database))

    def clear(self):
        self.set_in_database_view("")
        self.set_on_file_system_view("")
        self.set_trust_status("")

    def set_in_database_view(self, text):
        self.get_object("inDatabaseView").set_text(text)

    def set_on_file_system_view(self, text):
        self.get_object("onFileSystemView").set_text(text)

    def set_trust_status(self, text):
        self.get_object("fileTrustStatusView").set_text(text)
