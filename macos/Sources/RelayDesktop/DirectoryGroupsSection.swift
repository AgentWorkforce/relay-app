import RelayDesktopCore
import SwiftUI

/// Settings › Account › Groups: the workspace's directory groups. Admins
/// create, rename and retire groups and change their members; everyone
/// else sees them read-only. GTK draws the same section
/// (`gtk/src/ui/settings_page/account/groups.rs`).
struct DirectoryGroupsSection: View {
    @Environment(AppModel.self) private var model
    @State private var answer: DirectoryGroupsAnswer?
    @State private var groups: [DirectoryGroup]?
    @State private var message: String?
    @State private var busy = false
    @State private var newName = ""
    @State private var selected: String?
    @State private var ticket = UUID()

    private var key: String { [model.accountID ?? "", model.isCoreConnected ? "1" : "0"].joined(separator: "\u{1f}") }
    private var editable: Bool { DirectoryGroups.editable(answer) }

    var body: some View {
        SettingsSection(title: DirectoryGroups.title, description: DirectoryGroups.description) {
            VStack(alignment: .leading, spacing: 12) {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(DirectoryGroups.policy, id: \.self) { line in
                        Label(line, systemImage: "info.circle")
                            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .accessibilityIdentifier("directory-groups-policy")
                if answer != nil && !editable {
                    Text(DirectoryGroups.readOnly).zoomFont(size: 12, weight: .medium)
                        .accessibilityIdentifier("directory-groups-read-only")
                }
                if let message {
                    Text(message).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if editable {
                    HStack(spacing: 8) {
                        TextField(DirectoryGroups.newName, text: $newName)
                            .textFieldStyle(.roundedBorder)
                            .onSubmit(create)
                            .accessibilityLabel(DirectoryGroups.newName)
                        Button(DirectoryGroups.create, action: create)
                            .disabled(busy || DirectoryGroups.validName(newName) == nil)
                    }
                }
                if let groups {
                    if groups.isEmpty, answer?.outcome == .ok {
                        Text(DirectoryGroups.empty).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    }
                    ForEach(groups, id: \.groupId) { group in
                        row(group)
                    }
                } else if answer == nil {
                    Text(DirectoryGroups.loading).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                } else {
                    Button(DirectoryGroups.retry) { Task { await load() } }.disabled(busy)
                }
            }
            .zoomPadding(20)
            .disabled(busy)
        }
        .task(id: key) { await load() }
    }

    @ViewBuilder private func row(_ group: DirectoryGroup) -> some View {
        let open = selected == group.groupId
        VStack(alignment: .leading, spacing: 8) {
            Button {
                selected = open ? nil : group.groupId
            } label: {
                HStack {
                    Image(systemName: open ? "chevron.down" : "chevron.right").imageScale(.small)
                    Text(DirectoryGroups.label(group))
                        .foregroundStyle(CloudTheme.foreground)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 8)
                    Text(DirectoryGroups.count(group)).foregroundStyle(CloudTheme.secondary)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? "Expanded" : "Collapsed")
            .help(group.groupId)
            if open {
                DirectoryGroupEditor(group: group, editable: editable) { change in
                    await apply(change)
                } membersChanged: { count in
                    groups = groups?.map { $0.groupId == group.groupId ? DirectoryGroup(displayName: $0.displayName, groupId: $0.groupId, memberCount: count) : $0 }
                } refused: {
                    answer = answer.map { DirectoryGroupsAnswer(canManage: false, groups: $0.groups, message: $0.message, outcome: .adminOnly) }
                }
                .zoomPadding(.leading, 20)
            }
        }
        .zoomPadding(.vertical, 4)
    }

    private func load() async {
        ticket = UUID()
        busy = false
        let read = ticket
        let answer = try? await model.client.directoryGroupsList()
        guard read == ticket, !Task.isCancelled else { return }
        show(answer, failed: DirectoryGroups.loadFailed)
    }

    private func show(_ answer: DirectoryGroupsAnswer?, failed: String) {
        guard let answer else {
            message = failed
            if self.answer == nil { self.answer = DirectoryGroupsAnswer(canManage: false, outcome: .outage) }
            return
        }
        self.answer = answer
        if let shown = answer.groups { groups = shown }
        message = DirectoryGroups.notice(answer)
        if let selected, groups?.contains(where: { $0.groupId == selected }) != true { self.selected = nil }
    }

    private func create() {
        guard let name = DirectoryGroups.validName(newName), !busy else { return }
        Task {
            await apply { try await model.client.directoryGroupsCreate(DirectoryGroupCreateParams(displayName: name)) }
            if answer?.outcome == .ok { newName = "" }
        }
    }

    private func apply(_ change: () async throws -> DirectoryGroupsAnswer) async {
        guard !busy else { return }
        busy = true
        message = nil
        let read = ticket
        let answer = try? await change()
        guard read == ticket else { return }
        busy = false
        show(answer, failed: DirectoryGroups.loadFailed)
    }
}

/// One group, opened: rename, members and retire.
private struct DirectoryGroupEditor: View {
    @Environment(AppModel.self) private var model
    let group: DirectoryGroup
    let editable: Bool
    let change: (() async throws -> DirectoryGroupsAnswer) async -> Void
    let membersChanged: (Int) -> Void
    let refused: () -> Void
    @State private var name = ""
    @State private var members: [DirectoryGroupMember]?
    @State private var candidates: [DirectoryGroupMember] = []
    @State private var choice = ""
    @State private var message: String?
    @State private var busy = false
    @State private var confirming = false
    /// The members may be read by admins only: the group's count stays, and
    /// no retry is offered.
    @State private var membersHidden = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if editable {
                HStack(spacing: 8) {
                    TextField(DirectoryGroups.groupName, text: $name)
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel(DirectoryGroups.groupName)
                    Button(DirectoryGroups.rename) {
                        guard let name = DirectoryGroups.validName(name) else { return }
                        let id = group.groupId
                        Task { await change { try await model.client.directoryGroupsRename(DirectoryGroupRenameParams(displayName: name, groupId: id)) } }
                    }
                    .disabled(busy || !DirectoryGroups.canRename(name, group: group))
                }
            }
            if let message {
                Text(message).zoomFont(size: 12).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let members {
                if members.isEmpty {
                    Text(DirectoryGroups.noMembers).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                }
                ForEach(members, id: \.userId) { member in
                    HStack {
                        Text(member.name).lineLimit(1).truncationMode(.middle).help(member.userId)
                        Spacer(minLength: 8)
                        if editable {
                            Button(DirectoryGroups.remove) { changeMember(member.userId, adding: false) }
                                .disabled(busy)
                                .accessibilityLabel(DirectoryGroups.removeLabel(member))
                        }
                    }
                }
                if editable && !candidates.isEmpty {
                    HStack(spacing: 8) {
                        Picker(DirectoryGroups.chooseMember, selection: $choice) {
                            Text(DirectoryGroups.chooseMember).tag("")
                            ForEach(candidates, id: \.userId) { person in
                                Text(person.name).tag(person.userId)
                            }
                        }
                        .labelsHidden()
                        .accessibilityLabel(DirectoryGroups.chooseMember)
                        Button(DirectoryGroups.addMember) { changeMember(choice, adding: true) }
                            .disabled(busy || choice.isEmpty)
                    }
                }
            } else if membersHidden {
                EmptyView()
            } else if message == nil {
                Text(DirectoryGroups.membersLoading).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            } else {
                Button(DirectoryGroups.retry) { Task { await load() } }.disabled(busy)
            }
            if editable {
                if confirming {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(DirectoryGroups.retireQuestion(group)).zoomFont(size: 12)
                            .fixedSize(horizontal: false, vertical: true)
                        HStack {
                            Button(DirectoryGroups.confirmRetire, role: .destructive) {
                                confirming = false
                                let id = group.groupId
                                Task { await change { try await model.client.directoryGroupsRetire(DirectoryGroupParams(groupId: id)) } }
                            }
                            Button(DirectoryGroups.cancel) { confirming = false }
                        }
                    }
                } else {
                    Button(DirectoryGroups.retire, role: .destructive) { confirming = true }.disabled(busy)
                }
            }
        }
        .task(id: group.groupId) {
            name = group.displayName ?? ""
            await load()
        }
    }

