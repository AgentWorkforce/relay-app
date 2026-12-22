import SwiftUI
import AppKit
import RelayDesktopCore

/// Session controls stay live while the local transcript is open.
struct LocalSessionSidebar: View {
    @Environment(AppModel.self) private var model
    let row: LocalSessionRow
    var relay: RelayModel
    let loading: Bool
    let refresh: () -> Void
    var compact = false
    @Environment(\.uiZoom) private var zoom
    @State private var confirmsDeletion = false
    @State private var audience: SessionAudienceModel?
    @State private var deletionRevision = 0
    @State private var newName = ""
    @State private var renaming = false
    @State private var renameStatus: String?
    @State private var nameEdit: SessionAgentNameEdit?
    @State private var hoveringName = false
    @FocusState private var nameFocused: Bool
    @State private var confirmsEnd = false
    @State private var hoveringFold = false
    @FocusState private var foldFocused: Bool

    private var upload: UploadSession? {
        model.sessions.first { $0.id == row.id } ?? row.upload
    }
    /// The uploaded session whose audience the section shows, on the account shown.
    private var audienceKey: String {
        guard let upload, SessionAccessGroups.shows(upload) else { return "" }
        return upload.sessionId + "\u{1f}" + model.readIdentity
    }
    private var session: LocalSession? {
        LocalSessionRow.relaySession(for: row.id, in: relay.sessions)
    }
    private var agent: LocalAgent? { session.flatMap { relay.agent(for: $0) } }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .top, spacing: 8) {
                        if let session, SpawnHandover.of(session) == .takeOver {
                            SpawnTakeOverButton(row: row, session: session, relay: relay, actionHeight: 32)
                        } else {
                            SessionOpenButton(row: row, session: session, actionHeight: 32)
                        }
                        Menu {
                            if let upload, let url = SessionNavigation.cloudURL(siteURL: model.siteURL, session: upload, workspaceID: model.status?.workspaceId) {
                                Button("View on web") { NSWorkspace.shared.open(url) }
                            }
                            Button("Refresh transcript", action: refresh).disabled(loading)
                            if let name = agent?.displayName {
                                Button("Copy @\(name)") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString("@" + name, forType: .string)
                                }
                            }
                            if let session, SpawnHandover.canEnd(session) {
                                Divider()
                                Button(SpawnHandover.endButton, role: .destructive) { confirmsEnd = true }
                                    .disabled(relay.endingSpawnedSessions.contains(session.id))
                            }
                        } label: { Image(systemName: "ellipsis").zoomFrame(width: 32, height: 32) }
                        .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().accessibilityLabel("More actions")
                        Button { model.showsSessionDetails = false } label: {
                            Image(systemName: "sidebar.left").zoomFrame(width: 28, height: 28)
                                .foregroundStyle(hoveringFold ? CloudTheme.foreground : CloudTheme.secondary)
                                .background(hoveringFold ? CloudTheme.hover : Color.clear, in: RoundedRectangle(cornerRadius: 8))
                                .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.ring, lineWidth: foldFocused ? 2 : 0))
                        }
                            .buttonStyle(.plain).focused($foldFocused).accessibilityLabel("Hide details")
                            .onHover { hoveringFold = $0 }
                            .zoomPadding(.leading, 4).offset(x: zoom.scale(4))
                    }
                    if let session, relay.endingSpawnedSessions.contains(session.id) {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.mini)
                            Text(SpawnHandover.ending)
                        }.zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                    }
                    if let session, let name = session.registration?.name, SpawnHandover.of(session) == .takenOver {
                        Text(SpawnHandover.takenOver(name)).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let session, let error = relay.takeOverErrors[session.id] {
                        Text("\(SpawnHandover.failedTitle): \(error)").zoomFont(.caption).foregroundStyle(CloudTheme.warning)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                    if let session, let error = relay.endSpawnedErrors[session.id] {
                        Text("\(SpawnHandover.endFailedTitle): \(error)").foregroundStyle(CloudTheme.warning)
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    sectionTitle("Session")
                    detail("Status", SessionRowIndex(model: model, relay: relay).activityStatus(for: row))
                    detail("Agent", AgentIconView.name(for: row.source))
                    detail("Machine", "This computer")
                    detail("Folder", row.directory.isEmpty ? "—" : row.directory)
                    if let account = SpawnHandover.account(session) {
                        detail(SpawnHandover.accountLabel, account)
                    }
                }
                VStack(alignment: .leading, spacing: 0) {
                    sectionTitle("Sharing")
                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 12) {
                            Text("Messages").foregroundStyle(CloudTheme.secondary).zoomFrame(width: 80, alignment: .leading)
                            if let agent, let session, relay.presence(of: session).isOn {
                                inlineName(agent)
                            } else {
                                Text(session.map { relay.presence(of: $0).messageStatus } ?? "Offline")
                                    .foregroundStyle(CloudTheme.secondary).frame(maxWidth: .infinity, alignment: .leading)
                            }
                            if let session {
                                let presence = relay.presence(of: session)
                                Toggle("Receive messages", isOn: Binding(
                                    get: { presence.isOn },
                                    set: { relay.requestRelay($0, for: session) }
                                )).labelsHidden().toggleStyle(RelaySwitchStyle())
                                    .disabled(model.hiddenSessionIDs.contains(row.id) || renaming || !relay.canToggle(session, presence: presence))
                                    .help(relay.switchHelp(session, presence: presence))
                            } else {
                                Toggle("Receive messages", isOn: .constant(false))
                                    .labelsHidden().toggleStyle(RelaySwitchStyle()).disabled(true)
                            }
                        }.zoomFrame(minHeight: 32)
                        if let session, relay.busyTargets.contains(session.id) {
                            HStack(spacing: 6) {
                                ProgressView().controlSize(.mini)
                                Text(relay.presence(of: session).messageStatus).foregroundStyle(CloudTheme.secondary)
                            }
                        }
                        if session == nil || (session?.live == false && session?.registration == nil) {
                            Text("Start session to receive messages.")
                                .foregroundStyle(CloudTheme.secondary)
                        } else if relay.workspace == nil {
                            Text("Connect a workspace to receive messages.").foregroundStyle(CloudTheme.secondary)
                        }
                        if let session, let error = relay.relayError(for: session) { Text(error).foregroundStyle(CloudTheme.warning) }
                    }
                    if let renameStatus { Text(renameStatus).zoomFont(size: 12).textSelection(.enabled) }
                    if let repository = agent?.repository {
                        Text(OrganizationPolicyCopy.repository(repository)).zoomFont(size: 12)
                            .foregroundStyle(CloudTheme.secondary).textSelection(.enabled)
                    }
                    if let upload {
                        let uploading = !model.stoppingUploads.contains(upload.id) && (upload.included || model.requestingUploads.contains(upload.id))
                        HStack(spacing: 12) {
                            Text("Upload").foregroundStyle(CloudTheme.secondary).zoomFrame(width: 80, alignment: .leading)
                            let state = model.uploadState(for: upload)
                            HStack(spacing: 6) {
                                SessionStatusCell(state: state, stopping: model.stoppingUploads.contains(upload.id))
                                Text(model.stoppingUploads.contains(upload.id) ? "Deleting…" : state.label(for: upload))
                                    .lineLimit(1)
                            }.frame(maxWidth: .infinity, alignment: .leading)
                            // Turning an uploading session off deletes it from
                            // Cloud; when the operator withdraws that, the
                            // switch is removed rather than disabled.
                            if !uploading || model.canDeleteFromCloud {
                                Toggle("Upload session", isOn: Binding(
                                    get: { uploading },
                                    set: { on in
                                        if on { Task { await model.includeSessions(keys: [upload.id]) } }
                                        else { deletionRevision = model.uploadConnectionRevision; confirmsDeletion = true }
                                    }
                                )).labelsHidden().toggleStyle(RelaySwitchStyle())
                                    .disabled(model.hiddenSessionIDs.contains(row.id) || !model.canSelectSession(upload))
                                    .help(SharingDisclosureCopy.sessionUploadHelp(
                                        followsUploadPolicy: model.status?.autoConnect?.followsUploadPolicy))
                            }
                        }.zoomFrame(minHeight: 32)
                        if uploading && !model.canDeleteFromCloud { ManagedByOrganizationLine() }
                        let state = model.uploadState(for: upload)
                        // Only while the session waits in the organization's upload window.
                        if state == .waiting && !model.stoppingUploads.contains(upload.id) {
                            Button("Don't upload") { Task { await model.keepBack(upload) } }
                                .help("Keep this session from uploading. It stays on this machine.")
                        }
                        if let audience, SessionAccessGroups.shows(upload) { SessionAudienceView(audience: audience) }
                        if SessionAccessGroups.shows(upload) {
                            SessionAccessGroupChips(sessionID: upload.sessionId,
                                                    revision: model.sessionAudienceLabels.revision(upload.sessionId),
                                                    changed: { Task { await audience?.reload() } })
                        }
                    } else {
                        detail("Upload", SessionUploadState.discovering.iconTitle)
                    }
                    SessionTagsEditor(source: row.source, sessionID: row.sessionID).id(row.id)
                    if let error = model.uploadErrors[row.id] { Text(error).foregroundStyle(CloudTheme.warning) }
                }
                Spacer(minLength: 0)
            }.zoomFont(size: 13).zoomPadding(.top, compact ? 16 : 24).zoomPadding(.bottom, 24)
                .zoomPadding(.horizontal, compact ? 16 : 20)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(CloudTheme.background)
        .onAppear { newName = agent?.displayName ?? "" }
        .task(id: audienceKey) {
            if audience == nil { audience = SessionAudienceModel(client: model.client, labels: model.sessionAudienceLabels) }
            let shown = upload.flatMap { SessionAccessGroups.shows($0) ? $0.sessionId : nil }
            await audience?.show(shown, identity: model.readIdentity)
        }
        .onChange(of: agent?.displayName) {
            if !nameFocused { newName = $1 ?? "" }
        }
        .onChange(of: nameFocused) { _, focused in
            if focused, let agent {
                nameEdit = SessionAgentNameEdit(sessionKey: row.id, agentName: agent.name, original: agent.displayName)
            } else { rename() }
        }
        .confirmationDialog(session.map { SpawnHandover.endTitle($0.registration?.name ?? "") } ?? SpawnHandover.endButton,
                            isPresented: $confirmsEnd) {
            if let session, SpawnHandover.canEnd(session), let name = session.registration?.name {
                Button(SpawnHandover.endButton, role: .destructive) {
                    Task { try? await relay.endSpawned(name, sessionID: session.id) }
                }
            }
            Button(SpawnHandover.cancel, role: .cancel) {}
        } message: {
            Text(SpawnHandover.endMessage(session?.registration?.name ?? ""))
        }
        .confirmationDialog("Delete this session from Cloud?", isPresented: $confirmsDeletion) {
            Button("Delete from Cloud", role: .destructive) {
                if let upload { Task { await model.excludeSessions(keys: [upload.id], confirmedAt: deletionRevision) } }
            }
        } message: {
            Text("This removes the uploaded copy of this session and its subagents from Cloud and stops future uploads. Your local history stays on this machine. This session also leaves Agent Relay, including if you put it on the relay yourself. Turn Upload session on again to upload a new copy.")
        }
    }

    private func detail(_ title: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Text(title).foregroundStyle(CloudTheme.secondary).zoomFrame(width: 80, alignment: .leading)
            Text(value).lineLimit(1).truncationMode(.middle).textSelection(.enabled).help(value)
            Spacer(minLength: 0)
        }.zoomFrame(minHeight: 32)
    }

    private func sectionTitle(_ title: String) -> some View {
        Text(title).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.placeholder).zoomPadding(.bottom, 8)
    }

    private func inlineName(_ agent: LocalAgent) -> some View {
        HStack(spacing: 2) {
            Text("@").foregroundStyle(CloudTheme.placeholder)
            TextField("Agent name", text: $newName).textFieldStyle(.plain).focused($nameFocused)
                .accessibilityLabel("Agent name").help(AgentNameText.renameNote(name: agent.name, alias: agent.alias))
                .disabled(renaming || model.hiddenSessionIDs.contains(row.id) || relay.busyTargets.contains(agent.target.key))
                .onSubmit { rename(); nameFocused = false }
                .onExitCommand { nameEdit = nil; newName = agent.displayName; nameFocused = false }
            Image(systemName: "pencil").zoomFont(size: 11).foregroundStyle(CloudTheme.placeholder)
                .opacity(hoveringName || nameFocused ? 1 : 0).accessibilityHidden(true)
        }.zoomFrame(height: 28).zoomPadding(.horizontal, 6)
            .background(hoveringName || nameFocused ? CloudTheme.muted : Color.clear, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).stroke(CloudTheme.ring.opacity(0.55), lineWidth: nameFocused ? 1 : 0))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(CloudTheme.ring.opacity(0.16), lineWidth: nameFocused ? 4 : 0).padding(-2))
            .onHover { hoveringName = $0 }
    }

    private func rename() {
        guard let agent, var edit = nameEdit, !model.hiddenSessionIDs.contains(row.id) else { return }
        edit.draft = newName
        guard let name = edit.requestedName(sessionKey: row.id, agentName: agent.name,
                                           busy: renaming || relay.busyTargets.contains(agent.target.key)) else {
            nameEdit = nil
            if !renaming { newName = agent.displayName }
            return
        }
        nameEdit = nil
        renaming = true
        renameStatus = nil
        Task {
            switch await relay.rename(agent, to: name) {
            case .renamed(let message): renameStatus = message
            case .failed(let error): renameStatus = error; newName = agent.displayName
            }
            renaming = false
        }
    }
}
