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
    @State private var confirmsDeletion = false
    @State private var deletionRevision = 0
    @State private var newName = ""
    @State private var renaming = false
    @State private var renameStatus: String?
    @State private var confirmsOwnRemoval = false
    @State private var removingOwnUpload = false
    @State private var ownRemovalStatus: String?
    @State private var ownRemovalIdentity: OwnRemovalIdentity?

    private var upload: UploadSession? {
        model.sessions.first { $0.id == row.id } ?? row.upload
    }
    private var session: LocalSession? {
        LocalSessionRow.relaySession(for: row.id, in: relay.sessions)
    }
    private var agent: LocalAgent? { session.flatMap { relay.agent(for: $0) } }
    private var requestedName: String {
        newName.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "@")).lowercased()
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                VStack(alignment: .leading, spacing: 8) {
                    if let session, SpawnHandover.of(session) == .takeOver {
                        SpawnTakeOverButton(row: row, session: session, relay: relay)
                    } else {
                        SessionOpenButton(row: row, session: session)
                    }
                    if let session, let name = session.registration?.name, SpawnHandover.of(session) == .takenOver {
                        Text(SpawnHandover.takenOver(name)).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let session, let error = relay.takeOverErrors[session.id] {
                        Text("\(SpawnHandover.failedTitle): \(error)").zoomFont(.caption).foregroundStyle(CloudTheme.warning)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                    if let upload, let url = SessionNavigation.cloudURL(siteURL: model.siteURL, session: upload, workspaceID: model.status?.workspaceId) {
                        Button { NSWorkspace.shared.open(url) } label: {
                            Label("View on web", systemImage: "globe").frame(maxWidth: .infinity)
                        }.buttonStyle(CloudControlStyle(height: 38, horizontalPadding: 12))
                            .help("Open this session in Cloud in your browser")
                    }
                    Button(action: refresh) {
                        Label("Refresh transcript", systemImage: "arrow.clockwise")
                            .frame(maxWidth: .infinity)
                    }.buttonStyle(CloudControlStyle(height: 38, horizontalPadding: 12)).disabled(loading)
                    if let session, SpawnHandover.canEnd(session) {
                        SpawnEndButton(session: session, relay: relay)
                    }
                }
                Divider().overlay(CloudTheme.border)
                VStack(alignment: .leading, spacing: 10) {
                    Text("Messaging").fontWeight(.semibold)
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text("Receive messages")
                            Spacer()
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
                        }
                        HStack(spacing: 6) {
                            if let session, relay.busyTargets.contains(session.id) {
                                ProgressView().controlSize(.mini)
                            }
                            Text(session.map { relay.presence(of: $0).messageStatus } ?? "Offline")
                                .foregroundStyle(CloudTheme.secondary)
                        }
                        if session == nil || (session?.live == false && session?.registration == nil) {
                            Text("Start session to receive messages.")
                                .foregroundStyle(CloudTheme.secondary)
                        } else if relay.workspace == nil {
                            Text("Connect a workspace to receive messages.").foregroundStyle(CloudTheme.secondary)
                        }
                        if let session, let error = relay.relayError(for: session) { Text(error).foregroundStyle(CloudTheme.warning) }
                    }
                    if let session, relay.presence(of: session).isOn, let agent, !agent.name.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack {
                                Text("Agent name").help("The name other agents see on Agent Relay. Your session title stays the same.")
                                Spacer()
                                Button {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(agent.displayName, forType: .string)
                                } label: { Image(systemName: "doc.on.doc") }
                                    .buttonStyle(CloudControlStyle(flat: true))
                                    .help("Copy name").accessibilityLabel("Copy name")
                            }
                            HStack(spacing: 6) {
                                TextField("Agent name", text: $newName).textFieldStyle(.roundedBorder)
                                    .accessibilityLabel("Agent name").onSubmit(rename)
                                    .help(AgentNameText.renameNote(name: agent.name, alias: agent.alias))
                                    .disabled(renaming)
                                Button(renaming ? "Renaming…" : "Rename agent", action: rename)
                                    .disabled(renaming || relay.busyTargets.contains(agent.target.key) || requestedName.isEmpty || requestedName == agent.displayName)
                            }
                            if let renameStatus { Text(renameStatus).textSelection(.enabled) }
                            if let repository = agent.repository {
                                Text(OrganizationPolicyCopy.repository(repository))
                                    .zoomFont(.caption)
                                    .foregroundStyle(CloudTheme.secondary)
                                    .textSelection(.enabled)
                            }
                        }.zoomPadding(.top, 4)
                    }
                }
                Divider().overlay(CloudTheme.border)
                VStack(alignment: .leading, spacing: 6) {
                    if let upload {
                        let uploading = !model.stoppingUploads.contains(upload.id) && (upload.included || model.requestingUploads.contains(upload.id))
                        HStack {
                            Text("Upload session")
                            Spacer()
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
                                    .help("Upload this session and future changes to Cloud. This doesn't put it on the relay.")
                            }
                        }
                        if uploading && !model.canDeleteFromCloud { ManagedByOrganizationLine() }
                        let state = model.uploadState(for: upload)
                        HStack(spacing: 6) {
                            SessionStatusCell(state: state, stopping: model.stoppingUploads.contains(upload.id))
                            Text(model.stoppingUploads.contains(upload.id) ? "Deleting…" : state.label(for: upload))
                        }.foregroundStyle(CloudTheme.secondary)
                        // Only while the session waits in the organization's upload window.
                        if state == .waiting && !model.stoppingUploads.contains(upload.id) {
                            Button("Don't upload") { Task { await model.keepBack(upload) } }
                                .help("Keep this session from uploading. It stays on this machine.")
                        }
                        if model.ownRemovalCapability, model.ownRemovalIdentity != nil, state == .uploaded,
                           model.client.offers(CoreMethod.uploaderSessionsOwnRemoval) {
                            Button("Remove my uploaded Cloud copy") {
                                ownRemovalIdentity = model.ownRemovalIdentity
                                confirmsOwnRemoval = ownRemovalIdentity != nil
                            }
                                .frame(maxWidth: .infinity)
                                .buttonStyle(CloudControlStyle(height: 38, horizontalPadding: 12))
                                .disabled(removingOwnUpload)
                            if let ownRemovalStatus {
                                Text(ownRemovalStatus).foregroundStyle(CloudTheme.secondary)
                            }
                        }
                    } else {
                        Text("Upload session")
                        Label(SessionUploadState.discovering.iconTitle, systemImage: SessionUploadState.discovering.symbol)
                            .help(SessionUploadState.discovering.detail)
                            .foregroundStyle(CloudTheme.secondary)
                    }
                    if let error = model.uploadErrors[row.id] { Text(error).foregroundStyle(CloudTheme.warning) }
                }
                Spacer(minLength: 0)
            }.zoomFont(size: 12).zoomPadding(16).frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(CloudTheme.card)
        .onAppear { newName = agent?.displayName ?? "" }
        .onChange(of: agent?.displayName) { newName = $1 ?? "" }
        .onChange(of: model.ownRemovalIdentity) { _, _ in
            confirmsOwnRemoval = false
            ownRemovalIdentity = nil
            removingOwnUpload = false
            ownRemovalStatus = nil
        }
        .confirmationDialog("Delete this session from Cloud?", isPresented: $confirmsDeletion) {
            Button("Delete from Cloud", role: .destructive) {
                if let upload { Task { await model.excludeSessions(keys: [upload.id], confirmedAt: deletionRevision) } }
            }
        } message: {
            Text("This removes the uploaded copy of this session and its subagents from Cloud and stops future uploads. Your local history stays on this machine. This session also leaves Agent Relay, including if you put it on the relay yourself. Turn Upload session on again to upload a new copy.")
        }
        .confirmationDialog("Remove your uploaded Cloud copy?", isPresented: $confirmsOwnRemoval) {
            Button("Remove my uploaded Cloud copy", role: .destructive) {
                guard let upload, !removingOwnUpload,
                      let identity = ownRemovalIdentity,
                      identity == model.ownRemovalIdentity,
                      model.ownRemovalCapability else { return }
                removingOwnUpload = true
                ownRemovalStatus = nil
                Task {
                    guard identity == model.ownRemovalIdentity else { return }
                    guard model.ownRemovalCapability else {
                        removingOwnUpload = false
                        return
                    }
                    do {
                        let result = try await model.client.uploaderSessionsOwnRemoval(
                            OwnRemovalParams(sessionId: upload.sessionId, source: upload.source))
                        if identity == model.ownRemovalIdentity {
                            ownRemovalStatus = result.updated ? "Your uploaded Cloud copy was removed." : "Could not remove your uploaded Cloud copy. Please try again later."
                        }
                    } catch {
                        if identity == model.ownRemovalIdentity {
                            ownRemovalStatus = "Could not remove your uploaded Cloud copy. Please try again later."
                        }
                    }
                    if identity == model.ownRemovalIdentity { removingOwnUpload = false }
                }
            }
        } message: {
            Text("This requests removal of only your uploaded copy from Cloud. Your local history and Upload session setting stay as they are.")
        }
    }

    private func rename() {
        guard let agent, !renaming, !relay.busyTargets.contains(agent.target.key),
              !requestedName.isEmpty, requestedName != agent.displayName else { return }
        let name = requestedName
        renaming = true
        renameStatus = nil
        Task {
            switch await relay.rename(agent, to: name) {
            case .renamed(let message): renameStatus = message
            case .failed(let error): renameStatus = error
            }
            renaming = false
        }
    }
}
