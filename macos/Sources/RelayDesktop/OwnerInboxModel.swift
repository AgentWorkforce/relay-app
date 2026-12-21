import Foundation
import Observation
import RelayDesktopCore

/// Needs your input, as the window holds it: the core's `owner_inbox.*`
/// read for the person and workspace shown now (`OwnerInboxList` keeps the
/// rules). `gtk/src/ui/owner_inbox.rs` on Linux and Windows.
///
/// What an item says, and what the person answers, stay in the window:
/// nothing here logs them.
@MainActor
@Observable
final class OwnerInboxModel {
    private(set) var list = OwnerInboxList()
    /// The open question's answer, kept while listings arrive.
    var answer = ""
    /// The item `answer` was typed for.
    private var answerFor: String?

    private let client: CoreClient
    /// Bumped by `clear`: an answer from before it is dropped.
    private var generation = 0
    /// Local read ordering, independent of the core's per-process revision.
    private var readGeneration = 0

    init(client: CoreClient) { self.client = client }

    /// What the sidebar row counts.
    var count: Int { list.count }

    /// Reads the inbox; the core answers from what it last listed.
    func refresh() async {
        let current = generation
        readGeneration += 1
        let read = readGeneration
        do {
            let state = try await client.ownerInboxStatus()
            guard current == generation, read == readGeneration else { return }
            list.apply(state)
            keepAnswer()
        } catch let error as CoreError where error.kind == "not_signed_in" {
            if current == generation, read == readGeneration { clear() }
        } catch {
            // Any other failure keeps what was last read.
        }
    }

    /// Opens the item a notification's link names; false for any other link.
    @discardableResult
    func open(link: String) -> Bool {
        guard let id = OwnerInbox.linkItem(link) else { return false }
        if !list.openItem(id) { list.wanted = id }
        keepAnswer()
        return true
    }

    /// Opens a listed item in place, or closes the one open.
    func toggle(_ id: String) {
        if list.open == id { list.open = nil } else { list.openItem(id) }
        keepAnswer()
    }

    func toggleEarlier() { list.showEarlier.toggle() }

    func setFilter(_ filter: OwnerInboxFilter) { list.filter = filter }

    /// Sends the open question's typed answer.
    func sendAnswer(_ id: String) async {
        let text = answer
        guard OwnerInbox.answerOK(text) else { return }
        await send(id, answer: text, choiceIds: [])
    }

    /// Sends the choices ticked on the open multi-select question.
    func submitChoices(_ id: String) async {
        let picked = list.open == id ? list.picked : []
        guard !picked.isEmpty else { return }
        await send(id, answer: nil, choiceIds: picked)
    }

    /// Answers a question with one of its choices, in one tap.
    func answerChoice(_ id: String, _ choiceId: String) async {
        await send(id, answer: nil, choiceIds: [choiceId])
    }

    /// Ticks or unticks a choice of the open multi-select question.
    func toggleChoice(_ choiceId: String) { list.toggleChoice(choiceId) }

    private func send(_ id: String, answer text: String?, choiceIds: [String]) async {
        guard start(id) else { return }
        let current = generation
        do {
            let params = OwnerInboxAnswerParams(answer: text, choiceIds: choiceIds, requestId: id)
            let state = try await client.ownerInboxAnswer(params)
            guard current == generation else { return }
            settled(id, state)
        } catch {
            guard current == generation else { return }
            await failed(id, error)
        }
    }

    /// Approves or denies an approval request.
    func decide(_ id: String, _ decision: OwnerInboxDecision) async {
        guard start(id) else { return }
        let current = generation
        do {
            let decided = try await client.ownerInboxDecide(OwnerInboxDecideParams(decision: decision, requestId: id))
            guard current == generation else { return }
            settled(id, decided.state)
        } catch {
            guard current == generation else { return }
            await failed(id, error)
        }
    }

    /// Clears the previous account's inbox. Only the first signed-in
    /// snapshot may retain a notification link received at launch.
    func clear(preservePendingLink: Bool = false) {
        let wanted = preservePendingLink ? list.wanted : nil
        generation += 1
        readGeneration += 1
        list = OwnerInboxList()
        list.wanted = wanted
        answer = ""
        answerFor = nil
    }

    /// Marks the item as being sent; false while another send runs.
    private func start(_ id: String) -> Bool {
        guard list.sending == nil, list.item(id) != nil else { return false }
        list.sending = id
        list.notice = nil
        return true
    }

    private func settled(_ id: String, _ state: OwnerInboxState) {
        readGeneration += 1
        list.settle(id)
        list.apply(state)
        if answerFor == id { answer = "" }
        keepAnswer()
    }

    /// Answered or decided elsewhere, or gone: the item leaves. Expired: it
    /// says so and the list is read again. Anything else keeps it.
    private func failed(_ id: String, _ error: Error) async {
        readGeneration += 1
        if list.failed(id, error) == .expired { await refresh() }
        keepAnswer()
    }

    /// An answer belongs to one item: opening another starts empty.
    private func keepAnswer() {
        guard answerFor != list.open else { return }
        answer = ""
        answerFor = list.open
    }
}

extension AppModel {
    func showOwnerInbox() {
        selectedLocalSession = nil
        page = .ownerInbox
    }

    /// Opens the item a notification's link names, in the main window;
    /// false for any other link.
    @discardableResult
    func openOwnerInboxLink(_ link: String) -> Bool {
        guard ownerInbox.open(link: link) else { return false }
        showOwnerInbox()
        showMainWindow()
        // A notification can launch the app before it has an account
        // snapshot. The first signed-in snapshot resolves the pending link.
        if core != nil { Task { await ownerInbox.refresh() } }
        return true
    }

    /// Opens the session of the agent that asked, in Chat.
    func openOwnerInboxSession(_ requester: String) {
        let rows = chatSessionRows.map { $0.withTitle(relay.displayedTitle(for: $0)) }
        let agents = ChatAgent.list(rows: rows, roster: relay.roster, localAgents: relay.agents,
                                    summaries: relay.titleOverviews.mapValues(\.description), now: currentTimeMs())
        let wanted = requester.lowercased()
        selectedChatAgent = agents.first { $0.relayNames.contains { $0.lowercased() == wanted } }?.id
        selectedLocalSession = nil
        page = .chat
    }
}
