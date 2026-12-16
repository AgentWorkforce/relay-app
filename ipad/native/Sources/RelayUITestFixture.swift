#if DEBUG
import Foundation
import SwiftUI

/// Canned Relaycast responses for UI tests, enabled only in Debug builds with
/// the `-RelayUITestConversations` launch argument. It lets the Messages list
/// be exercised on a simulator that is not signed in. `-RelayUITestNewMessage`
/// gives one conversation a newer incoming message, unread in /inbox until
/// the app posts its read receipt, and `-RelayUITestReset` forgets the
/// fixture account's hidden conversations and old device-local unread cursor
/// and expands the sidebar. `-RelayUITestOldSeenCursor` then saves such a
/// cursor, as an older build did, that had already seen the reviewer's newer
/// message. `-RelayUITestUnreadOrder` serves four conversations, two of them
/// unread, interleaved by time (see `UnreadOrder`).
enum RelayUITestFixture {
    static let enabled = ProcessInfo.processInfo.arguments.contains("-RelayUITestConversations")
    private static let me = "ui-test-person"
    private static var newer: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestNewMessage") }
    /// The fixture person's immutable agent ID, as a Cloud credential would
    /// give it, with `-RelayUITestPersonProof`; otherwise none.
    static var personAgentID: String? {
        ProcessInfo.processInfo.arguments.contains("-RelayUITestPersonProof") ? "a_\(me)" : nil
    }
    /// `-RelayUITestReceiptHistory`: earlier messages to the builder, one
    /// read, one with no delivery evidence and one not accepted yet.
    private static var receiptHistory: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestReceiptHistory") }

    /// A deliveries answer with one row: accepted at `accepted` (queued when
    /// nil), with settlement and explicit consume evidence at `consumed`.
    static func deliveries(_ message: String, to name: String, agentID: String, accepted: String?, consumed: String?) -> JSONObject {
        var row: JSONObject = ["id": "d_\(message)", "agent_id": agentID, "agent_name": name,
                               "status": accepted == nil ? "queued" : "acked", "state": accepted == nil ? "queued" : "consumed"]
        if let accepted {
            row["accepted_at"] = accepted
            row["acked_at"] = accepted
            row["read_at"] = accepted
        }
        if let consumed {
            for (field, kind) in [("settlement", "native_accepted"), ("explicit_consume", "explicit_consume")] {
                row[field] = ["message_id": message, "evidence_id": "e_\(kind)", "kind": kind, "adapter": "ui-adapter",
                              "session_id": "session-\(name)", "turn_id": NSNull(), "source_at": NSNull(),
                              "source_authority": NSNull(), "observed_at": consumed, "delivery_id": "d_\(message)",
                              "recipient_agent_id": agentID, "recorded_at": consumed] as JSONObject
            }
        }
        return ["message_id": message, "deliveries": [row]]
    }
    private static var unreadOrder: Bool { ProcessInfo.processInfo.arguments.contains("-RelayUITestUnreadOrder") }

