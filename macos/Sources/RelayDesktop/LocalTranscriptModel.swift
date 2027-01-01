import SwiftUI
import RelayDesktopCore

struct TranscriptReadScope: Equatable {
    let connection: Int
    let identity: UInt64
    let site: String
    let person: String
    let workspace: String
}

extension AppModel {
    var transcriptReadScope: TranscriptReadScope? {
        guard isCoreConnected, account.state == .signedIn, account.needsSignIn != true,
              let site = account.siteUrl, let person = account.person?.id,
              let workspace = account.workspaceId else { return nil }
        return TranscriptReadScope(connection: connectionRevision, identity: requestIdentityRevision,
                                   site: site, person: person, workspace: workspace)
    }
}

@MainActor
@Observable
final class LocalTranscriptModel {
    private(set) var entries: [LocalTranscriptEntry] = [] {
        didSet {
            groups = transcriptGroups(entries)
            tableBudget.observe(entries)
        }
    }
    /// The entries as the transcript shows them: a run of tool calls is one group.
    private(set) var groups: [[LocalTranscriptEntry]] = []
    private(set) var tableBudget = TranscriptTableBudget()
    private(set) var cursor: LocalTranscriptCursor?
    private(set) var loading = false
    private(set) var error: String?
    @ObservationIgnored private let client: CoreClient
    let row: LocalSessionRow
    let followsLocalSession: Bool
    /// The row's session as last read: a spawned agent's changes as it is
    /// taken over.
    private(set) var session: LocalSession?
    /// Where following continues once the whole transcript is read, and the
    /// spawned agent read from (nil: the session's transcript).
    @ObservationIgnored private var followFrom: LocalTranscriptCursor?
    @ObservationIgnored private var followReady = false
    @ObservationIgnored private var readAgent: String?
    /// Bumped by every read: a follow that a read overtook drops its page.
    @ObservationIgnored private var reads = 0
    /// Keeps `session` as the relay lists it while the transcript shows.
    @ObservationIgnored private var sessionFeed: ModelReaction<LocalSession?>?
    /// Reads a spawned agent's new output every 3 s while it shows: the
    /// core announces no transcript growth.
    @ObservationIgnored private var followTask: Task<Void, Never>?
    @ObservationIgnored private var shown = false
    @ObservationIgnored private var readScope: () -> TranscriptReadScope? = { nil }
    @ObservationIgnored private var boundScope: TranscriptReadScope?
    @ObservationIgnored private var scopeExpired = false
    private var uploadedPages = UploadedChatPages()

    private(set) var usesUploadedCopy = false
    var canReadUploadedCopy: Bool { UploadedChatHistory.sessionID(for: row) != nil }

    func setReadScope(_ scope: @escaping () -> TranscriptReadScope?) {
        readScope = scope
        guard canReadUploadedCopy else { return }
        let current = scope()
        if let boundScope, current != boundScope {
            scopeExpired = true
            if usesUploadedCopy {
                reads += 1
                entries = []
                uploadedPages = UploadedChatPages()
                loading = false
                error = UploadedChatHistory.scopeChanged
            }
        } else if boundScope == nil && !scopeExpired {
            boundScope = current
            if current == nil { scopeExpired = true }
        }
    }

    /// A separate, explicit reader choice. Local failure never selects it.
    func readUploadedCopy() async {
        guard canReadUploadedCopy, !loading else { return }
        resetReader(uploaded: true)
        await loadUploaded(more: false)
    }

    func readLocalTranscript() async {
        guard usesUploadedCopy, !loading else { return }
        resetReader(uploaded: false)
        await load()
        followSpawnedAgent()
    }

    private func resetReader(uploaded: Bool) {
        reads += 1
        followTask?.cancel()
        followTask = nil
        followReady = false
        usesUploadedCopy = uploaded
        entries = []
        cursor = nil
        uploadedPages = UploadedChatPages()
        tableBudget = TranscriptTableBudget()
        error = nil
    }

    init(row: LocalSessionRow, client: CoreClient, relay: RelayModel? = nil, followsLocalSession: Bool = false) {
        self.row = row
        self.followsLocalSession = followsLocalSession
        self.client = client
        session = row.relay
        if let relay, let id = row.relay?.id {
            sessionFeed = ModelReaction(read: { relay.sessions.first { $0.id == id } }, apply: { [weak self] listed in
                guard let self, let listed, listed != self.session else { return }
                self.session = listed
                self.followSpawnedAgent()
            })
        }
    }

    /// The transcript came on screen or left it, its window included.
    func setShown(_ shown: Bool) {
        guard self.shown != shown else { return }
        self.shown = shown
        if shown { sessionFeed?.start() } else { sessionFeed?.stop() }
        followSpawnedAgent()
    }

