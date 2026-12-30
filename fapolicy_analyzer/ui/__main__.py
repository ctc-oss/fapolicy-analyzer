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

import argparse
import logging
import os
import stat
import sys
from locale import gettext as _

import gi

from fapolicy_analyzer import __version__ as app_version
from fapolicy_analyzer import init_native_logging
from fapolicy_analyzer.ui import get_resource, load_resources
from fapolicy_analyzer.util.xdg_utils import (
    app_data_dir_prefix,
    app_state_dir_prefix,
)

gi.require_version("Gtk", "3.0")
gi.require_version("GtkSource", "3.0")
from gi.repository import Gdk, GObject, Gtk, GtkSource  # isort: skip

_RPM_LOG_DIR = "/var/log/fapolicy-analyzer"


class _LogFileHandler(logging.FileHandler):
    def __init__(self):
        super().__init__(app_data_dir_prefix("fapolicy-analyzer.log"), mode="w")

    def _open(self):
        # Create privately and set permissions on the descriptor. Changing
        # the process umask would also affect other threads.
        directory, name = os.path.split(self.baseFilename)
        parent = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        flags = os.O_WRONLY | os.O_NOFOLLOW | os.O_NONBLOCK
        try:
            fd = os.open(name, flags | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=parent)
            created = True
        except FileExistsError:
            fd = os.open(name, flags, dir_fd=parent)
            created = False
        finally:
            os.close(parent)

        try:
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_uid != os.geteuid():
                raise OSError(f"Unsafe analyzer log file: {self.baseFilename}")
            if directory == _RPM_LOG_DIR:
                # Tighten legacy logs without widening a stricter local mode.
                mode = 0o640 if created else info.st_mode & 0o640
                if mode != stat.S_IMODE(info.st_mode):
                    os.fchmod(fd, mode)
            os.ftruncate(fd, 0)
            return os.fdopen(fd, self.mode, encoding=self.encoding)
        except BaseException:
            os.close(fd)
            raise


def _parse_cmdline():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "-v",
        "--verbose",
        action="count",
        default=0,
        help="""
        Enable verbose output to stderr. A single `v` option will set the
        loglevel to INFO. Multiple 'v' options will set the level to DEBUG.
        Note that the '--loglevel' option overrides the default verbose levels
        """,
    )
    parser.add_argument(
        "-a",
        "--autosave",
        action="store_true",
        help="Enable edit session autosave mode",
    )
    parser.add_argument(
        "-s", "--session", help="Specify edit session tmp file path/basename"
    )
    parser.add_argument(
        "-c", "--count", help="Specify the max number of session tmp files"
    )
    parser.add_argument(
        "-l",
        "--loglevel",
        choices=["CRITICAL", "ERROR", "WARNING", "INFO", "DEBUG"],
        help="""Specify the log level. [Default: WARNING.]
        This option overrides the loglevels associated with the '-v' and '-vv'
        options""",
    )
    return parser.parse_args()


def _configure(args):
    gf_handler = _LogFileHandler()
    gs_handler = logging.StreamHandler()
    logging.basicConfig(level=logging.DEBUG, handlers=[gf_handler, gs_handler])
    gs_handler.setLevel(logging.WARNING)
    gf_handler.setLevel(logging.INFO)
    init_native_logging()

    from fapolicy_analyzer.ui.session_manager import sessionManager

    # Enable verbosity to stderr. The effective level may get set by --loglevel
    if args.verbose:
        if args.verbose == 1:
            gf_handler.setLevel(logging.INFO)
            gs_handler.setLevel(logging.INFO)
        else:
            gf_handler.setLevel(logging.DEBUG)
            gs_handler.setLevel(logging.DEBUG)
        print("Verbosity enabled", file=sys.stderr)

    # Enable edit session autosaves
    if args.autosave:
        sessionManager.set_autosave_enable(args.autosave)

    # Enable edit session max autosave file count
    if args.count:
        sessionManager.set_autosave_filecount(int(args.count))

    # Enable edit session max autosave file count
    if args.loglevel:
        dictOption2LogLevel = {
            "CRITICAL": logging.CRITICAL,
            "ERROR": logging.ERROR,
            "WARNING": logging.WARNING,
            "INFO": logging.INFO,
            "DEBUG": logging.DEBUG,
        }

        gf_handler.setLevel(dictOption2LogLevel[args.loglevel])

        # Only modify log level of stderr if in verbose mode.
        if args.verbose:
            gs_handler.setLevel(dictOption2LogLevel[args.loglevel])

    # Set Edit Session Tmp File
    if args.session:
        sessionManager.set_autosave_filename(args.session)
    else:
        sessionManager.set_autosave_filename(
            app_state_dir_prefix("fapolicy-analyzer.tmp")
        )


def _register_types():
    GObject.type_register(GtkSource.View)


def show_banner():
    print(f"fapolicy-analyzer v{app_version}")


def main():
    args = _parse_cmdline()
    # GTK 3 opens its default display on import. A forwarded DISPLAY may be stale.
    if Gdk.Display.get_default() is None:
        sys.exit(
            _(
                "fapolicy-analyzer: Cannot open a graphical display. "
                "Check your desktop session or reconnect with X11 forwarding (ssh -X)."
            )
        )

    # Importing the session manager registers autosave cleanup at exit.
    _configure(args)
    from fapolicy_analyzer.ui.splash_screen import SplashScreen
    from fapolicy_analyzer.ui.store import init_store

    _register_types()
    load_resources()
    provider = Gtk.CssProvider()
    provider.load_from_data(get_resource("analyzer.css").encode())
    Gtk.StyleContext.add_provider_for_screen(
        Gdk.Screen.get_default(), provider, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
    )
    show_banner()
    init_store()
    SplashScreen()
    Gtk.main()


if __name__ == "__main__":
    main()
