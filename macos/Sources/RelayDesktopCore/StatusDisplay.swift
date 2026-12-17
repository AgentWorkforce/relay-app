import Foundation

/// The uploader's stage as the app words it. The core decides the stage
/// (`uploader.status`); this is presentation only.
public enum DisplayState: Equatable, Hashable {
    case notRunning
    case paused
    /// Carries the probe's sentence.
    case needsAttention(String)
    case conflict
    case offline
    case preparing
    case uploading
    case upToDate
}

/// What the menu panel and the status bar say about uploads, from one
/// `uploader.status` answer.
public struct StatusViewModel: Equatable {
    public let state: DisplayState
    public let headline: String
    public let detail: String?
    public let acknowledgedRecords: Int
    public let pendingRecords: Int
    public let quarantinedRecords: Int
    public let sharedSessions: Int
    public let totalSessions: Int
    public let lastUpload: Date?
    public let isPaused: Bool
    public let isJournalFull: Bool
    /// A problem that is not retried on its own stopped uploads, and retrying
    /// is what the person can do about it. A sign-in failure is fixed by
    /// signing in, not by retrying.
    public let canRetryUploads: Bool
    /// The sentence naming the sessions the server refused, while the other
    /// sessions keep uploading.
    public let refusedSessions: String?
    /// The refused sessions, as `UploadSession.id` ("source:sessionId").
    public let refusedSessionKeys: Set<String>
    /// Records waiting to send, without the refused sessions' records.
    public let sendableRecords: Int

    public init(status: UploaderStatus) {
        let delivery = status.delivery
        let skipped = max(0, delivery.skippedRecords)
        let quarantined = max(0, delivery.quarantinedRecords)
        let message = status.stageMessage
        let state: DisplayState
        switch status.stage {
        case .notRunning: state = .notRunning
        case .paused: state = .paused
        case .needsAttention: state = .needsAttention(message ?? "Uploads need attention.")
        case .conflict: state = .conflict
        case .offline: state = .offline
        case .preparing: state = .preparing
        case .uploading: state = .uploading
        case .upToDate: state = .upToDate
        }
        self.state = state
        if state == .upToDate && status.sharingMode == .selected && status.sessions.total > 0 && status.sessions.shared == 0 {
            headline = "Choose sessions to upload"
            detail = "No sessions are enabled for upload. Select sessions below to get started."
        } else if status.collectorReplacing && state == .preparing {
            headline = "Replacing the uploader"
            detail = "The updated uploader will resume automatically when the current capture stops."
        } else if status.upgrading && state == .preparing {
            headline = "Upgrading local history"
            detail = message ?? "Uploads continue when the upgrade finishes."
        } else if state == .preparing && !delivery.bootstrapComplete {
            headline = "Preparing uploads"
            detail = "Preparing enabled sessions. Upload completion has not been confirmed yet."
        } else {
            headline = Self.headline(for: state)
            let stageDetail: String?
            if state == .conflict {
                stageDetail = message ?? "\(quarantined) records quarantined after a receiver conflict. Other records can continue uploading."
            } else if (state == .upToDate || state == .uploading) && skipped > 0 {
                let skippedDetail = skipped == 1 ? "1 record was skipped during upload." : "\(skipped) records were skipped during upload."
                if state == .uploading, let message, !message.isEmpty {
                    stageDetail = "\(message) \(skippedDetail)"
                } else {
                    stageDetail = skippedDetail
                }
            } else {
                stageDetail = Self.detail(for: state, message: message)
            }
            // Refused sessions are named while the rest upload; any other
            // stage says what matters more.
            let refused = (state == .upToDate || state == .uploading)
                ? Self.refusedSessionsDetail(delivery.refusedSessions ?? [], refusingAll: delivery.refusingAll != nil) : nil
            switch (stageDetail, refused) {
            case let (first?, second?): detail = Self.then(first, second)
            case let (first, second): detail = first ?? second
            }
        }
        acknowledgedRecords = max(0, delivery.acknowledgedRecords)
        pendingRecords = max(0, delivery.pendingRecords)
        quarantinedRecords = quarantined
        sharedSessions = status.sessions.shared
        totalSessions = status.sessions.total
        lastUpload = BridgeTime.date(milliseconds: delivery.lastAcknowledgedMs)
        isPaused = status.paused
        isJournalFull = status.journalFull
        refusedSessions = Self.refusedSessionsDetail(delivery.refusedSessions ?? [], refusingAll: delivery.refusingAll != nil)
        refusedSessionKeys = Set((delivery.refusedSessions ?? []).map { "\($0.source):\($0.sessionId)" })
        let refusedRecords = (delivery.refusedSessions ?? []).reduce(0) { $0 + max(0, $1.records) }
        // Read from `delivery`: a struct reads none of its own properties
        // before all are set.
        sendableRecords = max(0, max(0, delivery.pendingRecords) - refusedRecords)
        // A stop, a transient failure that has lasted, or an older ai-hist
        // uploader's hold: Retry tries again at once instead of after the
        // backoff. A rate limit waits as the receiver asked, and a sign-in
        // is fixed by signing in.
        canRetryUploads = status.stage == .needsAttention
            && ((delivery.stopped && delivery.failureCode != .authenticationRequired)
                || delivery.failureCode == .transient || delivery.failureCode == .legacyUploaderActive)
    }

