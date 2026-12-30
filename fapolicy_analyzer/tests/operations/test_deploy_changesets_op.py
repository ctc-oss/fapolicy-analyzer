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

from unittest.mock import MagicMock

import gi
import pytest
from callee import InstanceOf
from callee.attributes import Attrs
from fapolicy_analyzer.tests.mocks import mock_System
from reactivex.subject import Subject

from fapolicy_analyzer.redux import Action
from fapolicy_analyzer.ui.actions import (
    ADD_NOTIFICATION,
    CLEAR_CHANGESETS,
    DEPLOY_SYSTEM,
    RESTORE_SYSTEM_CHECKPOINT,
    SET_SYSTEM_CHECKPOINT,
    NotificationType,
)
from fapolicy_analyzer.ui.operations.deploy_changesets_op import DeployChangesetsOp
from fapolicy_analyzer.ui.store import init_store
from fapolicy_analyzer.ui.strings import (
    DEPLOY_SYSTEM_ERROR_MSG,
    DEPLOY_SYSTEM_SUCCESSFUL_MSG,
    REVERT_SYSTEM_ERROR_MSG,
    REVERT_SYSTEM_SUCCESSFUL_MSG,
)

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


@pytest.fixture()
def mock_dispatch(mocker):
    return mocker.patch("fapolicy_analyzer.ui.operations.deploy_changesets_op.dispatch")


@pytest.fixture
def operation(mock_dispatch):
    init_store(mock_System())
    op = DeployChangesetsOp(Gtk.Window())
    yield op
    op.dispose()


@pytest.fixture
def confirm_dialog(confirm_resp, mocker):
    mock_confirm_dialog = MagicMock(
        run=MagicMock(return_value=confirm_resp),
        hide=MagicMock(),
        get_save_state=MagicMock(return_value=False),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.ConfirmDeploymentDialog.get_ref",
        return_value=mock_confirm_dialog,
    )

    return mock_confirm_dialog


@pytest.fixture
def unsave_dialog(unsave_resp, mocker):
    mock_unsave_dialog = MagicMock(
        run=MagicMock(return_value=unsave_resp),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.Gtk.MessageDialog",
        return_value=mock_unsave_dialog,
    )

    return mock_unsave_dialog


@pytest.fixture
def revert_dialog(revert_resp, mocker):
    mock_revert_dialog = MagicMock(
        run=MagicMock(return_value=revert_resp), hide=MagicMock()
    )
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.DeployRevertDialog.get_ref",
        return_value=mock_revert_dialog,
    )
    return mock_revert_dialog


@pytest.mark.parametrize("confirm_resp", [Gtk.ResponseType.YES])
@pytest.mark.parametrize("revert_resp", [Gtk.ResponseType.NO])
@pytest.mark.usefixtures("revert_dialog")
def test_on_confirm_deployment(operation, confirm_dialog, mock_dispatch):
    operation.run([], mock_System(), None)
    mock_dispatch.assert_called_with(InstanceOf(Action) & Attrs(type=DEPLOY_SYSTEM))
    confirm_dialog.run.assert_called()
    confirm_dialog.hide.assert_called()


@pytest.mark.usefixtures("confirm_dialog")
@pytest.mark.parametrize("confirm_resp", [Gtk.ResponseType.YES])
@pytest.mark.parametrize(
    "prefix,detail,category",
    [
        ("", "foo", None),
        (
            "Deployment failed: ",
            "10-end.rules:3: fapolicyd-cli --check-rules (exit status: 5): user missing is unknown",
            "fapolicyd-cli --check-rules",
        ),
    ],
)
def test_deploy_w_exception(mock_dispatch, mocker, prefix, detail, category):
    system_features_mock = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.get_system_feature",
        return_value=system_features_mock,
    )
    init_store(mock_System())
    with DeployChangesetsOp(Gtk.Window()) as operation:
        system_features_mock.on_next(
            {
                "changesets": MagicMock(),
                "system": MagicMock(error=None, loading=False),
            }
        )
        operation.run([], mock_System(), None)
        system_features_mock.on_next(
            {"changesets": MagicMock(), "system": MagicMock(error=prefix + detail)}
        )
    mock_dispatch.assert_any_call(
        InstanceOf(Action)
        & Attrs(
            type=ADD_NOTIFICATION,
            payload=Attrs(
                type=NotificationType.ERROR,
                text=DEPLOY_SYSTEM_ERROR_MSG.format(error=detail),
                category=category,
            ),
        )
    )


