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

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk, Pango  # isort: skip


def _text(value):
    # Control characters in filenames must not split records or truncate GTK text.
    value = str(value)
    return value if value.isprintable() else "".join(c if c.isprintable() else ascii(c)[1:-1] for c in value)


def _login(value):
    if value == "4294967295":
        return _("Unset (4294967295)")
    return _text(value) if value is not None else _("Not logged")


def _trust(side):
    recorded = {True: _("trusted"), False: _("untrusted")}.get(side.logged_trust, _("unknown"))
    source = {"ST": _("system"), "AT": _("ancillary"), "U": _("no match")}.get(side.trust, _("unknown"))
    status = {"T": _("verified"), "D": _("discrepancy")}.get(side.trust_status, _("unknown"))
    return _("logged {recorded}   ·   current inventory {source} ({status})").format(
        recorded=recorded, source=source, status=status
    )


def _details(event):
    def evidence(fields):
        return "   ".join(f"{_text(k)}={_text(v)}" for k, v in sorted(fields.items())) or _("Not logged")

    lines = []
    if event.partial:
        lines.append(_("Partial record"))
    if event.permissive:
        lines.append(_("Permissive mode. A denial decision may have been allowed."))
    if event.decision == "no-opinion":
        lines.append(_("No opinion recorded. A fallback decision may apply."))
    if event.rule_id == 0:
        lines.append(_("Rule zero does not identify a policy rule."))
    elif event.rule_id is not None and event.linked_rule_id is None:
        lines.append(_("The logged rule could not be verified against the current policy."))
    if event.policy_identity:
        lines.append(_("Policy") + "  " + _text(event.policy_identity))
    lines.extend(
        [
            _("Subject trust") + "  ·  " + _trust(event.subject),
            _("Object trust") + "  ·  " + _trust(event.object),
            _("Subject fields") + "  ·  " + evidence(event.fields),
            _("Object fields") + "  ·  " + evidence(event.object_fields),
        ]
    )
    if event.raw:
        lines.append(_("Record") + "  ·  " + _text(event.raw))
    return "\n".join(lines)


