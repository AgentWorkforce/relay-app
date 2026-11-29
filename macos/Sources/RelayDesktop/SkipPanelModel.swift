import Foundation
import Observation
import RelayDesktopCore

/// How the Skip panel sits in the window: a narrow rail, a column beside the
/// page, or the whole window. `gtk/src/ui/skip_panel.rs` keeps the same three.
enum SkipPanelLayout: String, CaseIterable {
    case collapsed, expanded, fullWindow = "full_window"
}

/// The words the Skip panel shows; `gtk/src/models/skip_panel.rs` has the same.
enum SkipPanelCopy {
    static let title = "Skip"
    static let subtitle = "General"
    static let settingTitle = "Skip panel (preview)"
    static let settingDetail = "Chat with Skip, Agent Relay's lead, beside your sessions. Only your General conversation shows here."
    static let settingKey = "skip_panel"
    static let environmentOn = "Turned on by AGENT_RELAY_SKIP_CHAT."
    static let environmentOff = "Turned off by AGENT_RELAY_SKIP_CHAT."
    static let collapse = "Collapse Skip"
    static let expand = "Open Skip"
    static let fullWindow = "Fill the window"
    static let exitFullWindow = "Back beside sessions"
    static let placeholder = "Message Skip"
    static let send = "Send"
    static let earlier = "Load earlier messages"
    static let pending = "Loading your conversation with Skip…"
    static let signedOut = "Sign in to Agent Relay to talk to Skip."
    static let refused = "Agent Relay did not allow this account to read its Skip conversation."
    static let unavailable = "This Agent Relay site does not offer Skip."
    static let you = "You"
    static let skip = "Skip"
    static let retry = "Retry"
    static let discard = "Discard"
    static let sending = "Sending…"
    static let retrying = "Waiting to send"
    static let failed = "Not sent"

    static let about = "About Skip"
    static let aboutTitle = "Skip is your workspace's engineering manager"
    static let aboutBody = "Skip is Agent Relay's lead agent. Tell it what you want done: it turns goals into projects, hands the work to the agents that own it, follows up until it is finished, and brings you only the decisions that need you."
    static let abilitiesTitle = "What Skip can do"
    static let examplesTitle = "Try asking"

    /// What Skip does, from its published skills, in words for anyone.
    static let abilities: [(symbol: String, title: String, detail: String)] = [
        ("flag.checkered", "Run a project end to end",
         "Give it a goal. It writes the brief and milestones, staffs it with the right agent, and tracks it to done."),
        ("arrowshape.turn.up.right", "Delegate and follow up",
         "It hands work to the agent that owns it, chases agents that go quiet, and escalates with a ready fix."),
        ("checkmark.seal", "Approvals",
         "It checks what is already approved, approves what it can on evidence it checked, and asks you when the risk is unclear or an action cannot be undone."),
        ("chart.bar.doc.horizontal", "Workspace status",
         "Ask what is happening: which agents are active, what is blocked, and what needs you."),
    ]

    static let examples = [
        "What needs my attention today?",
        "Who is working on what right now, and is anyone stuck?",
        "Is anything waiting on my approval?",
    ]

    static func status(_ status: SkipStatus) -> String {
        switch status {
        case .accepted: return "Sent"
        case .delivered: return "Delivered"
        case .read: return "Read"
        case .replied: return "Replied"
        case .failed: return "Failed"
        }
    }
}

/// The signed-in person's General conversation with Skip, through the
/// core's `skip_panel.*` methods. The core holds the token, the outbox and
/// the saved conversation; this keeps only what is on screen.
@MainActor
@Observable
final class SkipPanelModel {
    static let layoutKey = "skipPanelLayout"
    /// How often the conversation is read while the panel shows it.
    static let refreshInterval: Duration = .seconds(20)

    private(set) var state: SkipPanelState?
    var draft = ""
    private(set) var isRefreshing = false
    private(set) var isLoadingEarlier = false
    private(set) var isSending = false
    private(set) var isSettingPending = false
    /// The core's sentence for the last failed action.
    private(set) var error: String?
    var layout: SkipPanelLayout {
        didSet { defaults.set(layout.rawValue, forKey: Self.layoutKey) }
    }

    @ObservationIgnored private let client: CoreClient
    @ObservationIgnored private let defaults: UserDefaults
    /// Whose conversation is on screen; a change clears it at once.
    @ObservationIgnored private var identity = ""

    init(client: CoreClient, defaults: UserDefaults = .standard) {
        self.client = client
        self.defaults = defaults
        layout = defaults.string(forKey: Self.layoutKey).flatMap(SkipPanelLayout.init(rawValue:)) ?? .expanded
    }

    var isEnabled: Bool { state?.enabled ?? false }
    var canSend: Bool {
        state?.access == .granted && !isSending && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Reads the panel for `identity` and keeps it current until cancelled.
    func run(identity: String) async {
        if identity != self.identity {
            self.identity = identity
            state = nil
            error = nil
            draft = ""
        }
        await load()
        await refresh()
        while !Task.isCancelled {
            try? await Task.sleep(for: Self.refreshInterval)
            guard !Task.isCancelled else { return }
            if isEnabled { await refresh() } else { await load() }
        }
    }

    /// What the core has saved, without asking Agent Relay.
    func load() async {
        let identity = self.identity
        if let loaded = try? await client.skipPanelState(), identity == self.identity { state = loaded }
    }

    func refresh() async {
        guard isEnabled, !isRefreshing else { return }
        let identity = self.identity
        isRefreshing = true
        defer { isRefreshing = false }
        if let loaded = try? await client.skipPanelRefresh(), identity == self.identity { state = loaded }
    }

    func loadEarlier() async {
        guard state?.hasEarlier == true, !isLoadingEarlier else { return }
        let identity = self.identity
        isLoadingEarlier = true
        defer { isLoadingEarlier = false }
        if let loaded = try? await client.skipPanelEarlier(), identity == self.identity { state = loaded }
    }

    /// Sends the draft. The box clears at once; a refusal puts the text back.
    func send() async {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend, !text.isEmpty else { return }
        let identity = self.identity
        draft = ""
        error = nil
        isSending = true
        defer { isSending = false }
        do {
            let sent = try await client.skipPanelSend(SkipSendParams(clientId: UUID().uuidString, text: text))
            guard identity == self.identity else { return }
            state = sent
        } catch {
            guard identity == self.identity else { return }
            if draft.isEmpty { draft = text }
            self.error = error.localizedDescription
        }
    }

    func retry(_ outgoing: SkipOutgoing) async {
        await act { try await self.client.skipPanelRetry(SkipOutgoingParams(clientId: outgoing.clientId)) }
    }

    func discard(_ outgoing: SkipOutgoing) async {
        await act { try await self.client.skipPanelDiscard(SkipOutgoingParams(clientId: outgoing.clientId)) }
    }

    func setEnabled(_ enabled: Bool) async {
        guard !isSettingPending else { return }
        isSettingPending = true
        defer { isSettingPending = false }
        await act { try await self.client.skipPanelSetEnabled(SkipEnabledParams(enabled: enabled)) }
        if enabled { await refresh() }
    }

    private func act(_ call: @escaping () async throws -> SkipPanelState) async {
        let identity = self.identity
        error = nil
        do {
            let changed = try await call()
            if identity == self.identity { state = changed }
        } catch {
            if identity == self.identity { self.error = error.localizedDescription }
        }
    }
}