    static func prepare() {
        guard enabled else { return }
        UserDefaults.standard.set(me, forKey: "relay.mobileName")
        UserDefaults.standard.set("ui-test-workspace", forKey: "relay.workspaceID")
        if SessionLogFixture.enabled { UserDefaults.standard.set(SessionLogFixture.workspace, forKey: "relay.workspaceID") }
        UserDefaults.standard.set("UI Test", forKey: "relay.workspaceName")
        UserDefaults.standard.set("cloud", forKey: "relay.messagingIdentitySource")
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestReset") {
            UserDefaults.standard.removeObject(forKey: WorkspaceSidebarLayout.collapsedKey)
            for suffix in ["hidden", "seen", "baseline", "carryOverFailures"] {
                UserDefaults.standard.removeObject(forKey: "relay.mobileUnread.ui-test-workspace.\(me).\(suffix)")
            }
        }
        if ProcessInfo.processInfo.arguments.contains("-RelayUITestOldSeenCursor") {
            UserDefaults.standard.set(["dm_reviewer": "m_reviewer_2"], forKey: "relay.mobileUnread.ui-test-workspace.\(me).seen")
            UserDefaults.standard.set(true, forKey: "relay.mobileUnread.ui-test-workspace.\(me).baseline")
        }
    }

    /// Answers every Relaycast request in unit tests that drive RelayClient,
    /// so they need no account, token or network.
    static var unitTestResponder: ((_ path: String, _ method: String, _ body: JSONObject?) -> Any?)?

    static func response(_ path: String, method: String = "GET", body: JSONObject? = nil) -> Any? {
        if let unitTestResponder { return unitTestResponder(path, method, body) }
        guard enabled else { return nil }
        if let log = AgentSessionLogFixture.response(path) { return log }
        if path == "/dm/conversations/all" || path.hasPrefix("/console/messages?") { return [JSONObject]() }
        if let handoff = MobileHandoffFixture.response(path, method: method, body: body) { return handoff }
        if let fork = SessionForkFixture.response(path, method: method, body: body) { return fork }
        if let question = QuestionCardFixture.response(path, method: method, body: body) { return question }
        if let skip = AlphaSkipFixture.response(path, method: method, body: body, me: me) { return skip }
        // The server's read state: a read receipt for the newest incoming
        // message makes its conversation read. An unknown ID gets an empty
        // answer here (the server answers 404).
        if method == "POST", let id = RelayUITestReadPosts.messageID(readPath: path) {
            RelayUITestReadPosts.shared.record(id)
            return JSONObject()
        }
        if unreadOrder, let answer = UnreadOrder.response(path) { return answer }
        if path == "/inbox" {
            let unread = newer && !RelayUITestReadPosts.shared.posted.contains("m_reviewer_2")
            return RelayUITestReadPosts.inbox(unread ? [["conversation_id": "dm_reviewer", "from": "reviewer", "unread_count": 1,
                                                          "last_message": ["id": "m_reviewer_2", "text": "One more thing on the PR",
                                                                           "created_at": "2026-10-08T12:05:00.000Z"]]] : [])
        }
        if path == "/dm/conversations" {
            return [
                thread("dm_reviewer", peer: "reviewer", messageID: newer ? "m_reviewer_2" : "m_reviewer_1",
                       text: newer ? "One more thing on the PR" : "Review is done"),
                thread("dm_builder", peer: "builder", messageID: "m_builder_1", text: "Build passed"),
                thread("dm_sam", peer: "sam-lee", messageID: "m_sam_1", text: "Lunch at noon?"),
            ] + [AlphaSkipFixture.threadRow(me: me)].compactMap { $0 }
        }
        // Newest first, as Relaycast returns them. The builder's software
        // accepted the person's last message; the reviewer's has not.
        if path.hasPrefix("/dm/dm_builder/messages") {
            return [message("m_me_builder", from: me, text: "Ship it"), message("m_builder_1", from: "builder", text: "Build passed")]
                + (receiptHistory ? [("waiting", "Tag the commit"), ("unproven", "Watch the checks"), ("read", "Start the build")].map {
                    var row = message("m_me_builder_\($0.0)", from: me, text: $0.1)
                    row["created_at"] = "2026-10-08T11:40:00.000Z"
                    return row
                } : [])
        }
        if path.hasPrefix("/dm/dm_reviewer/messages") {
            let history = [message("m_me_reviewer", from: me, text: "Thanks"), message("m_reviewer_1", from: "reviewer", text: "Review is done")]
            return newer ? [message("m_reviewer_2", from: "reviewer", text: "One more thing on the PR")] + history : history
        }
        if path == "/messages/m_me_builder/deliveries" {
            // `-RelayUITestConsumeEvidence`: the builder's adapter attested an explicit consume.
            return deliveries("m_me_builder", to: "builder", agentID: "a_builder", accepted: "2026-10-08T12:01:00.000Z",
                              consumed: ProcessInfo.processInfo.arguments.contains("-RelayUITestConsumeEvidence")
                                  ? "2026-10-08T12:04:00.000Z" : nil)
        }
        if receiptHistory {
            switch path {
            case "/messages/m_me_builder_read/deliveries":
                return deliveries("m_me_builder_read", to: "builder", agentID: "a_builder",
                                  accepted: "2026-10-08T11:41:00.000Z", consumed: "2026-10-08T11:43:00.000Z")
            case "/messages/m_me_builder_waiting/deliveries":
                return deliveries("m_me_builder_waiting", to: "builder", agentID: "a_builder", accepted: nil, consumed: nil)
            default: break
            }
        }
        if path.hasSuffix("/readers") { return [JSONObject]() }
        if path.hasPrefix("/dm/") { return [JSONObject]() }
        // A group chat with a person and an agent; the person has joined
        // #launch but not #general.
        if path == "/channels" {
            return [["name": "launch", "topic": "Launch prep", "member_count": 3],
                    ["name": "general", "member_count": 12]] as [JSONObject]
        }
        if path == "/agents/\(me)" {
            return ["name": me, "type": "human", "channels": [["name": "launch"]]] as JSONObject
        }
        if path.hasPrefix("/channels/launch/messages") {
            return [message("m_launch_4", from: "pat-doe", text: "Count me in"),
                    message("m_launch_3", from: me, text: "Shipping Friday"),
                    message("m_launch_2", from: "builder", text: "Build is green"),
                    message("m_launch_1", from: "sam-lee", text: "Are we on track?")]
        }
        if path.hasPrefix("/channels/") { return [JSONObject]() }
        // A person who has since left the roster.
        if path == "/agents/pat-doe" {
            return ["name": "pat-doe", "type": "human", "persona": "Pat Doe", "status": "offline"] as JSONObject
        }
        // Another person in the workspace, as Cloud registers them.
        if path == "/agents/sam-lee" {
            return ["name": "sam-lee", "type": "human", "persona": "Sam Lee",
                    "address": "sam-lee@cloud-1234567890", "status": "online",
                    "metadata": ["source": "cloud-person", "role": "person"]] as JSONObject
        }
        if path == "/agents" || path == "/agents?status=active" || path == "/agents?status=all" {
            let departed = ProcessInfo.processInfo.arguments.contains("-RelayUITestDepartedPeer")
            let mixed = ProcessInfo.processInfo.arguments.contains("-RelayUITestMixedPresence")
            let offlinePerson = ProcessInfo.processInfo.arguments.contains("-RelayUITestOfflinePerson")
            let reviewer: JSONObject = ["name": "reviewer", "status": departed ? "idle" : mixed ? "online" : "active",
                                         "address": "reviewer@test-mini-123",
                                         "metadata": ["host": "Test Mini.local", "source": "relay-desktop",
                                                      "session_id": "session-reviewer", "cli": "codex"]]
            var roster: [JSONObject] = [
                ["name": me, "type": "human", "persona": "My Own Profile", "status": "active"],
                ["name": "reviewer-before-rename", "status": "active",
                 "metadata": ["renamed_to": "reviewer", "source": "relay-desktop"]],
                ["name": "builder", "status": mixed ? "waiting" : "active", "address": "builder@test-mini-456",
                 "metadata": (["host": "test-mini", "session_id": "session-builder", "cli": "claudecode"] as JSONObject).merging(mixed ? ["activity": ["turn": "working", "doing": "Running the fixture checks"]] : [:]) { first, _ in first }],
                ["name": "sam-lee", "type": "human", "persona": "Sam Lee",
                 "address": "sam-lee@cloud-1234567890", "status": offlinePerson ? "offline" : "active"],
            ]
            if !departed || path != "/agents?status=active" { roster.append(reviewer) }
            if AgentSessionLogFixture.enabled, let index = roster.firstIndex(where: { $0["name"] as? String == "builder" }) {
                roster[index]["id"] = "fixture-builder"
                var metadata = roster[index]["metadata"] as? JSONObject ?? [:]
                metadata["session_title"] = "Verify the staging rollout"
                if SessionLogFixture.enabled { metadata["session_id"] = SessionLogFixture.session }
                metadata["activity"] = ["turn": "working", "doing": "Comparing the staging migration receipts",
                                        "updated_ms": AgentSessionLogFixture.observed.timeIntervalSince1970 * 1000]
                roster[index]["metadata"] = metadata
            }
            if ProcessInfo.processInfo.arguments.contains("-RelayUITestSessionSearch") {
                roster.append(["id": "fixture-remote-registration", "name": "fix-owner-approval-attest",
                    "address": "fix-owner-approval-attest@remote-mini.example.test", "status": "active",
                    "metadata": ["source": "relay-desktop", "host": "remote-mini", "session_id": "fixture-remote-session",
                                 "cli": "codex", "session_title": "Verify Owner Inbox approvals"]])
            }
            // `-RelayUITestTypedAgent`: the builder's record states that it is an agent.
            if ProcessInfo.processInfo.arguments.contains("-RelayUITestTypedAgent"),
               let index = roster.firstIndex(where: { $0["name"] as? String == "builder" }) {
                roster[index]["type"] = "agent"
                if AgentSessionLogFixture.enabled {
                    roster.append(["name": "scout", "type": "agent", "status": "active", "address": "scout@test-mini-456",
                                   "metadata": ["host": "test-mini", "session_id": "session-scout", "cli": "codex"]])
                }
            }
            if OwnerApprovalFixture.enabled { roster.append(OwnerApprovalFixture.planner) }
            if AlphaSkipFixture.enabled { roster.append(AlphaSkipFixture.lead) }
            if unreadOrder { roster.append(UnreadOrder.tester) }
            return (path == "/agents?status=active" ? roster.filter { $0["status"] as? String == "active" } : roster).map {
                var row = $0
                row["last_seen"] = Date.ISO8601FormatStyle(includingFractionalSeconds: true).format(Date())
                return row
            }
        }
        if path.hasPrefix("/agents") || path == "/nodes" { return [JSONObject]() }
        return JSONObject()
    }

    static func peopleResponse() -> JSONObject? {
        guard enabled else { return nil }
        // An unsafe URL deterministically exercises the initials fallback
        // without allowing a UI test to contact a profile provider.
        let photo = ProcessInfo.processInfo.arguments.contains("-RelayUITestProfilePhoto")
        return ["people": [["handle": "sam-lee", "displayName": "Sam Lee",
                             "avatarUrl": photo ? "https://relay-profile-fixture.invalid/sam.png"
                                                : "http://example.invalid/sam.png"]]]
    }

    static var delaysPeople: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestDelayedProfilePhoto")
    }

    static var photoProtocolClasses: [AnyClass]? {
        enabled ? [RelayUITestPhotoProtocol.self] : nil
    }

    static func summarySearchResponse(_ query: String, cursor: String?) -> JSONObject? {
        guard enabled else { return nil }
        let normalized = SummarySearchQuery.normalize(query).lowercased()
        let rows: [JSONObject] = [
            ["sessionId": "session-reviewer", "source": "codex", "summary": "Mobile release review",
             "agentName": "reviewer",
             "search": ["snippet": "Confirmed the release checklist and CI status before distribution.",
                        "matchedBy": ["keyword", "semantic"]],
             "createdAt": "2026-10-18T17:30:00.000Z", "lastTs": "2026-10-18T18:30:00.000Z",
             "sessionURL": "https://agentrelay.com/sessions/session-reviewer"],
            ["sessionId": "session-builder", "source": "claudecode", "summary": "iOS summary search",
             "agentName": "builder",
             "search": ["snippet": "The iOS build passed after adding coverage for session summaries.",
                        "matchedBy": ["semantic"]],
             "createdAt": "2026-10-17T16:15:00.000Z", "lastTs": "2026-10-17T17:15:00.000Z",
             "sessionURL": "https://agentrelay.com/sessions/session-builder"],
        ]
        let matches = rows.filter {
            normalized == "release" ||
                (($0["summary"] as? String) ?? "").localizedCaseInsensitiveContains(normalized) ||
                ((($0["search"] as? JSONObject)?["snippet"] as? String) ?? "")
                    .localizedCaseInsensitiveContains(normalized)
        }
        let page: [JSONObject]
        let next: Any
        if cursor == nil, matches.count > 1 {
            page = [matches[0]]
            next = "summary-page+2"
        } else if cursor == "summary-page+2" {
            // Repeat the boundary row so the UI test also proves de-duplication.
            page = matches.isEmpty ? [] : [matches[0]] + Array(matches.dropFirst())
            next = NSNull()
        } else {
            page = matches
            next = NSNull()
        }
        return ["items": page, "members": [], "nextCursor": next, "error": false,
                "ranking": "hybrid", "now": 1_760_860_800_000]
    }

    /// `-RelayUITestRowSummaries` lets the list rows load their sessions'
    /// briefs from this fixture; without it rows show only what the roster
    /// states, as on a device that has not enabled summaries.
    static var rowSummariesEnabled: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestRowSummaries")
    }

    /// The Cloud analysis response for a row's session. The builder's
    /// session has no brief, so its row keeps the roster's text.
    static func rowSummaryResponse(sessionID: String) -> JSONObject? {
        guard rowSummariesEnabled, sessionID == "session-reviewer" else { return nil }
        return ["sessionId": sessionID, "requests": [JSONObject](),
                "analyses": [["id": "analysis-reviewer", "sessionId": sessionID, "sourceProvider": "codex",
                              "status": "completed",
                              "result": ["brief": ["title": "Mobile release review",
                                                   "description": "Checked the release checklist\nand the CI status."]]]]]
    }

    static var summarySearchIsOffline: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestSummarySearchOffline")
    }

    static var summarySearchFails: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestSummarySearchError")
    }

    static var delaysSummarySearch: Bool {
        enabled && ProcessInfo.processInfo.arguments.contains("-RelayUITestSummarySearchDelay")
    }

    private static func message(_ id: String, from sender: String, text: String) -> JSONObject {
        ["id": id, "agent_name": sender, "agent_id": "a_\(sender)", "text": text, "created_at": "2026-10-08T12:00:00.000Z"]
    }

    /// `-RelayUITestUnreadOrder`: four conversations, newest first as the
    /// server lists them: reviewer (read), builder (unread), sam-lee (read)
    /// and tester (unread). Each unread one is listed in /inbox until a read
    /// receipt for its newest incoming message is recorded. All text is
    /// invented.
    private enum UnreadOrder {
        static let tester: JSONObject = ["name": "tester", "status": "active", "address": "tester@test-mini-789",
                                         "metadata": ["host": "test-mini", "source": "relay-desktop", "cli": "codex"]]
        private static let times = ["reviewer": "2026-10-08T12:40:00.000Z", "builder": "2026-10-08T12:30:00.000Z",
                                    "sam-lee": "2026-10-08T12:20:00.000Z", "tester": "2026-10-08T12:10:00.000Z"]

        static func response(_ path: String) -> Any? {
            switch path {
            case "/inbox":
                let read = RelayUITestReadPosts.shared.posted
                let unread = [("dm_builder", "builder", "m_builder_1", "Build passed"),
                              ("dm_tester", "tester", "m_tester_1", "Checks are green")]
                    .filter { !read.contains($0.2) }
                    .map { entry -> JSONObject in
                        ["conversation_id": entry.0, "from": entry.1, "unread_count": 1,
                         "last_message": ["id": entry.2, "text": entry.3, "created_at": times[entry.1]!] as JSONObject]
                    }
                return RelayUITestReadPosts.inbox(unread)
            case "/dm/conversations":
                return [
                    thread("dm_reviewer", peer: "reviewer", messageID: "m_reviewer_1", text: "Review is done"),
                    thread("dm_builder", peer: "builder", messageID: "m_builder_1", text: "Build passed"),
                    thread("dm_sam", peer: "sam-lee", messageID: "m_sam_1", text: "Lunch at noon?"),
                    thread("dm_tester", peer: "tester", messageID: "m_tester_1", text: "Checks are green"),
                ].map { item -> JSONObject in
                    var item = item
                    let peer = (item["participants"] as? [JSONObject])?.last?["agent_name"] as? String ?? ""
                    var last = item["last_message"] as? JSONObject ?? [:]
                    last["created_at"] = times[peer]
                    item["last_message"] = last
                    return item
                }
            // Newest first; each newest message is the incoming one the
            // conversation list reports, so opening it posts that read.
            case _ where path.hasPrefix("/dm/dm_builder/messages"):
                return [message("m_builder_1", from: "builder", text: "Build passed", at: times["builder"]!),
                        message("m_me_builder", from: me, text: "Ship it", at: "2026-10-08T12:25:00.000Z")]
            case _ where path.hasPrefix("/dm/dm_tester/messages"):
                return [message("m_tester_1", from: "tester", text: "Checks are green", at: times["tester"]!)]
            case "/agents/tester":
                return tester
            default:
                return nil
            }
        }

        private static func message(_ id: String, from sender: String, text: String, at time: String) -> JSONObject {
            var row = RelayUITestFixture.message(id, from: sender, text: text)
            row["created_at"] = time
            return row
        }
    }

    private static func thread(_ id: String, peer: String, messageID: String, text: String) -> JSONObject {
        [
            "id": id,
            "participants": [["agent_name": me, "agent_id": "a_me"], ["agent_name": peer, "agent_id": "a_\(peer)"]],
            "last_message": ["id": messageID, "agent_id": "a_\(peer)", "agent_name": peer, "text": text],
        ]
    }
}