class EventList(Gtk.Box):
    """One row per logged decision, independent of local accounts and files."""

    def __init__(self, navigate):
        super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=6, margin=8)
        self.summary = Gtk.Label(xalign=0, wrap=True)
        self.diagnostics = Gtk.Label(xalign=0, selectable=True, ellipsize=Pango.EllipsizeMode.END)
        self.diagnostics.set_no_show_all(True)
        self.import_details = Gtk.MenuButton(no_show_all=True)
        self.import_messages = Gtk.TextView(editable=False, accepts_tab=False, wrap_mode=Gtk.WrapMode.WORD_CHAR)
        scroll = Gtk.ScrolledWindow(
            min_content_width=460, max_content_height=220, propagate_natural_height=True, margin=8
        )
        scroll.add(self.import_messages)
        scroll.show_all()
        popover = Gtk.Popover()
        popover.add(scroll)
        self.import_details.set_popover(popover)
        totals = Gtk.Box(spacing=8)
        totals.pack_start(self.summary, True, True, 0)
        totals.pack_end(self.import_details, False, False, 0)
        self.login = Gtk.ComboBoxText()
        self.search = Gtk.SearchEntry(placeholder_text=_("Search events"))
        self.go_to_rule = Gtk.Button.new_with_label(_("Go To Rule"))
        self.go_to_rule.set_sensitive(False)
        self.go_to_rule.connect("clicked", self._open_rule, navigate)
        controls = Gtk.Box(spacing=8)
        controls.pack_start(Gtk.Label(label=_("Login ID")), False, False, 0)
        controls.pack_start(self.login, False, False, 0)
        controls.pack_start(self.search, True, True, 0)
        controls.pack_start(self.go_to_rule, False, False, 0)
        for child in (controls, totals, self.diagnostics):
            self.pack_start(child, False, False, 0)

        self._store = Gtk.ListStore(object, *([str] * 8))
        self.model = self._store.filter_new()
        self.model.set_visible_func(self._visible)
        self.tree = Gtk.TreeView(model=self.model)
        for idx, (title, width) in enumerate(
            [
                (_("Time"), 124),
                (_("Decision"), 91),
                (_("Rule"), 52),
                (_("AUID"), 144),
                (_("UID"), 94),
                (_("GID"), 94),
                (_("Subject"), 145),
                (_("Object"), 160),
            ],
            1,
        ):
            renderer = Gtk.CellRendererText(ellipsize=Pango.EllipsizeMode.END)
            column = Gtk.TreeViewColumn(title, renderer, text=idx)
            column.set_sizing(Gtk.TreeViewColumnSizing.FIXED)
            column.set_fixed_width(width)
            column.set_resizable(True)
            column.set_expand(idx in (1, 7, 8))
            self.tree.append_column(column)

        self.details = Gtk.TextView(editable=False, cursor_visible=False, wrap_mode=Gtk.WrapMode.WORD_CHAR)
        self.details.set_left_margin(8)
        self.details.set_top_margin(6)
        for widget, expand in ((self.tree, True), (self.details, False)):
            scroll = Gtk.ScrolledWindow(shadow_type=Gtk.ShadowType.IN)
            scroll.set_min_content_height(140)
            scroll.add(widget)
            self.pack_start(scroll, expand, True, 0)
        self.tree.get_selection().connect("changed", self._show_details)
        self.login.connect("changed", self._filter)
        self.search.connect("search-changed", self._filter)
        self.log = None
        self.show_all()

    def _visible(self, model, row, *_):
        login = self.login.get_active_id()
        if login and login != "all" and model[row][0].fields.get("auid", "absent") != login:
            return False
        term = self.search.get_text().casefold()
        return (
            not term
            or any(term in field.casefold() for field in model[row][1:])
            or term in _text(model[row][0].raw).casefold()
        )

    def _filter(self, *args):
        if self.log is None:
            return
        self.model.refilter()
        self.summary.set_text(
            _(
                "Showing {shown} of {imported} imported    ·    {partial} partial    ·    {rejected} rejected"
                "    ·    {ignored} ignored"
            ).format(
                shown=len(self.model),
                imported=self.log.imported,
                partial=self.log.partial,
                rejected=self.log.rejected,
                ignored=self.log.ignored,
            )
        )
        selection = self.tree.get_selection()
        if len(self.model):
            selection.select_path(0)
        else:
            self._show_details(selection)

    def load(self, log, events):
        self.log = None
        self._store.clear()
        self._show_details(self.tree.get_selection())
        self.login.remove_all()
        self.login.append("all", _("All"))
        logins = set()
        for event in events:
            fields = event.fields
            login = fields.get("auid")
            logins.add(login)
            self._store.append(
                [
                    event,
                    _text(event.timestamp or "—"),
                    _text(event.decision or "—"),
                    _text(fields.get("rule", event.object_fields.get("rule", "—"))),
                    _login(login),
                    _text(fields.get("uid", "—")),
                    _text(fields.get("gid", "—")),
                    _text(fields.get("exe", "—")),
                    _text(event.object_fields.get("path", "—")),
                ]
            )
        for login in sorted(logins, key=str):
            self.login.append(login if login is not None else "absent", _login(login))
        self.login.set_active(0)
        self.search.set_text("")
        self.log = log
        messages = [_("Line {line} · {reason}").format(line=n, reason=_text(r)) for n, r in log.diagnostics]
        errors = "\n".join(messages)
        self.import_details.set_active(False)
        buffer = self.import_messages.get_buffer()
        buffer.set_text(errors)
        buffer.place_cursor(buffer.get_start_iter())
        self.import_details.set_label(_("Import details ({count} sampled)").format(count=len(messages)))
        self.import_details.set_visible(bool(messages))
        if not log.imported and not errors:
            errors = _("No usable fapolicyd events were found.")
        self.diagnostics.set_text(errors.split("\n")[0])
        self.diagnostics.set_tooltip_text(errors)
        self.diagnostics.set_visible(bool(errors))
        self._filter()

    def _show_details(self, selection):
        model, row = selection.get_selected()
        event = model[row][0] if row is not None else None
        self.details.get_buffer().set_text(_details(event) if event else "")
        self.go_to_rule.set_sensitive(event is not None and event.linked_rule_id is not None)

    def _open_rule(self, _, navigate):
        model, row = self.tree.get_selection().get_selected()
        if row is not None:
            event = model[row][0]
            if event.linked_rule_id is not None:
                navigate(rule_id=event.linked_rule_id, policy_identity=event.policy_identity)