    private func followSpawnedAgent() {
        guard !usesUploadedCopy, shown, SpawnHandover.of(session) != nil || (followsLocalSession && session?.running != false && session != nil) else {
            followTask?.cancel()
            followTask = nil
            return
        }
        guard followTask == nil else { return }
        followTask = Task { [weak self] in
            while !Task.isCancelled {
                do { try await Task.sleep(nanoseconds: 3_000_000_000) } catch { return }
                guard let self, self.shown else { return }
                await self.follow(self.session)
            }
        }
    }

    /// One page: a spawned agent's own output while Agent Relay runs it
    /// headless, else the session's transcript.
    private func page(_ cursor: LocalTranscriptCursor?, sessionID: String, agent: String?, following: Bool = false) async throws -> LocalTranscriptPage {
        if let agent { return try await client.agentsTranscript(AgentTranscriptParams(cursor: cursor, name: agent)) }
        return try await client.sessionsTranscript(LocalTranscriptParams(cursor: cursor, following: following, sessionId: sessionID, source: row.source))
    }

    func load(more: Bool = false, following: Bool = false) async {
        if usesUploadedCopy { return await loadUploaded(more: more) }
        guard !loading else { return }
        guard let sessionID = row.upload?.sessionId ?? row.relay?.target.id else { return }
        loading = true
        reads += 1
        if !more { cursor = nil }
        error = nil
        followReady = false
        let agent = SpawnHandover.transcriptAgent(session)
        readAgent = agent
        defer { loading = false }
        do {
            var next = more ? cursor : nil
            var seen = Set<LocalTranscriptCursor>()
            var replace = !more
            repeat {
                try Task.checkCancellation()
                let requested = next
                let page = try await page(next, sessionID: sessionID, agent: agent, following: following)
                try Task.checkCancellation()
                if replace {
                    tableBudget = TranscriptTableBudget()
                    entries = page.entries
                    replace = false
                } else {
                    let existing = Set(entries.map(\.id))
                    entries += page.entries.filter { !existing.contains($0.id) }
                }
                cursor = page.nextCursor
                if let cursor, cursor == next || !seen.insert(cursor).inserted {
                    error = "The transcript stopped advancing. Try refreshing this session."
                    return
                }
                if page.nextCursor == nil {
                    followFrom = SpawnHandover.followCursor(requested: requested, page: page)
                    followReady = true
                }
                next = cursor
                await Task.yield()
            } while next != nil
        } catch {
            guard !Task.isCancelled else { return }
            self.error = error.localizedDescription
        }
    }

    /// Reads what a spawned agent wrote since the last read; reads it all
    /// again when what it is read from changed (it was taken over).
    func follow(_ session: LocalSession?) async {
        guard !usesUploadedCopy else { return }
        self.session = session ?? self.session
        guard !loading, error == nil, followReady,
              let sessionID = row.upload?.sessionId ?? row.relay?.target.id else { return }
        let agent = SpawnHandover.transcriptAgent(self.session)
        if agent != readAgent { return await load(following: true) }
        let read = reads
        var next = followFrom
        while let page = try? await page(next, sessionID: sessionID, agent: agent, following: true) {
            // A refresh or take-over read replaced the transcript meanwhile.
            guard read == reads, !loading, !Task.isCancelled else { return }
            let existing = Set(entries.map(\.id))
            entries += page.entries.filter { !existing.contains($0.id) }
            guard let more = page.nextCursor, more != next else {
                followFrom = SpawnHandover.followCursor(requested: next, page: page)
                return
            }
            next = more
        }
    }

    private func loadUploaded(more: Bool) async {
        guard !loading, let id = UploadedChatHistory.sessionID(for: row) else { return }
        guard !scopeExpired, let scope = readScope() else {
            scopeExpired = true
            error = UploadedChatHistory.scopeChanged
            return
        }
        if let boundScope, boundScope != scope {
            setReadScope(readScope)
            return
        }
        boundScope = scope
        if !more { uploadedPages = UploadedChatPages(); entries = []; tableBudget = TranscriptTableBudget() }
        reads += 1
        let ticket = reads
        loading = true
        error = nil
        defer { if ticket == reads { loading = false } }
        do {
            repeat {
                try Task.checkCancellation()
                guard readScope() == scope, !scopeExpired else { setReadScope(readScope); return }
                let page = try await client.sessionsCloudTranscript(CloudTranscriptParams(
                    cursor: uploadedPages.cursor, limit: 200, sessionId: id, source: row.upload?.source))
                guard ticket == reads, readScope() == scope, !scopeExpired else {
                    setReadScope(readScope)
                    return
                }
                try Task.checkCancellation()
                try uploadedPages.append(page)
                entries = uploadedPages.entries
                await Task.yield()
            } while !uploadedPages.complete
            if entries.isEmpty { error = UploadedChatHistory.unavailable }
        } catch {
            guard ticket == reads, !Task.isCancelled else { return }
            guard readScope() == scope else { setReadScope(readScope); return }
            self.error = error.localizedDescription
        }
    }
}