/// Read receipts (POST /messages/<id>/read) the UI fixtures received, in
/// order. All fixtures record here, so the probe below can show them.
final class RelayUITestReadPosts: ObservableObject, @unchecked Sendable {
    static let shared = RelayUITestReadPosts()
    private let lock = NSLock()
    private var recorded: [String] = []
    @Published private(set) var ids: [String] = []

    var posted: [String] {
        lock.lock()
        defer { lock.unlock() }
        return recorded
    }

    func record(_ id: String) {
        lock.lock()
        recorded.append(id)
        let all = recorded
        lock.unlock()
        DispatchQueue.main.async { self.ids = all }
    }

    /// The message ID of a read receipt's path, or nil for any other path.
    static func messageID(readPath path: String) -> String? {
        guard path.hasPrefix("/messages/"), path.hasSuffix("/read") else { return nil }
        let id = path.dropFirst("/messages/".count).dropLast("/read".count)
        guard !id.isEmpty, !id.contains("/") else { return nil }
        return String(id).removingPercentEncoding ?? String(id)
    }

    /// A `GET /inbox` answer, shaped like Relaycast's.
    static func inbox(_ unreadDMs: [JSONObject]) -> JSONObject {
        ["unread_channels": [JSONObject](), "mentions": [JSONObject](), "unread_dms": unreadDMs,
         "recent_reactions": [JSONObject]()]
    }
}

