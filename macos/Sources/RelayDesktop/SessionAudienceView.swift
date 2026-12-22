import SwiftUI
import RelayDesktopCore

/// The session details panel's "Who can read" section for an uploaded
/// session, above its group chips: who reads it, and for its owner the
/// changes the server allows.
/// `gtk/src/ui/transcript/audience.rs` draws the same section.
struct SessionAudienceView: View {
    var audience: SessionAudienceModel
    @State private var email = ""

    var body: some View {
        switch audience.section {
        case .hidden:
            EmptyView()
        case .loading:
            section {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.mini)
                    Text(SessionAudienceCopy.loading).foregroundStyle(CloudTheme.secondary)
                }
            }
        case .readOnly(let message):
            section { Text(message).foregroundStyle(CloudTheme.secondary).fixedSize(horizontal: false, vertical: true) }
        case .failed(let message):
            section {
                Text(message).foregroundStyle(CloudTheme.warning).fixedSize(horizontal: false, vertical: true)
                Button(SessionAudienceCopy.retry) { Task { await audience.reload() } }
            }
        case .shown(let shown, let note, let busy):
            section { content(shown, note: note, busy: busy) }
        }
    }

    private func section<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Divider().overlay(CloudTheme.border).zoomPadding(.bottom, 6)
            Text(SessionAudienceCopy.title).fontWeight(.semibold)
            content()
        }
    }

    @ViewBuilder
    private func content(_ shown: SessionAudience, note: String?, busy: Bool) -> some View {
        Text(shown.summary).foregroundStyle(CloudTheme.secondary).fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
        if !shown.people.isEmpty {
            Text(SessionAudienceCopy.people).zoomFont(.caption).foregroundStyle(CloudTheme.secondary).zoomPadding(.top, 4)
            ForEach(shown.people, id: \.userId) { person in
                row(person.label, help: SessionAudienceCopy.removeHelp(person.label),
                    busy: busy || !shown.canEditPeople) {
                    Task { await audience.perform(.removePerson, userID: person.userId) }
                }
            }
        }
        actions(shown, busy: busy)
        if let note { Text(note).foregroundStyle(CloudTheme.warning).fixedSize(horizontal: false, vertical: true) }
    }

    private func row(_ name: String, help: String, busy: Bool, remove: @escaping () -> Void) -> some View {
        HStack {
            Text(name).lineLimit(1).truncationMode(.middle).textSelection(.enabled)
            Spacer()
            Button(SessionAudienceCopy.remove, action: remove)
                .buttonStyle(CloudControlStyle(flat: true)).disabled(busy).help(help)
                .accessibilityLabel(help)
        }
    }

    @ViewBuilder
    private func actions(_ shown: SessionAudience, busy: Bool) -> some View {
        if shown.canEditPeople {
            HStack(spacing: 6) {
                TextField(SessionAudienceCopy.email, text: $email).textFieldStyle(.roundedBorder)
                    .accessibilityLabel(SessionAudienceCopy.email).onSubmit { share(busy: busy) }
                    .disabled(busy)
                Button(busy ? SessionAudienceCopy.saving : SessionAudienceCopy.sharePerson) { share(busy: busy) }
                    .disabled(busy || email.trimmingCharacters(in: .whitespaces).isEmpty)
            }.help(SessionAudienceCopy.sharePersonHelp).zoomPadding(.top, 4)
        } else {
            Text(SessionAudienceCopy.peopleLocked).zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        if shown.canShareWorkspace {
            Button(SessionAudienceCopy.shareWorkspace) { Task { await audience.perform(.shareWorkspace) } }
                .disabled(busy).help(SessionAudienceCopy.shareWorkspaceHelp)
        }
        if shown.canMakePrivate {
            Button(SessionAudienceCopy.makePrivate) { Task { await audience.perform(.makePrivate) } }
                .disabled(busy).help(SessionAudienceCopy.makePrivateHelp)
        }
    }

    private func share(busy: Bool) {
        let typed = email.trimmingCharacters(in: .whitespaces)
        guard !busy, !typed.isEmpty else { return }
        Task {
            if await audience.perform(.addPerson, email: typed) { email = "" }
        }
    }
}
