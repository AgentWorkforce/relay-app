import SwiftUI
import RelayDesktopCore

/// The "shared with <group>" chips under an uploaded session's Upload
/// session switch, each with a button that removes the group from the
/// session. A session Cloud does not know, or a server without the
/// session's access list, shows none.
struct SessionAccessGroupChips: View {
    @Environment(AppModel.self) private var model
    let sessionID: String
    @State private var groups: [String] = []
    @State private var removing = false
    @State private var message: String?

    /// Read again when the session or the account it is read as changes.
    /// The core reads it in the workspace the session was uploaded to, not
    /// the account's, so the account's workspace is not part of the key.
    private var key: String { [sessionID, model.accountID ?? ""].joined(separator: "\u{1f}") }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(groups, id: \.self) { group in
                HStack(spacing: 6) {
                    Text(SessionAccessGroups.chip(group))
                        .lineLimit(1).truncationMode(.middle)
                        .help(SessionAccessGroups.chip(group))
                    Button { remove(group) } label: { Image(systemName: "xmark").imageScale(.small) }
                        .buttonStyle(.plain)
                        .disabled(removing)
                        .help(SessionAccessGroups.removeLabel(group))
                        .accessibilityLabel(SessionAccessGroups.removeLabel(group))
                }
                .padding(.horizontal, 8).padding(.vertical, 3)
                .background(Capsule().fill(CloudTheme.border.opacity(0.5)))
            }
            if let message { Text(message).foregroundStyle(CloudTheme.warning) }
        }
        .task(id: key) { await load() }
    }

    private func load() async {
        groups = []
        removing = false
        message = nil
        let read = key
        // Anything but a list reads as no chips, silently; groups still
        // being updated keep the chips shown, with the note.
        let answer = try? await model.client.sessionsAccessGroupsList(SessionAccessGroupsParams(sessionId: sessionID))
        guard read == key, !Task.isCancelled else { return }
        guard let answer else { groups = []; return }
        if let shown = SessionAccessGroups.after(answer, removing: false) { groups = shown }
        message = answer.message
    }

    private func remove(_ group: String) {
        guard !removing else { return }
        removing = true
        message = nil
        let read = key
        Task {
            var shown: [String]?
            var said: String? = SessionAccessGroups.removeFailed
            if let answer = try? await model.client.sessionsAccessGroupsRemove(
                SessionAccessGroupRemoveParams(groupId: group, sessionId: sessionID)) {
                shown = SessionAccessGroups.after(answer, removing: true)
                said = answer.message
            }
            guard read == key else { return }
            removing = false
            if let shown { groups = shown }
            message = said
        }
    }
}
