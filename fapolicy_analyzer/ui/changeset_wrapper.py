# Copyright Concurrent Technologies Corporation 2022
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
import json
from abc import ABC, abstractmethod
from typing import Dict, Generic, TypeVar, List

import fapolicy_analyzer
from fapolicy_analyzer import System, ConfigInfo, FilterInfo

T = TypeVar("T", Dict[str, str], str)


def changeset_dict_to_json(d: dict) -> str:
    return json.dumps(d, sort_keys=True, separators=(",", ":"))


class Changeset(ABC, Generic[T]):
    @abstractmethod
    def apply_to_system(self, system: System) -> System:
        """Apply this changeset to the given system"""

    @abstractmethod
    def serialize(self) -> T:
        """Serialize this changeset to a serializable object"""

    @staticmethod
    @abstractmethod
    def deserialize(d: str) -> T:
        """Deserialize this changeset from serialized data"""

    @staticmethod
    def load(dd: dict) -> "Changeset":
        if not dd:
            raise TypeError("Invalid changeset type to deserialize")

        if "type" not in dd:
            raise TypeError("Changeset does not indicate type")

        t = dd["type"]
        d = dd["data"]

        if t == "trust":
            return TrustChangeset.deserialize(d)
        elif t == "rules":
            return RuleChangeset.deserialize(d)
        elif t == "config":
            return ConfigChangeset.deserialize(d)
        elif t == "filter":
            return TrustFilterChangeset.deserialize(d)
        else:
            raise TypeError(f"Invalid changeset type {t}")


class ConfigChangeset(Changeset[str]):
    def __init__(self, system=None):
        self.__wrapped = fapolicy_analyzer.ConfigChangeset()
        if system is not None:
            self.__wrapped.set_target(system)

    def parse(self, change: str):
        self.__wrapped.parse(change)

    def is_valid(self) -> bool:
        return self.__wrapped.is_valid()

    def info(self) -> List[ConfigInfo]:
        return self.__wrapped.config_info()

    def apply_to_system(self, system: System) -> System:
        return system.apply_config_changes(self.__wrapped)

    def serialize(self) -> Dict[str, str]:
        return {
            "type": "config",
            "data": self.__wrapped.text(),
        }

    @staticmethod
    def deserialize(d: str) -> "ConfigChangeset":
        ccs = ConfigChangeset()
        ccs.parse(d)
        return ccs


class TrustFilterChangeset(Changeset[str]):
    def __init__(self):
        self.__wrapped = fapolicy_analyzer.TrustFilterChangeset()

    def parse(self, change: str):
        self.__wrapped.parse(change)

    def is_valid(self) -> bool:
        return self.__wrapped.is_valid()

    def info(self) -> List[FilterInfo]:
        return self.__wrapped.filter_info()

    def apply_to_system(self, system: System) -> System:
        return system.apply_trust_filter_changes(self.__wrapped)

    def serialize(self) -> Dict[str, str]:
        return {
            "type": "filter",
            "data": self.__wrapped.text(),
        }

    @staticmethod
    def deserialize(d: str) -> "TrustFilterChangeset":
        ccs = TrustFilterChangeset()
        ccs.parse(d)
        return ccs


class RuleChangeset(Changeset[str]):
    def __init__(self, system=None):
        self.__wrapped = fapolicy_analyzer.RuleChangeset()
        if system is not None:
            self.__wrapped.set_capabilities(system.rule_capabilities())

    def validation_error(self):
        return self.__wrapped.validation_error()

    def parse(self, change: str):
        self.__wrapped.parse(change)

    def rules(self):
        return self.__wrapped.rules()

    def apply_to_system(self, system: System) -> System:
        return system.apply_rule_changes(self.__wrapped)

    def serialize(self) -> Dict[str, str]:
        return {"type": "rules", "data": self.__wrapped.text()}

    @staticmethod
    def deserialize(d: str) -> "RuleChangeset":
        rcs = RuleChangeset()
        rcs.parse(d)
        return rcs


class TrustChangeset(Changeset[Dict[str, str]]):
    def __init__(self):
        self.__wrapped = fapolicy_analyzer.Changeset()
        self._edits = []

    def add(self, change: str, destination=None):
        if destination is None:
            self.__wrapped.add_trust(change)
        else:
            self.__wrapped.add_trust(change, destination)
        self._edits.append((change, "Add", destination))

    def delete(self, change: str, destination=None):
        if destination is None:
            self.__wrapped.del_trust(change)
        else:
            self.__wrapped.del_trust(change, destination)
        self._edits.append((change, "Del", destination))

    def edits(self):
        return tuple(self._edits)

    def action_map(self) -> Dict[str, str]:
        return self.__wrapped.get_path_action_map()

    def apply_to_system(self, system: System) -> System:
        return system.apply_changeset(self.__wrapped)

    def serialize(self) -> Dict[str, str]:
        data = self.action_map()
        if any(dest is not None for _, _, dest in self._edits) or len(data) != len(self._edits):
            data = {"version": 2, "edits": self._edits}
        return {"type": "trust", "data": changeset_dict_to_json(data)}

    @staticmethod
    def deserialize(d) -> "TrustChangeset":
        if isinstance(d, str):
            d = json.loads(d)
        if d.get("version") == 2:
            edits = d["edits"]
        else:
            edits = [(path, action, None) for path, action in d.items()]
        tcs = TrustChangeset()
        for path, action, destination in edits:
            if action == "Add":
                tcs.add(path, destination)
            elif action == "Del":
                tcs.delete(path, destination)
            else:
                raise ValueError("Unsupported trust action")
        return tcs