@pytest.mark.parametrize("confirm_resp", [Gtk.ResponseType.NO])
def test_on_neg_confirm_deployment(confirm_dialog, mock_dispatch, mocker):
    system_features_mock = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.get_system_feature",
        return_value=system_features_mock,
    )
    init_store(mock_System())
    with DeployChangesetsOp(Gtk.Window()) as operation:
        system_features_mock.on_next(
            {
                "changesets": [],
                "system": MagicMock(error=None),
            }
        )
        operation.run([], mock_System(), None)
    confirm_dialog.run.assert_called()
    confirm_dialog.hide.assert_called()
    mock_dispatch.assert_not_any_call(InstanceOf(Action) & Attrs(type=DEPLOY_SYSTEM))


@pytest.mark.parametrize("confirm_resp", [Gtk.ResponseType.YES])
@pytest.mark.parametrize("revert_resp", [Gtk.ResponseType.NO])
@pytest.mark.usefixtures("confirm_dialog", "revert_dialog")
@pytest.mark.parametrize("error", [None, "Recovery copy at /tmp/recovery"])
def test_on_revert_deployment(mock_dispatch, mocker, error):
    system_features_mock = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.get_system_feature",
        return_value=system_features_mock,
    )
    init_store(mock_System())
    with DeployChangesetsOp(Gtk.Window()) as operation:
        check_point = MagicMock()
        staged = MagicMock()
        changeset = MagicMock()
        system_features_mock.on_next(
            {
                "changesets": MagicMock(),
                "system": MagicMock(error=None, system=staged),
            }
        )
        operation.run([], mock_System(), None)
        system_features_mock.on_next(
            {
                "changesets": MagicMock(changesets=[changeset]),
                "system": MagicMock(error=None, system=staged),
            }
        )
        assert [c.args[0].type for c in mock_dispatch.call_args_list] == [
            DEPLOY_SYSTEM, RESTORE_SYSTEM_CHECKPOINT
        ]
        assert mock_dispatch.call_args.args[0].payload == (changeset,)
        mock_dispatch.reset_mock()
        system_features_mock.on_next(
            {
                "changesets": MagicMock(changesets=[changeset]),
                "system": MagicMock(error=None, system=staged, checkpoint=check_point),
            }
        )
        mock_dispatch.assert_not_called()
        if error:
            system_features_mock.on_next(
                {
                    "changesets": MagicMock(changesets=[changeset]),
                    "system": MagicMock(error=error, checkpoint=check_point),
                }
            )
        system_features_mock.on_next(
            {
                "changesets": MagicMock(changesets=[changeset]),
                "system": MagicMock(
                    error=None, system=MagicMock(), checkpoint=check_point
                ),
            }
        )
    if error:
        mock_dispatch.assert_called_once_with(
            InstanceOf(Action)
            & Attrs(
                type=ADD_NOTIFICATION,
                payload=Attrs(
                    type=NotificationType.ERROR, text=REVERT_SYSTEM_ERROR_MSG.format(error=error)
                ),
            )
        )
        return
    mock_dispatch.assert_called_once_with(
        InstanceOf(Action)
        & Attrs(
            type=ADD_NOTIFICATION,
            payload=Attrs(
                type=NotificationType.SUCCESS, text=REVERT_SYSTEM_SUCCESSFUL_MSG
            ),
        )
    )


@pytest.mark.parametrize("confirm_resp", [Gtk.ResponseType.YES])
@pytest.mark.parametrize("revert_resp", [Gtk.ResponseType.YES])
@pytest.mark.usefixtures("confirm_dialog", "revert_dialog")
def test_on_neg_revert_deployment(mock_dispatch, mocker):
    system_features_mock = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.get_system_feature",
        return_value=system_features_mock,
    )
    init_store(mock_System())
    with DeployChangesetsOp(Gtk.Window()) as operation:
        system_features_mock.on_next(
            {
                "changesets": MagicMock(),
                "system": MagicMock(error=None),
            }
        )
        operation.run([], mock_System(), None)
        system_features_mock.on_next(
            {
                "changesets": MagicMock(),
                "system": MagicMock(error=None),
            }
        )
    mock_dispatch.assert_any_call(
        InstanceOf(Action)
        & Attrs(
            type=ADD_NOTIFICATION,
            payload=Attrs(
                type=NotificationType.SUCCESS, text=DEPLOY_SYSTEM_SUCCESSFUL_MSG
            ),
        )
    )
    mock_dispatch.assert_any_call(
        InstanceOf(Action) & Attrs(type=SET_SYSTEM_CHECKPOINT)
    )
    mock_dispatch.assert_any_call(InstanceOf(Action) & Attrs(type=CLEAR_CHANGESETS))