    private func load() async {
        message = nil
        let id = group.groupId
        let answer = try? await model.client.directoryGroupsMembers(DirectoryGroupParams(groupId: id))
        guard id == group.groupId, !Task.isCancelled else { return }
        show(answer)
    }

    private func show(_ answer: DirectoryGroupMembersAnswer?) {
        guard let answer else { message = DirectoryGroups.membersFailed; return }
        membersHidden = DirectoryGroups.membersHidden(answer)
        if let shown = answer.members {
            members = shown
            membersChanged(shown.count)
        } else if membersHidden {
            members = nil
        }
        candidates = answer.candidates
        if !candidates.contains(where: { $0.userId == choice }) { choice = "" }
        message = membersHidden ? (answer.message ?? DirectoryGroups.membersAdminOnly) : answer.message
        if answer.outcome == .adminOnly { refused() }
    }

    private func changeMember(_ userID: String, adding: Bool) {
        guard !busy, !userID.isEmpty else { return }
        busy = true
        message = nil
        let id = group.groupId
        Task {
            let params = DirectoryGroupMemberParams(groupId: id, userId: userID)
            let answer = try? await (adding ? model.client.directoryGroupsMembersAdd(params) : model.client.directoryGroupsMembersRemove(params))
            busy = false
            guard id == group.groupId else { return }
            show(answer)
            
        }
    }
}
