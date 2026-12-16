import SwiftUI
import RelayDesktopCore

/// Directory-group grants for an uploaded session, using the person's sign-in.
struct SessionAccessGroupChips: View {
    @Environment(AppModel.self) private var model
    let sessionID: String
    @State private var groups: [SessionAccessGroup] = []
    @State private var directory: [SessionAccessGroup]?
    @State private var changing = false
    @State private var message: String?
    @State private var ticket = UUID()

    private var key: String { [sessionID, model.accountID ?? ""].joined(separator: "\u{1f}") }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(groups, id: \.groupId) { group in
                let name = SessionAccessGroups.name(group, directory: directory ?? [])
                HStack(spacing: 6) {
                    Text(SessionAccessGroups.chip(name))
                        .lineLimit(1).truncationMode(.middle)
                        .help(SessionAccessGroups.chip(name))
                    Button { change(group.groupId, adding: false) } label: { Image(systemName: "xmark").imageScale(.small) }
                        .buttonStyle(.plain)
                        .disabled(changing)
                        .help(SessionAccessGroups.removeLabel(name))
                        .accessibilityLabel(SessionAccessGroups.removeLabel(name))
                }
                .padding(.horizontal, 8).padding(.vertical, 3)
                .background(Capsule().fill(CloudTheme.border.opacity(0.5)))
            }
            if let directory {
                Menu {
                    let available = SessionAccessGroups.available(directory, shared: groups)
                    if available.isEmpty { Text("No groups available") }
                    ForEach(available, id: \.groupId) { group in
                        Button(SessionAccessGroups.pickerLabel(group, directory: available)) { change(group.groupId, adding: true) }
                            .help(group.groupId)
                    }
                } label: { Label("Add group", systemImage: "plus") }
                .disabled(changing)
                .accessibilityLabel("Add group")
            }
            if let message { Text(message).foregroundStyle(CloudTheme.warning) }
        }
        .task(id: key) { await load() }
    }

    private func load() async {
        ticket = UUID()
        let read = ticket
        let identity = key
        groups = []
        directory = nil
        changing = false
        message = nil
        let answer = try? await model.client.sessionsAccessGroupsList(SessionAccessGroupsParams(sessionId: sessionID))
        guard read == ticket, identity == key, !Task.isCancelled else { return }
        guard let answer else { message = "Couldn't load shared groups. Try again."; return }
        if let shown = SessionAccessGroups.after(answer, removing: false) { groups = shown }
        message = answer.message
        guard answer.outcome == .ok else { return }
        let choices = try? await model.client.sessionsAccessGroupsDirectory(SessionAccessGroupsParams(sessionId: sessionID))
        guard read == ticket, identity == key, !Task.isCancelled else { return }
        if let choices, choices.outcome == .ok { directory = choices.groups }
    }

    private func change(_ groupID: String, adding: Bool) {
        guard !changing else { return }
        changing = true
        message = nil
        let read = ticket
        let identity = key
        let session = sessionID
        Task {
            let answer: SessionAccessGroupsAnswer?
            if adding {
                answer = try? await model.client.sessionsAccessGroupsAdd(SessionAccessGroupAddParams(groupId: groupID, sessionId: session))
            } else {
                answer = try? await model.client.sessionsAccessGroupsRemove(SessionAccessGroupRemoveParams(groupId: groupID, sessionId: session))
            }
            guard read == ticket, identity == key else { return }
            changing = false
            if let answer {
                if let shown = SessionAccessGroups.after(answer, removing: true) { groups = shown }
                message = answer.message
            } else {
                message = adding ? SessionAccessGroups.addFailed : SessionAccessGroups.removeFailed
            }
        }
    }
}