@pytest.mark.parametrize(
    "error,notification,detail",
    [
        (None, NotificationType.INFO, None),
        (RuntimeError("Invalid configuration"), NotificationType.ERROR, "Invalid configuration"),
        (
            RuntimeError("Deployment failed: Invalid configuration. Line 2: Duplicated: permissive"),
            NotificationType.ERROR,
            "Invalid configuration. Line 2: Duplicated: permissive",
        ),
        (
            RuntimeError("Deployment failed: fapolicyd-cli --check-config: user offline-user is unknown - line 10"),
            NotificationType.ERROR,
            "fapolicyd-cli --check-config: user offline-user is unknown - line 10",
        ),
    ],
)
def test_empty_or_invalid_plan_stops_before_confirmation(
    operation, mock_dispatch, mocker, error, notification, detail
):
    system = MagicMock()
    system.deployment_plan.side_effect = error
    system.deployment_plan.return_value = []
    dialog = mocker.patch("fapolicy_analyzer.ui.operations.deploy_changesets_op.ConfirmDeploymentDialog")
    snapshot = mocker.patch("fapolicy_analyzer.ui.operations.deploy_changesets_op.fapd_dbase_snapshot")

    operation.run([], system, None)

    mock_dispatch.assert_called_once_with(
        InstanceOf(Action) & Attrs(type=ADD_NOTIFICATION, payload=Attrs(type=notification))
    )
    if error:
        notice = mock_dispatch.call_args.args[0].payload
        assert notice.text == DEPLOY_SYSTEM_ERROR_MSG.format(error=detail)
        if "--check-config" in detail:
            assert notice.category == "fapolicyd-cli --check-config"
    dialog.assert_not_called()
    snapshot.assert_not_called()
    system.deploy.assert_not_called()


@pytest.mark.usefixtures("mock_dispatch")
def test_saves_state(operation, mocker):
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.ConfirmDeploymentDialog",
        return_value=MagicMock(
            get_ref=MagicMock(
                return_value=MagicMock(run=MagicMock(return_value=Gtk.ResponseType.YES))
            ),
            get_save_state=MagicMock(return_value=True),
        ),
    )
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.FileChooserDialog.run",
        return_value=Gtk.ResponseType.OK,
    )
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.FileChooserDialog.get_filename",
        return_value="fooFile",
    )
    mockSnapshot = mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.fapd_dbase_snapshot"
    )
    operation.run([], mock_System(), None)
    mockSnapshot.assert_called_once_with("fooFile")


def test_get_text(operation):
    assert operation.get_text() == "Deploy Changes"


def test_get_icon(operation):
    assert operation.get_icon() == "system-software-update"


@pytest.mark.parametrize("unsave_resp", [Gtk.ResponseType.OK, Gtk.ResponseType.CANCEL, Gtk.ResponseType.DELETE_EVENT])
@pytest.mark.parametrize("modified_filter,other_edits", [("- /", True), ("", False)])
def test_unsaved_change_dialog(
    unsave_dialog, unsave_resp, modified_filter, other_edits, mocker, mock_dispatch
):
    system_features_mock = Subject()
    mocker.patch(
        "fapolicy_analyzer.ui.operations.deploy_changesets_op.get_system_feature",
        return_value=system_features_mock,
    )
    confirm = mocker.patch("fapolicy_analyzer.ui.operations.deploy_changesets_op.ConfirmDeploymentDialog")
    confirm.return_value.get_ref.return_value.run.return_value = Gtk.ResponseType.NO
    with DeployChangesetsOp(Gtk.Window()) as operation:
        system_features_mock.on_next(
            {
                "changesets": [],
                "system": MagicMock(error=None),
                "rules_text": MagicMock(rules_text="foo", modified_rules_text="foo bar" if other_edits else "foo"),
                "config_text": MagicMock(config_text="a", modified_config_text="b" if other_edits else "a"),
                "trust_filter_text": MagicMock(filter_text="+ /", modified_filter_text=modified_filter),
            }
        )
        operation.run([], mock_System(), None)

    unsave_dialog.run.assert_called_once()
    text = Gtk.MessageDialog.call_args.kwargs["text"]
    assert "Trust filter" in text
    assert ("Configuration" in text) == other_edits
    assert ("Rules" in text) == other_edits
    if unsave_resp == Gtk.ResponseType.OK:
        assert confirm.call_args.kwargs["plan"] == ["trust"]
    else:
        confirm.assert_not_called()
    mock_dispatch.assert_not_called()
