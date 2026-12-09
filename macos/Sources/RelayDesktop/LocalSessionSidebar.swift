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
                    HStack(spacing: 6) {
                        if let session, SpawnHandover.of(session) == .takeOver {
                            SpawnTakeOverButton(row: row, session: session, relay: relay)
                        } else {
                            SessionOpenButton(row: row, session: session)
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
                        } label: { Image(systemName: "ellipsis").zoomFrame(width: 26, height: 30) }
                        .menuStyle(.borderlessButton).fixedSize().accessibilityLabel("More actions")
                        Button { model.showsSessionDetails = false } label: { Image(systemName: "sidebar.left").zoomFrame(width: 24, height: 30) }
                            .buttonStyle(.plain).accessibilityLabel("Hide details")
                    }
                    if let session, let name = session.registration?.name, SpawnHandover.of(session) == .takenOver {
                        Text(SpawnHandover.takenOver(name)).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    if let session, let error = relay.takeOverErrors[session.id] {
                        Text("\(SpawnHandover.failedTitle): \(error)").zoomFont(.caption).foregroundStyle(CloudTheme.warning)
                            .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    }
                    if let session, SpawnHandover.canEnd(session) {
                        SpawnEndButton(session: session, relay: relay)
                    }
                }
                Divider().overlay(CloudTheme.border)
                VStack(alignment: .leading, spacing: 12) {
                    Text("Session").fontWeight(.semibold)
                    detail("Status", SessionRowIndex(model: model, relay: relay).activityStatus(for: row))
                    detail("Agent", AgentIconView.name(for: row.source))
                    detail("Machine", "This computer")
                    detail("Folder", row.directory.isEmpty ? "—" : row.directory)
                }
                Divider().overlay(CloudTheme.border)
                VStack(alignment: .leading, spacing: 10) {
                    Text("Sharing").fontWeight(.semibold)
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
                                    .help("Upload this session and future changes to Cloud. While it uploads, it can join the relay by itself.")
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
            Text(title).foregroundStyle(CloudTheme.secondary).zoomFrame(width: 60, alignment: .leading)
            Text(value).lineLimit(2).truncationMode(.middle).textSelection(.enabled).help(value)
            Spacer(minLength: 0)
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
