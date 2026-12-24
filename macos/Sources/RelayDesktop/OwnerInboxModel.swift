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

    /// The request a session was opened from, for that session's
    /// "Back to the approval in Inbox".
    var sessionOrigin: String?

    /// How long a decision waits for Undo; tests shorten it.
    var undoWindow: Duration = OwnerInbox.undoWindow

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

    /// Selects a listed request in the detail.
    func select(_ id: String) {
        list.open = id
        keepAnswer()
    }

    /// The next or previous request (J/K, the arrow keys).
    func step(_ offset: Int) {
        list.step(offset)
        keepAnswer()
    }

    func setFilter(_ filter: OwnerInboxFilter) {
        list.filter = filter
        keepAnswer()
    }

    func setSearch(_ text: String) {
        list.search = text
        keepAnswer()
    }

    func setTab(_ tab: OwnerInboxTab) {
        list.tab = tab
        list.open = nil
        keepAnswer()
    }

    /// Approves or denies after the Undo window (A, D, the decision bar).
    func hold(_ id: String, _ decision: OwnerInboxDecision) {
        guard let item = list.item(id), item.kind == .approval, !OwnerInbox.isExpired(item) else { return }
        sendHeldNow()
        guard let staged = list.hold(id, decision == .approve ? .approved : .denied) else { return }
        schedule(staged)
    }

    /// Sends the typed answer after the Undo window.
    func holdAnswer(_ id: String) {
        let text = answer
        guard OwnerInbox.answerOK(text), let item = list.item(id), item.kind == .question else { return }
        // Words sent beside ticked choices go with them, as Submit sends them.
        if item.multiSelect, item.allowOther, list.open == id, !list.picked.isEmpty {
            let typed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if holdChoices(id, list.picked, other: typed) { answer = "" }
            return
        }
        sendHeldNow()
        guard let staged = list.hold(id, .answered, answer: text) else { return }
        if answerFor == id { answer = "" }
        keepAnswer()
        schedule(staged)
    }

    /// Takes back the held decision (Undo, ⌘Z); an answer comes back too.
    func undo() {
        guard let held = list.held, list.undo() != nil else { return }
        answerFor = held.item.requestId
        // A picked choice comes back as the choices, with only the words typed.
        answer = held.typed ?? ""
    }

    private func schedule(_ staged: OwnerInboxHeld) {
        let current = generation
        let window = undoWindow
        Task { [weak self] in
            try? await Task.sleep(for: window)
            await self?.commit(staged.token, generation: current)
        }
    }

    /// The next decision ends the earlier one's Undo window and sends it,
    /// as on iOS, so a list can be worked through without waiting.
    private func sendHeldNow() {
        guard let token = list.held?.token, let held = list.release(token) else { return }
        let current = generation
        Task { await send(held, generation: current) }
    }

    /// Sends a held decision once its window has passed.
    private func commit(_ token: Int, generation current: Int) async {
        guard current == generation, let held = list.release(token) else { return }
        await send(held, generation: current)
    }

    /// Sends a released decision if the request is still the one shown.
    private func send(_ held: OwnerInboxHeld, generation current: Int) async {
        // One send at a time: a decision made while another is on its way
        // waits for it.
        while list.sending != nil, current == generation { try? await Task.sleep(for: .milliseconds(50)) }
        guard current == generation else { return }
        let id = held.item.requestId
        guard OwnerInbox.stillAsShown(held.item, current: list.item(id)) else {
            if list.item(id) != nil {
                list.open = id
                list.notice = OwnerInbox.isExpired(held.item) ? OwnerInboxCopy.expired : OwnerInboxCardCopy.changed
            }
            return
        }
        guard start(id) else { return }
        do {
            let state: OwnerInboxState
            if !held.choiceIds.isEmpty {
                state = try await client.ownerInboxAnswer(OwnerInboxAnswerParams(answer: held.other, choiceIds: held.choiceIds,
                                                                                 requestId: id))
            } else if let text = held.answer {
                state = try await client.ownerInboxAnswer(OwnerInboxAnswerParams(answer: text, requestId: id))
            } else {
                let decision: OwnerInboxDecision = held.outcome == .approved ? .approve : .deny
                state = try await client.ownerInboxDecide(OwnerInboxDecideParams(decision: decision, requestId: id)).state
            }
            guard current == generation else { return }
            readGeneration += 1
            list.record(held)
            list.apply(state)
            keepAnswer()
        } catch {
            guard current == generation else { return }
            await failed(id, error)
            // A refusal keeps the request: it is selected again, with its answer.
            if list.item(id) != nil {
                list.open = id
                if let text = held.typed { answerFor = id; answer = text }
            }
        }
    }

    /// Sends the open question's typed answer.
    func sendAnswer(_ id: String) async {
        let text = answer
        guard OwnerInbox.answerOK(text) else { return }
        await send(id, answer: text, choiceIds: [])
    }

    /// Answers a question with one of its choices, in one tap, after the
    /// Undo window like a typed answer.
    func answerChoice(_ id: String, _ choiceId: String) {
        guard let item = list.item(id), !hasChoiceDraft(item) else { return }
        holdChoices(id, [choiceId])
    }

    /// A one-tap choice would replace this question's typed answer.
    func hasChoiceDraft(_ item: OwnerInboxItem) -> Bool {
        item.allowOther && !item.multiSelect && !item.choices.isEmpty && answerFor == item.requestId
            && !answer.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Whether Submit can send this question's ticks: something is ticked,
    /// and any words typed beside them can be sent.
    func canSubmitChoices(_ item: OwnerInboxItem) -> Bool {
        list.open == item.requestId && !list.picked.isEmpty
            && (answerFor != item.requestId || OwnerInbox.wordsBesideOK(item, answer))
    }

    /// Sends the choices ticked on the multi-select question shown, after
    /// the Undo window.
    /// A multi-select question that allows another answer sends the words
    /// typed beside the ticks too, as the site records them. Words that
    /// cannot be sent hold everything back.
    func submitChoices(_ id: String) {
        let typed = answer.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let item = list.item(id), canSubmitChoices(item) else { return }
        let other = item.allowOther && answerFor == id && !typed.isEmpty ? typed : nil
        if holdChoices(id, list.picked, other: other), other != nil { answer = "" }
    }

    /// Ticks or unticks a choice of the shown multi-select question. The
    /// detail can show the first row before any row is opened: a tick opens
    /// it, so the ticks and Submit belong to the question they were made on.
    func toggleChoice(_ id: String, _ choiceId: String) {
        if list.open != id { list.open = id }
        list.toggleChoice(choiceId)
    }

    /// Holds picked choices, shown as their labels then any words typed
    /// beside them. Only ids the question offers are sent, and words only
    /// on a multi-select question that allows another answer. True when held.
    @discardableResult
    private func holdChoices(_ id: String, _ choiceIds: [String], other: String? = nil) -> Bool {
        guard !choiceIds.isEmpty, let item = list.item(id), item.kind == .question, !OwnerInbox.isExpired(item) else { return false }
        let labels = item.choices.filter { choiceIds.contains($0.id) }.map(\.label)
        guard labels.count == choiceIds.count, other == nil || (item.multiSelect && item.allowOther) else { return false }
        sendHeldNow()
        let shown = (labels + [other].compactMap { $0 }).joined(separator: ", ")
        guard let staged = list.hold(id, .answered, answer: shown, choiceIds: choiceIds, other: other) else { return false }
        schedule(staged)
        return true
    }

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
        guard answerFor != list.selected else { return }
        answer = ""
        answerFor = list.selected
    }

    /// Typing pins the selected request, so a new arrival above it does not
    /// take the draft away.
    func pinSelection() {
        if list.open == nil { list.open = list.selected }
        answerFor = list.selected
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
    /// Opens the session of the agent that asked: its Session view when it
    /// runs here, otherwise its conversation in Chat.
    /// The title of the session `requester` runs in on this computer, as
    /// the app shows it; nil when it isn't one of them.
    func ownerInboxSessionTitle(_ requester: String) -> String? {
        let wanted = requester.lowercased()
        guard let row = chatSessionRows.first(where: { $0.relay?.registration?.name.lowercased() == wanted }) else { return nil }
        let title = relay.displayedTitle(for: row).trimmingCharacters(in: .whitespacesAndNewlines)
        return title.isEmpty ? nil : title
    }

    func openOwnerInboxSession(_ requester: String, from requestId: String? = nil) {
        let wanted = requester.lowercased()
        if let row = chatSessionRows.first(where: { $0.relay?.registration?.name.lowercased() == wanted }) {
            ownerInbox.sessionOrigin = requestId
            page = .sessions
            selectedLocalSession = row
            return
        }
        let rows = chatSessionRows.map { $0.withTitle(relay.displayedTitle(for: $0)) }
        let agents = ChatAgent.list(rows: rows, roster: relay.roster, localAgents: relay.agents,
                                    summaries: relay.titleOverviews.mapValues(\.description), now: currentTimeMs())
        selectedChatAgent = agents.first { $0.relayNames.contains { $0.lowercased() == wanted } }?.id
        selectedLocalSession = nil
        page = .chat
    }

    /// Opens the Inbox with this request selected (a session's request
    /// card: Back, Details, Answer in Inbox).
    func backToOwnerInbox(_ requestId: String) {
        ownerInbox.sessionOrigin = nil
        ownerInbox.setTab(.waiting)
        ownerInbox.select(requestId)
        page = .ownerInbox
    }
}
