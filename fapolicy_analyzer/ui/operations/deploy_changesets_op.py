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
from typing import Any, Optional, Sequence

import gi

from fapolicy_analyzer import System
from fapolicy_analyzer.ui.actions import (
    CONFIG_CHECK,
    RULES_CHECK,
    NotificationType,
    add_notification,
    clear_changesets,
    deploy_system,
    restore_system_checkpoint,
    set_system_checkpoint,
)
from fapolicy_analyzer.ui.changeset_wrapper import Changeset
from fapolicy_analyzer.ui.confirm_deployment_dialog import ConfirmDeploymentDialog
from fapolicy_analyzer.ui.deploy_revert_dialog import DeployRevertDialog
from fapolicy_analyzer.ui.deployment_task import deployment_task
from fapolicy_analyzer.ui.file_chooser_dialog import FileChooserDialog
from fapolicy_analyzer.ui.operations.ui_operation import UIOperation
from fapolicy_analyzer.ui.store import dispatch, get_system_feature
from fapolicy_analyzer.ui.strings import (
    ANY_FILES_FILTER_LABEL,
    DEPLOY_SYSTEM_ERROR_MSG,
    DEPLOY_SYSTEM_SUCCESSFUL_MSG,
    FA_ARCHIVE_FILES_FILTER_LABEL,
    REVERT_SYSTEM_ERROR_MSG,
    REVERT_SYSTEM_SUCCESSFUL_MSG,
    SAVE_AS_FILE_LABEL,
    RULES_LABEL,
    UNSAVED_DIALOG_DEPLOY_TEXT,
    UNSAVED_DIALOG_TITLE,
)
from fapolicy_analyzer.util.fapd_dbase import fapd_dbase_snapshot

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # isort: skip


def _deployment_error(error, *, reverting=False):
    # Both the plan and publication can fail a native check. Keep the original
    # source location and checker output after the translated operation name.
    detail = str(error).removeprefix("Deployment failed: ")
    template = REVERT_SYSTEM_ERROR_MSG if reverting else DEPLOY_SYSTEM_ERROR_MSG
    check = None
    if not reverting:
        check = next((key for key in (CONFIG_CHECK, RULES_CHECK) if key in detail), None)
    return add_notification(template.format(error=detail), NotificationType.ERROR, category=check)


