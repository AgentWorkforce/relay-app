import XCTest
@testable import AgentRelayiPad

/// Home's in-place chat with Skip: who Skip is, what is sent, which reply is taken,
/// what it links, and what is shown when Skip can't be reached.
@MainActor final class AlphaSkipThreadTests: XCTestCase {
    /// A scripted Skip: its DM history, which grows with a reply after the question arrives.
    @MainActor final class Stub: AlphaSkipTransport {
        var sent: [(text: String, to: String, key: String)] = []
        var history: [RelayMessage]? = []
        var accepts = true
        /// Answered on the read after the question was sent; nil never answers.
        var reply: ((String) -> String)?
        var reads = 0
        var chatReply: String?
        var chats: [[String]] = []
        func workspaceChat(_ question: String, history: [AlphaSkipThread.Entry]) async throws -> SkipWorkspaceReply? {
            chats.append(history.flatMap { [$0.question, $0.text] } + [question])
            return chatReply.map { SkipWorkspaceReply(text: $0) }
        }
        func send(_ text: String, to lead: RelayAgent, key: String) async -> Bool {
            sent.append((text, lead.name, key))
            guard accepts else { return false }
            history?.append(message("me-\(sent.count)", from: "ui-person", text: text))
            return true
        }
        func history(with lead: RelayAgent) async -> [RelayMessage]? {
            reads += 1
            if let reply, let last = sent.last, history?.contains(where: { $0.id == "skip-\(sent.count)" }) == false,
               history?.contains(where: { $0.id == "me-\(sent.count)" }) == true {
                history?.append(message("skip-\(sent.count)", from: "skip", text: reply(last.text)))
            }
            return history
        }
    }

    private static func message(_ id: String, from sender: String, text: String) -> RelayMessage {
        RelayMessage(["id": id, "agent_name": sender, "agent_id": "a_\(sender)", "text": text,
                      "created_at": "2026-12-15T12:00:00.000Z"], index: 0)
    }
    private func message(_ id: String, from sender: String, text: String) -> RelayMessage { Self.message(id, from: sender, text: text) }
    private func agent(_ name: String, address: String, type: String = "agent", renamed: String? = nil) -> RelayAgent {
        var metadata: JSONObject = [:]
        if let renamed { metadata["renamed_to"] = renamed }
        return RelayAgent(relay: ["id": "id-\(address)", "name": name, "address": address, "type": type,
                                  "status": "active", "metadata": metadata])
    }
    private var lead: RelayAgent { agent("skip", address: "skip@cloud") }
    private func request(_ id: String, agent name: String, kind: String = "approval", severity: String = "normal",
                         question: String? = nil) throws -> OwnerApprovalRequest {
        var value: [String: Any] = [
            "kind": kind, "request_id": id, "status": "pending", "severity": severity,
            "requester": ["agent_id": "a_\(name)", "name": name], "created_at": ISO8601DateFormatter().string(from: .now),
            "action_digest": String(repeating: "b", count: 64), "approve_url": "https://agentrelay.com/approvals/\(id)",
        ]
        if kind == "approval" { value["actions"] = [["class": "merge", "target": "demo/repo#\(id.count)"]] }
        else { value["question"] = question ?? "Which day should we use?" }
        return try OwnerApprovalCodec.decode(OwnerApprovalRequest.self, from: value)
    }
    /// Lets a started question reach its first wait.
    private func until(_ condition: () -> Bool) async {
        for _ in 0..<200 where !condition() { try? await Task.sleep(for: .milliseconds(1)) }
    }
    private func thread() -> AlphaSkipThread { AlphaSkipThread(pollInterval: .milliseconds(5), wait: .milliseconds(300)) }

    // MARK: Who Skip is

    func testChatRosterUsesFirstVisibleOccurrenceAndStopsAtOneHundred() {
        let agents = (0..<120).map { agent("agent-\($0)", address: "agent-\($0)@cloud") }
        let human = agent("person", address: "person@cloud", type: "human")
        let roster = AlphaSkip.chatRoster([human, agents[0], agents[1]] + agents, hidden: [agents[0].id])
        XCTAssertEqual(roster.map(\.id), agents[1...100].map(\.id))
    }

    func testChatRosterHandlesEmptyAndSingleAgentLists() {
        XCTAssertTrue(AlphaSkip.chatRoster([], hidden: []).isEmpty)
        XCTAssertEqual(AlphaSkip.chatRoster([lead], hidden: []).map(\.id), [lead.id])
    }

