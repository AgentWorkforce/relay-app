import RelayDesktopCore
import SwiftUI

/// Needs your input (`DesktopPage.ownerInbox`): the filter, the list most
/// severe first and then oldest, and the item open in place. A question
/// takes an answer; an approval request Approve or Deny; Open session opens
/// the agent's chat. `gtk/src/ui/owner_inbox/view.rs` on Linux and Windows.
struct OwnerInboxPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    let inbox: OwnerInboxModel
    @State private var review: OwnerApprovalReview?

    var body: some View {
        let list = inbox.list
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                ForEach(OwnerInboxFilter.allCases, id: \.self) { filter in
                    SidebarRow(title: filter.label, selected: list.filter == filter) { inbox.setFilter(filter) }
                        .fixedSize()
                }
                Spacer(minLength: 8)
                SiteBadgeHeading(site: model.siteBadge, workspace: model.workspaceName)
            }
            .zoomPadding(.horizontal, 24).zoomPadding(.vertical, 10)
            Divider().overlay(CloudTheme.border)
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let notice = list.notice {
                        Text(notice).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.warning)
                            .zoomPadding(.vertical, 6)
                    }
                    if let note = list.statusNote {
                        Text(note).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    let count = list.earlierCount
                    if count > 0 {
                        Button(list.showEarlier ? "Hide earlier questions" : "Show earlier questions (\(count))") {
                            inbox.toggleEarlier()
                        }
                        .buttonStyle(.link)
                        .zoomPadding(.vertical, 6)
                    }
                    items(list)
                    if list.truncated {
                        Text(OwnerInboxCopy.truncated).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                            .zoomPadding(.top, 8)
                    }
                }
                .zoomPadding(.horizontal, 24).zoomPadding(.vertical, 12)
                .frame(maxWidth: zoom.scale(760), alignment: .leading)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .background(CloudTheme.background)
        .onChange(of: model.readIdentity) { _, _ in review = nil }
        .onChange(of: inbox.list.items) { _, items in
            if let review, !items.contains(review.item) { self.review = nil }
        }
        .sheet(item: $review) { staged in
            OwnerApprovalReviewSheet(review: staged, inbox: inbox) { review = nil }
                .environment(model)
        }
    }

    @ViewBuilder
    private func items(_ list: OwnerInboxList) -> some View {
        let shown = list.shown
        if shown.isEmpty {
            if list.statusNote == nil {
                Text(list.filter == .all ? OwnerInboxCopy.empty : OwnerInboxCopy.emptyFiltered)
                    .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                Text(SiteBadge.ownerInboxEmptyHint(site: model.siteBadge, workspace: model.workspaceName))
                    .zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .zoomPadding(.top, 4)
            }
        } else {
            ForEach(shown, id: \.requestId) { item in
                let open = list.open == item.requestId
                row(item, open: open)
                if open { detail(item, sending: list.sending == item.requestId) }
                Divider().overlay(CloudTheme.border)
            }
        }
    }

    /// An item's row: who asked, what kind, and how pressing.
    private func row(_ item: OwnerInboxItem, open: Bool) -> some View {
        let requestedAt = OwnerInbox.requestedAt(item)
        return Button { inbox.toggle(item.requestId) } label: {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 8) {
                    Text(OwnerInbox.requester(item)).zoomFont(size: 13, weight: .semibold).lineLimit(1)
                    Text(OwnerInbox.kindWords(item)).zoomFont(size: 11)
                        .foregroundStyle(item.severity == .normal ? CloudTheme.secondary : CloudTheme.warning)
                    if let requestedAt {
                        Spacer(minLength: 0)
                        Text(requestedAt).zoomFont(size: 11).monospacedDigit()
                            .foregroundStyle(CloudTheme.secondary).layoutPriority(1)
                    }
                }
                Text(OwnerInbox.summary(item)).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    .lineLimit(1).truncationMode(.tail)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .zoomPadding(.vertical, 8).zoomPadding(.horizontal, 6)
            .background(open ? CloudTheme.hover : Color.clear, in: RoundedRectangle(cornerRadius: 6))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .simultaneousGesture(DragGesture(minimumDistance: 30).onEnded { value in
            let x = value.translation.width, y = value.translation.height
            guard item.kind == .approval, abs(x) >= 80, abs(x) > abs(y) * 1.5 else { return }
            stage(item, x > 0 ? .approve : .deny)
        })
        .accessibilityLabel([OwnerInbox.requester(item), OwnerInbox.kindWords(item), requestedAt]
            .compactMap { $0 }.joined(separator: ", "))
    }

    /// The item open in place.
    private func detail(_ item: OwnerInboxItem, sending: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if let question = item.question {
                Text(question).zoomFont(size: 13).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !item.actions.isEmpty {
                Text(OwnerInboxCopy.actions).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                ForEach(Array(item.actions.enumerated()), id: \.offset) { _, action in
                    Text(OwnerApprovalReview.actionDetails(action)).zoomFont(size: 12, design: .monospaced)
                        .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                }
            }
            if let note = item.note {
                Text(note).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if item.singleUse == true {
                Text(OwnerInboxCopy.singleUse).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
            }
            if OwnerInbox.isExpired(item) {
                Text(OwnerInboxCopy.expired).zoomFont(size: 11, weight: .medium).foregroundStyle(CloudTheme.warning)
            } else if item.kind == .approval {
                decision(item, sending: sending)
            } else {
                answerBox(item.requestId, sending: sending)
            }
            if let requester = item.requesterName {
                Button(OwnerInboxCopy.openSession) { model.openOwnerInboxSession(requester) }
                    .buttonStyle(.link)
            }
        }
        .zoomPadding(.leading, 12).zoomPadding(.trailing, 6).zoomPadding(.bottom, 10)
    }

    private func answerBox(_ id: String, sending: Bool) -> some View {
        @Bindable var inbox = inbox
        return HStack(alignment: .bottom, spacing: 10) {
            TextField(OwnerInboxCopy.answerPlaceholder, text: $inbox.answer, axis: .vertical)
                .lineLimit(3...8)
                .textFieldStyle(.roundedBorder)
                .disabled(sending)
            Button(sending ? OwnerInboxCopy.sending : OwnerInboxCopy.send) {
                Task { await inbox.sendAnswer(id) }
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle())
            .disabled(sending || !OwnerInbox.answerOK(inbox.answer))
        }
    }

    private func stage(_ item: OwnerInboxItem, _ decision: OwnerInboxDecision) {
        guard inbox.list.sending == nil, !OwnerInbox.isExpired(item), item.kind == .approval else { return }
        if inbox.list.open != item.requestId { inbox.toggle(item.requestId) }
        review = OwnerApprovalReview(item: item, decision: decision, identity: model.readIdentity)
    }

    private func decision(_ item: OwnerInboxItem, sending: Bool) -> some View {
        HStack(spacing: 8) {
            Button("Review approval") { stage(item, .approve) }
                .buttonStyle(AgentRelayPrimaryButtonStyle())
            Button("Review denial") { stage(item, .deny) }
                .buttonStyle(CloudControlStyle())
            if sending { Text(OwnerInboxCopy.sending).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary) }
        }.disabled(sending)
    }
}