class DeployChangesetsOp(UIOperation):
    """Encapsulates the operation of deploying changesets.

    Attributes
    ----------
    parentWindow : Gtk.Window, optional
        top level window to attach dialog windows to

    Methods
    -------
    deploy(changesets=None):
        deploys the given changesets

    To ensure proper cleanup it should be used within a with statement block.

    Example:
    with DeployChangesetsOp(parentWindow) as op:
        op.deploy(changesets)
    """

    __FILE_FILTERS = [
        (FA_ARCHIVE_FILES_FILTER_LABEL, "*.tgz"),
        (ANY_FILES_FILTER_LABEL, "*"),
    ]

    def __init__(self, parentWindow: Gtk.Window = None) -> None:
        self.__window = parentWindow
        self.__deploying = False
        self.__reverting_from = None
        self.__unsaved_editors = []
        self.__subscription = get_system_feature().subscribe(on_next=self.__on_next)

    def __get_fapd_archive_file_name(self) -> Optional[str]:
        """Display a file chooser dialog to specify the output archive file."""
        fcd = FileChooserDialog(
            title=SAVE_AS_FILE_LABEL,
            parent=self.__window,
            action=Gtk.FileChooserAction.SAVE,
            action_button=Gtk.STOCK_SAVE,
            do_overwrite_confirmation=True,
            filters=self.__FILE_FILTERS,
        )
        strFilename = fcd.get_filename()
        fcd.destroy()
        return strFilename

    def __display_deploy_revert_dialog(self, deployed: System, pending: Sequence[Changeset]):
        deployConfirmDialog = DeployRevertDialog(self.__window).get_ref()
        revert_resp = deployConfirmDialog.run()
        deployConfirmDialog.hide()
        if revert_resp == Gtk.ResponseType.YES:
            dispatch(set_system_checkpoint())
            dispatch(clear_changesets())
            warning = deployed.rules_publication_warning()
            if isinstance(warning, str) and warning:
                dispatch(add_notification(warning, NotificationType.WARN))
            else:
                dispatch(add_notification(DEPLOY_SYSTEM_SUCCESSFUL_MSG, NotificationType.SUCCESS))
        else:
            self.__reverting_from = deployed
            dispatch(restore_system_checkpoint(*pending))

    def __on_next(self, system: Any):
        systemState = system.get("system")
        changesetState = system.get("changesets")
        rules = system.get("rules_text")
        config = system.get("config_text")
        trust_filter = system.get("trust_filter_text")
        self.__unsaved_editors = []
        if rules and rules.modified_rules_text != rules.rules_text:
            self.__unsaved_editors.append(RULES_LABEL)
        if config and config.modified_config_text != config.config_text:
            self.__unsaved_editors.append(_("Configuration"))
        if trust_filter and trust_filter.modified_filter_text != trust_filter.filter_text:
            self.__unsaved_editors.append(_("Trust filter"))

        reverting = self.__reverting_from is not None
        if systemState.error is not None and (self.__deploying or reverting):
            notice = _deployment_error(systemState.error, reverting=reverting)
            self.__deploying = False
            self.__reverting_from = None
            logging.error("%s", notice.payload.text)
            dispatch(notice)
        elif self.__deploying and systemState.deployed:
            self.__deploying = False
            self.__display_deploy_revert_dialog(systemState.system, changesetState.changesets)
        elif reverting and systemState.system is not self.__reverting_from:
            self.__reverting_from = None
            dispatch(add_notification(REVERT_SYSTEM_SUCCESSFUL_MSG, NotificationType.SUCCESS))

    def get_text(self) -> str:
        return _("Deploy Changes")

    def get_icon(self) -> str:
        return "system-software-update"

    def run(self, changesets: Sequence[Changeset], system: System, checkpoint: System):
        """
        Deploys the given changesets.

        Parameters
        ----------
        changesets: fapolicy_analyze.Changeset
            Changesets to deploy

        Returns
        -------
        None
        """

        try:
            plan = deployment_task(system.deployment_plan)
        except RuntimeError as error:
            dispatch(_deployment_error(error))
            return

        if not plan:
            dispatch(add_notification(_("There are no changes to deploy.")))
            return

        if self.__unsaved_editors:
            dialog = Gtk.MessageDialog(
                transient_for=self.__window,
                message_type=Gtk.MessageType.INFO,
                buttons=Gtk.ButtonsType.OK_CANCEL,
                title=UNSAVED_DIALOG_TITLE,
                text=UNSAVED_DIALOG_DEPLOY_TEXT.format(
                    editors="\n".join(self.__unsaved_editors)
                ),
            )
            unsaved_resp = dialog.run()
            dialog.destroy()
            if unsaved_resp != Gtk.ResponseType.OK:
                return

        dlgDeployList = ConfirmDeploymentDialog(
            changesets, system, checkpoint, parent=self.__window, plan=plan
        )
        confirm_resp = dlgDeployList.get_ref().run()
        dlgDeployList.get_ref().hide()

        if confirm_resp == Gtk.ResponseType.YES:
            # Invoke a file chooser dlg and generate the fapd state tarball
            if dlgDeployList.get_save_state():
                strArchiveName = self.__get_fapd_archive_file_name()
                if strArchiveName:
                    fapd_dbase_snapshot(strArchiveName)

            logging.debug("Deploying...")
            self.__deploying = True
            dispatch((deploy_system()))

        dlgDeployList.get_ref().destroy()

    def dispose(self):
        """
        Closes the feature subscriptions
        """
        if self.__subscription:
            logging.debug(
                "disposing of subscription for class {}".format(self.__class__.__name__)
            )
            self.__subscription.dispose()