    func testTheLeadIsTheCloudAgentNamedSkip() {
        let cloud = agent("skip", address: "skip@cloud-1234567890")
        XCTAssertEqual(AlphaSkip.lead(in: [agent("builder", address: "builder@mini-1"), cloud])?.id, cloud.id)
        XCTAssertEqual(AlphaSkip.lead(in: [agent("Skip", address: "Skip@cloud")])?.name, "Skip")
    }
    func testAnAgentNamedSkipOnSomeonesComputerOrAPersonIsNotTheLead() {
        XCTAssertNil(AlphaSkip.lead(in: [agent("skip", address: "skip@desk-mini-12")]))
        XCTAssertNil(AlphaSkip.lead(in: [agent("skip", address: "skip@cloud", type: "human")]))
        XCTAssertNil(AlphaSkip.lead(in: [agent("skip-helper", address: "skip-helper@cloud")]))
        XCTAssertNil(AlphaSkip.lead(in: [agent("skip", address: "skip@cloud", renamed: "skip-2")]))
        XCTAssertNil(AlphaSkip.lead(in: []))
    }

    // MARK: Asking in place

    func testAQuestionStaysInTheThreadWithCheckingThenSkipsReply() async {
        let stub = Stub()
        stub.reply = { _ in "builder's build passed. reviewer finished the review." }
        let chat = thread()
        let asking = Task { await chat.ask("  What did the agents get done today?  ", lead: lead, transport: stub,
                                           waiting: { [] }, sessions: 4) }
        await until { chat.thinking != nil }
        XCTAssertEqual(chat.entries.first?.kind, .mine)
        XCTAssertEqual(chat.entries.first?.text, "What did the agents get done today?")
        XCTAssertEqual(chat.thinking, "Checking 4 sessions…")
        XCTAssertFalse(chat.isEmpty)
        await asking.value
        XCTAssertNil(chat.thinking)
        XCTAssertEqual(stub.sent.map(\.text), ["What did the agents get done today?"])
        XCTAssertEqual(stub.sent.map(\.to), ["skip"])
        XCTAssertEqual(chat.entries.count, 2)
        XCTAssertEqual(chat.entries[1].kind, .reply(linked: [], offersInbox: false))
        XCTAssertEqual(chat.entries[1].text, "builder's build passed. reviewer finished the review.")
        XCTAssertEqual(chat.entries[1].question, "What did the agents get done today?")
        XCTAssertEqual(chat.lastReply?.id, chat.entries[1].id)
    }
    func testAnOlderReplyInTheThreadIsNeverTakenForThisOne() async {
        let stub = Stub()
        stub.history = [message("old-1", from: "skip", text: "An answer from yesterday")]
        stub.reply = { _ in "Today's answer" }
        let chat = thread()
        await chat.ask("What did the agents get done today?", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(chat.entries.last?.text, "Today's answer")
    }
    func testOtherSendersAndTheDesktopTaskLineAreLeftOut() {
        let history = [message("a", from: "builder", text: "Not Skip"), message("b", from: "skip", text: "Done.\nSKIP_APP_TASK {\"version\":1}"),
                       message("c", from: "skip", text: "SKIP_APP_TASK {}")]
        XCTAssertEqual(AlphaSkip.reply(in: history, after: [], lead: "skip"), "Done.")
        XCTAssertNil(AlphaSkip.reply(in: history, after: ["b"], lead: "skip"))
    }
    func testWhileAReplyIsOnItsWayAnotherQuestionIsNotSent() async {
        let stub = Stub()
        stub.reply = { _ in "Answer" }
        let chat = thread()
        let first = Task { await chat.ask("What did the agents get done today?", lead: lead, transport: stub, waiting: { [] }, sessions: 1) }
        await until { chat.thinking != nil }
        await chat.ask("Who's waiting for me?", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        await first.value
        XCTAssertEqual(stub.sent.count, 1)
        XCTAssertEqual(chat.entries.filter { $0.kind == .mine }.count, 1)
    }
    func testEmptyQuestionsAreIgnored() async {
        let stub = Stub()
        let chat = thread()
        await chat.ask("   \n", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertTrue(chat.isEmpty)
        XCTAssertTrue(stub.sent.isEmpty)
    }

    // MARK: Linked requests and Open Inbox

    func testWhosWaitingLinksTheOpenRequestsUrgentFirstAndOffersTheInbox() async throws {
        let waiting = [try request("apq_one", agent: "planner"),
                       try request("huq_two", agent: "fixer", kind: "question", severity: "urgent"),
                       try request("apq_three", agent: "docs"), try request("apq_four", agent: "ops")]
        let stub = Stub()
        stub.reply = { _ in "Four agents are waiting for you." }
        let chat = thread()
        let asking = Task { await chat.ask("Who's waiting for me?", lead: lead, transport: stub, waiting: { waiting }, sessions: 6) }
        await until { chat.thinking != nil }
        XCTAssertEqual(chat.thinking, "Checking 4 open requests…")
        await asking.value
        guard case .reply(let linked, let offersInbox)? = chat.entries.last?.kind else { return XCTFail("no reply") }
        XCTAssertTrue(offersInbox)
        XCTAssertEqual(linked.map(\.id), ["huq_two", "apq_one", "apq_three"])
        XCTAssertEqual(linked.first?.agent, "fixer")
        XCTAssertEqual(linked.first?.kind, "question")
    }
    func testAReplyLinksOnlyTheRequestsOfAgentsItNames() throws {
        let waiting = [try request("apq_one", agent: "planner"), try request("apq_two", agent: "plan"),
                       try request("apq_three", agent: "docs")]
        let linked = AlphaSkip.linked(reply: "planner wants to merge the branch.", question: "What did the agents get done today?",
                                      waiting: waiting)
        XCTAssertEqual(linked.map(\.id), ["apq_one"])
        XCTAssertEqual(AlphaSkip.linked(reply: "Nothing about anyone.", question: "Summarize today", waiting: waiting), [])
    }
    func testAReplyNamingAnAgentWithARequestOffersTheInboxForAnyQuestion() async throws {
        let waiting = [try request("apq_one", agent: "planner")]
        let stub = Stub()
        stub.reply = { _ in "Planner is still blocked on you." }
        let chat = thread()
        await chat.ask("What did the agents get done today?", lead: lead, transport: stub, waiting: { waiting }, sessions: 2)
        XCTAssertEqual(chat.entries.last?.kind, .reply(linked: [.init(id: "apq_one", title: waiting[0].title, agent: "planner", kind: "approval")],
                                                      offersInbox: true))
    }
    func testNothingWaitingStillOffersTheInboxForAWaitingQuestion() async {
        let stub = Stub()
        stub.reply = { _ in "Nothing is waiting for you right now." }
        let chat = thread()
        await chat.ask("Is anything stuck?", lead: lead, transport: stub, waiting: { [] }, sessions: 2)
        XCTAssertEqual(chat.entries.last?.kind, .reply(linked: [], offersInbox: true))
    }
    func testCheckingLinesFollowThePrototype() {
        XCTAssertEqual(AlphaSkip.checking("Who's waiting for me?", openRequests: 1, sessions: 3), "Checking 1 open request…")
        XCTAssertEqual(AlphaSkip.checking("Which agents ran into each other?", openRequests: 0, sessions: 3), "Comparing the files 3 agents touched…")
        XCTAssertEqual(AlphaSkip.checking("What's running on my other machines?", openRequests: 0, sessions: 1), "Checking 1 session…")
    }
    func testSuggestionsSendThePrototypesQuestions() {
        XCTAssertEqual(AlphaSkip.suggestions.map(\.label), ["Summarize today", "Check other machines", "Find overlaps"])
        XCTAssertEqual(AlphaSkip.suggestions.first?.text, "What did the agents get done today?")
        XCTAssertEqual(AlphaSkip.askWaiting.text, "Who's waiting for me?")
    }

    // MARK: When Skip can't be reached

    func testWorkspaceLinksAndProposalsAreBoundToKnownAgentsAndSite() throws {
        let target = agent("orca", address: "orca@windows")
        let id = UUID().uuidString
        let action: JSONObject = ["id": id, "agentId": target.id, "message": "Update?", "type": "send_message"]
        let ref: JSONObject = ["sessionId": "folder/one", "source": "codex", "url": "https://example.org"]
        let reply = SkipWorkspaceReply(response: [
            "message": "Found it", "references": [ref, ref, ["sessionId": "..", "source": "claude"]],
            "actions": [action, action, ["id": UUID().uuidString, "agentId": "unknown",
                                        "message": "test", "type": "send_message"]]
        ], roster: [target], workspace: "my-workspace", owner: "owner")
        XCTAssertEqual(reply.proposals.map(\.id), [id])
        XCTAssertEqual(reply.proposals.first?.agent.address, target.address)
        XCTAssertEqual(reply.links.map(\.absoluteString),
                       [RelaySite.current.origin + "/cloud/dashboard/sessions/folder%2Fone?source=codex&workspace=my-workspace"])
    }

    func testWorkspaceChatWithoutLeadKeepsFollowupsAndResets() async {
        let stub = Stub()
        stub.chatReply = "Today"
        let chat = thread()
        for question in ["Summary", "Details"] {
            await chat.ask(question, lead: nil, transport: stub, waiting: { [] }, sessions: 1)
        }
        XCTAssertEqual(stub.chats, [["Summary"], ["Summary", "Today", "Details"]])
        XCTAssertEqual(chat.lastReply?.text, "Today")
        XCTAssertTrue(stub.sent.isEmpty)
        chat.reset()
        await chat.ask("New", lead: nil, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(stub.chats.last, ["New"])
    }
    func testRejectedDMNeverFallsBackToWorkspaceChat() async {
        let stub = Stub()
        stub.accepts = false
        let chat = thread()
        await chat.ask("Summary", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertTrue(stub.chats.isEmpty)
        XCTAssertEqual(chat.entries.last?.kind, .problem(.notSent))
    }
    func testWithoutEitherSkipRouteNothingIsSentAndTheThreadSaysSo() async {
        let stub = Stub()
        let chat = thread()
        await chat.ask("Who's waiting for me?", lead: nil, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertTrue(stub.sent.isEmpty)
        XCTAssertEqual(chat.entries.map(\.kind), [.mine, .problem(.noLead)])
        XCTAssertNil(chat.thinking)
    }
    func testARefusedSendCanBeSentAgainWithANewKey() async {
        let stub = Stub()
        stub.accepts = false
        stub.reply = { _ in "Here now" }
        let chat = thread()
        await chat.ask("Summarize today", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(chat.entries.last?.kind, .problem(.notSent))
        stub.accepts = true
        await chat.retry(chat.entries.last!, lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(stub.sent.count, 2)
        XCTAssertNotEqual(stub.sent[0].key, stub.sent[1].key)
        XCTAssertEqual(chat.entries.map(\.kind), [.mine, .reply(linked: [], offersInbox: false)])
        XCTAssertEqual(chat.entries.last?.text, "Here now")
    }
    func testAnUnreadableThreadIsNotSentInto() async {
        let stub = Stub()
        stub.history = nil
        let chat = thread()
        await chat.ask("Summarize today", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertTrue(stub.sent.isEmpty)
        XCTAssertEqual(chat.entries.last?.kind, .problem(.notSent))
    }
    func testNoReplyInTimeChecksAgainWithoutSendingTwice() async {
        let stub = Stub()
        let chat = thread()
        await chat.ask("Summarize today", lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(chat.entries.last?.kind, .problem(.noReply))
        XCTAssertEqual(chat.entries.last?.text, "Skip hasn't answered yet.")
        stub.reply = { _ in "Late answer" }
        await chat.retry(chat.entries.last!, lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertEqual(stub.sent.count, 1)
        XCTAssertEqual(chat.entries.last?.text, "Late answer")
    }
    func testOnlyTheLatestProblemCanBeRetried() async {
        let stub = Stub()
        let chat = thread()
        await chat.ask("One", lead: nil, transport: stub, waiting: { [] }, sessions: 1)
        let first = chat.entries.last!
        await chat.ask("Two", lead: nil, transport: stub, waiting: { [] }, sessions: 1)
        await chat.retry(first, lead: lead, transport: stub, waiting: { [] }, sessions: 1)
        XCTAssertTrue(stub.sent.isEmpty)
        XCTAssertEqual(chat.entries.count, 4)
    }

    // MARK: New chat

    func testNewChatDropsTheThreadAndAReplyStillOnItsWay() async {
        let stub = Stub()
        stub.reply = { _ in "Too late" }
        let chat = AlphaSkipThread(pollInterval: .milliseconds(50), wait: .seconds(2))
        let asking = Task { await chat.ask("Summarize today", lead: lead, transport: stub, waiting: { [] }, sessions: 1) }
        try? await Task.sleep(for: .milliseconds(10))
        chat.reset()
        await asking.value
        XCTAssertTrue(chat.isEmpty)
        XCTAssertNil(chat.thinking)
    }
}