    public var symbol: String {
        switch state {
        case .upToDate: return "checkmark.circle"
        case .preparing: return "clock"
        case .paused: return "pause.circle"
        case .offline: return "wifi.slash"
        case .needsAttention: return "exclamationmark.circle"
        case .conflict: return "exclamationmark.triangle"
        case .notRunning: return "stop.circle"
        case .uploading: return "arrow.up.circle"
        }
    }

    /// `detail` and then `sentence`, ending `detail` with a full stop first
    /// when it has none. Linux joins the same (desktop-core `then`).
    public static func then(_ detail: String, _ sentence: String) -> String {
        guard let last = detail.last, ".!?…".contains(last) else { return "\(detail). \(sentence)" }
        return "\(detail) \(sentence)"
    }

    public static func headline(for state: DisplayState) -> String {
        switch state {
        case .notRunning: return "Not running"
        case .paused: return "Paused"
        case .needsAttention: return "Needs attention"
        case .conflict: return "Delivery conflict"
        case .offline: return "Offline — retrying"
        case .preparing: return "Checking for updates"
        case .uploading: return "Uploading…"
        case .upToDate: return "Up to date"
        }
    }

    /// The sentence naming the sessions the server refused and its reasons;
    /// Linux words it the same (desktop-core `refused_sessions_detail`).
    /// While the server refuses everything, nothing else uploads either.
    public static func refusedSessionsDetail(_ sessions: [RefusedUploadSession], refusingAll: Bool = false) -> String? {
        guard let first = sessions.first else { return nil }
        var reasons: [String] = []
        for session in sessions {
            let reason = session.reason.replacingOccurrences(of: "_", with: " ")
            if !reasons.contains(reason) { reasons.append(reason) }
        }
        let reasonText = reasons.joined(separator: ", ")
        let keep = refusingAll
            ? "retried automatically; nothing new is sent until the server accepts one."
            : "retried automatically; other sessions keep uploading."
        func label(_ session: RefusedUploadSession) -> String {
            let id = String(session.sessionId.prefix(8))
            return id.isEmpty ? session.source : "\(session.source) \(id)"
        }
        if sessions.count == 1 {
            return "The server refused uploads from \(label(first)) (\(reasonText)). Its records are kept and \(keep)"
        }
        var labels = sessions.prefix(3).map(label).joined(separator: ", ")
        if sessions.count > 3 { labels += " and \(sessions.count - 3) more" }
        return "The server refused uploads from \(sessions.count) sessions: \(labels) (\(reasonText)). Their records are kept and \(keep)"
    }

    static func detail(for state: DisplayState, message: String?) -> String? {
        switch state {
        case .notRunning: return "Agent Relay is starting the uploader again."
        case .paused: return "Nothing is uploaded until you resume."
        case .needsAttention(let sentence): return sentence
        case .conflict: return message ?? "Receiver-proven records were quarantined. Inspect conflicts for repair."
        case .offline:
            if let message, !message.isEmpty { return message }
            return "Agent Relay will try again shortly."
        case .preparing: return "Checking session changes in the background."
        case .uploading:
            if let message, !message.isEmpty { return message }
            return nil
        case .upToDate: return "Monitoring for new session activity."
        }
    }
}