/// An invisible element listing the recorded read receipts for UI tests.
/// With `-RelayUITestSessionEventsDelay` it also shows the control that
/// releases the held session events, mid-height on the leading edge, clear
/// of the bars and the composer.
struct RelayUITestReadPostsProbe: View {
    @ObservedObject private var posts = RelayUITestReadPosts.shared
    @ObservedObject private var gate = SessionEventsGate.shared

    var body: some View {
        ZStack(alignment: .topLeading) {
            Color.clear
                .frame(width: 1, height: 1)
                .allowsHitTesting(false)
                .accessibilityElement()
                .accessibilityLabel(posts.ids.isEmpty ? "none" : posts.ids.joined(separator: ","))
                .accessibilityIdentifier("ui-test-read-posts")
            if SessionEventsFixture.delaysFirstPage {
                releaseSessionEvents
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
            }
        }
    }

    /// Reads "held", "released" or "timed out".
    private var releaseSessionEvents: some View {
        Button {
            SessionEventsFixture.releaseFirstPage()
        } label: {
            Color.orange.opacity(0.35)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Release session events")
        .accessibilityValue(gate.state.rawValue)
        .accessibilityIdentifier("ui-test-release-session-events")
    }
}

/// No UI fixture can fetch a real profile image or share cookies externally.
private final class RelayUITestPhotoProtocol: URLProtocol {
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }

    override func startLoading() {
        guard let url = request.url, url.host == "relay-profile-fixture.invalid" else {
            client?.urlProtocol(self, didFailWithError: URLError(.resourceUnavailable))
            return
        }
        let png = Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGNkYPjPwMDAxMDAwMDAAAALHwEDmIWXfgAAAABJRU5ErkJggg==")!
        let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                                       headerFields: ["Content-Type": "image/png"])!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        client?.urlProtocol(self, didLoad: png)
        client?.urlProtocolDidFinishLoading(self)
    }

    override func stopLoading() {}
}
#endif

