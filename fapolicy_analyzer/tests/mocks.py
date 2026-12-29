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

from time import time
from types import SimpleNamespace
from unittest.mock import MagicMock


def checked_trust(status="T", path="/tmp/foo", **fields):
    algorithm = fields.get(
        "algorithm", "SHA-512" if fields.get("source_id") else "SHA-256"
    )
    width = {"MD5": 32, "SHA-1": 40, "SHA-256": 64, "SHA-512": 128}.get(algorithm, 0)
    digest = "a" * width
    actual = SimpleNamespace(
        size=0,
        hash=digest if status == "T" else "b" * width,
        last_modified=0,
    )
    record = SimpleNamespace(
        path=path,
        source="Primary",
        source_id=None,
        status=status,
        size=0,
        hash=digest,
        algorithm=algorithm,
        raw_value=None,
        actual=actual if status in ("T", "D") else None,
        diagnostic=None,
        is_verifiable=True,
    )
    vars(record).update(fields)
    return record


def detail_text(details, view):
    buffer = details.get_object(view).get_buffer()
    return buffer.get_text(*buffer.get_bounds(), True)


def mock_trust():
    return MagicMock(
        status="trusted",
        path="/tmp/foo",
        actual=MagicMock(last_modified=int(time())),
    )


def mock_users():
    mockUser1 = MagicMock(id=0)
    mockUser1.name = "fooUser"
    mockUser2 = MagicMock(id=1)
    mockUser2.name = "otherUser"
    return [mockUser1, mockUser2]


def mock_groups():
    mockGroup1 = MagicMock(id=0)
    mockGroup1.name = "fooGroup"
    mockGroup2 = MagicMock(id=100)
    mockGroup2.name = "otherGroup"
    return [mockGroup1, mockGroup2]


def mock_events():
    return [
        MagicMock(
            uid=0,
            gid=0,
            uids=[0],
            gids=[0],
            fields={"uid": "0", "gid": "0"},
            object_fields={},
            linked_rule_id=None,
            policy_identity=None,
            subject=MagicMock(file="fooSubject", trust="ST", access="A"),
            object=MagicMock(file="fooObject", trust="ST", access="A", perm="any"),
        ),
        MagicMock(
            uid=0,
            gid=0,
            uids=[0],
            gids=[0],
            fields={"uid": "0", "gid": "0"},
            object_fields={},
            linked_rule_id=None,
            policy_identity=None,
            subject=MagicMock(file="barSubject", trust="AT", access="A"),
            object=MagicMock(file="barObject", trust="AT", access="A", perm="any"),
        ),
        MagicMock(
            uid=1,
            gid=100,
            uids=[1],
            gids=[100],
            fields={"uid": "1", "gid": "100"},
            object_fields={},
            linked_rule_id=None,
            policy_identity=None,
            subject=MagicMock(file="otherSubject", trust="ST", access="A"),
            object=MagicMock(file="otherObject", trust="ST", access="A", perm="any"),
        ),
    ]


def mock_log():
    return MagicMock(
        all_events=mock_events,
        imported=3,
        ignored=0,
        rejected=0,
        partial=0,
        diagnostics=[],
        subjects=lambda: [e.subject.file for e in mock_events()],
        by_subject=lambda f: [e for e in mock_events() if e.subject.file == f],
        by_user=lambda id: [e for e in mock_events() if e.uid == id],
        by_group=lambda id: [e for e in mock_events() if e.gid == id],
    )


def mock_rule():
    return MagicMock(id=1, text="Mock Rule Number 1", is_valid=True, info=[])


def mock_config():
    return MagicMock(config_text="Config Text", is_valid=True)


class mock_System:
    def trust_fragments(self):
        return []

    def trust_directory(self):
        return "/etc/fapolicyd/trust.d"

    def trust_source_errors(self):
        return []

    def ancillary_trust(self):
        return [mock_trust()]

    def system_trust(self):
        return [mock_trust()]

    def rules_publication_warning(self):
        return None

    def pending_resources(self):
        return ["trust"]

    def deployment_plan(self):
        return ["trust"]

    def deploy(self):
        pass

    def apply_changeset(self, changeset):
        pass

    def users(self):
        return mock_users()

    def groups(self):
        return mock_groups()

    def events(self, file):
        return mock_log()

    def rules(self):
        return [mock_rule()]
