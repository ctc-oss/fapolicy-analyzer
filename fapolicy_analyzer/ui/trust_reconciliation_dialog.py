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

from os.path import isabs

from fapolicy_analyzer.ui.trust_file_details import TrustFileDetails, has_check
from fapolicy_analyzer.ui.ui_widget import UIBuilderWidget


def reconciliation_action(subject, record):
    database = subject.trust.lower()
    if record is None:
        # Only new, unlisted files can be added without a database check.
        if database == "u" and isabs(subject.file):
            return "Add"
    elif database in ("st", "at") and has_check(record, "D"):
        return "Add"
    elif database == "at" and has_check(record, "T"):
        return "Del"
    return None


class TrustReconciliationDialog(UIBuilderWidget):
    def __init__(self, trustObj, databaseTrust=None, parent=None):
        super().__init__()
        if parent:
            self.get_ref().set_transient_for(parent)

        self.details = TrustFileDetails()
        self.details.render(databaseTrust, trustObj.trust.lower(), trustObj.file)
        self.get_object("content").add(self.details.get_ref())
        action = reconciliation_action(trustObj, databaseTrust)
        self.get_object("trustBtn").set_visible(action == "Add")
        self.get_object("untrustBtn").set_visible(action == "Del")
