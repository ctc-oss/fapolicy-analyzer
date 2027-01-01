// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

/// Identifies a notification so the toast can dismiss the one it is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NotificationId(pub u64);

/// Severity, matching `NotificationType` in actions.py and the notification.css classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Error,
    Warn,
    Info,
    Success,
}

impl NotificationKind {
    pub const ALL: [NotificationKind; 4] = [
        NotificationKind::Error,
        NotificationKind::Warn,
        NotificationKind::Info,
        NotificationKind::Success,
    ];

    /// CSS class applied to the toast.
    pub fn css_class(self) -> &'static str {
        match self {
            NotificationKind::Error => "error",
            NotificationKind::Warn => "warn",
            NotificationKind::Info => "info",
            NotificationKind::Success => "success",
        }
    }

    /// Errors stay until dismissed; everything else times out.
    pub fn auto_dismiss(self) -> bool {
        self != NotificationKind::Error
    }
}

/// A native checker failure only describes the input it examined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyCheck {
    Config,
    Rules,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: NotificationId,
    pub text: String,
    pub kind: NotificationKind,
    pub check: Option<PolicyCheck>,
}
