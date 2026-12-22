//! Settings navigation shared with macOS.

/// Settings, one pane at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    General,
    Tools,
    Opening,
    About,
    Relay,
    Starting,
    Sharing,
    Account,
    Diagnostics,
}

impl Pane {
    /// The sidebar's groups, in order.
    pub const GROUPS: [(&'static str, &'static [Pane]); 4] = [
        ("", &[Pane::General]),
        ("Agents", &[]),
        ("Relay", &[Pane::Relay, Pane::Starting]),
        (
            "Account & app",
            &[Pane::Sharing, Pane::Account, Pane::About, Pane::Diagnostics],
        ),
    ];

    pub fn title(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Tools => "Agents",
            Pane::Opening => "Opening sessions",
            Pane::About => "Updates",
            Pane::Diagnostics => "Diagnostics",
            Pane::Relay => "Messages",
            Pane::Starting => "Starting agents",
            Pane::Sharing => "Sharing & privacy",
            Pane::Account => "Account",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Pane::General => "How Agent Relay looks and runs on this computer.",
            // Each provider page names itself; a pane subtitle would repeat it.
            Pane::Tools => "The coding agents on this computer that Agent Relay reads, messages and starts.",
            Pane::Opening => "Choose where local sessions open.",
            Pane::About => "Keep Agent Relay up to date.",
            Pane::Diagnostics => "When something isn't working: what the app sent, and what came back.",
            Pane::Relay => "How messages between you, your teammates and your agents get through.",
            Pane::Starting => "Whether agents can be started on this computer — by your agents, by you from elsewhere, or by teammates.",
            Pane::Sharing => "What leaves this computer, and what stays.",
            Pane::Account => "Who you're signed in as, and where your sessions go.",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Pane::General => "emblem-system-symbolic",
            Pane::Tools => "application-x-addon-symbolic",
            Pane::Opening => "window-new-symbolic",
            Pane::About => "software-update-available-symbolic",
            Pane::Diagnostics => "help-about-symbolic",
            Pane::Relay => "network-wireless-symbolic",
            Pane::Starting => "system-run-symbolic",
            Pane::Sharing => "send-to-symbolic",
            Pane::Account => "avatar-default-symbolic",
        }
    }
}
