import RelayDesktopCore
import SwiftUI

/// The request at the top of a session (spec Part B §2): the same request
/// as in the Inbox, so a decision here goes through the Inbox's Undo
/// window and counts in both. A question is answered in the Inbox.
/// `gtk/src/ui/session_request.rs` on Linux and Windows.
struct SessionRequestCard: View {
    @Environment(AppModel.self) private var model
    /// The session's relay name; requests are matched by it.
    let agent: String?

    var body: some View {
        let inbox = model.ownerInbox
        Group {
            if let held = inbox.list.heldDecision(from: agent) {
                decided(held, inbox: inbox)
            } else if let banner = inbox.list.banner(for: agent, origin: inbox.sessionOrigin) {
                waiting(banner, inbox: inbox)
            }
        }
        .zoomFrame(maxWidth: 760, alignment: .leading)
        .zoomPadding(.horizontal, 32).zoomPadding(.top, 24)
        .frame(maxWidth: .infinity)
    }

    private func waiting(_ banner: SessionRequestBanner, inbox: OwnerInboxModel) -> some View {
        let item = banner.item
        let approval = item.kind == .approval
        return VStack(alignment: .leading, spacing: 6) {
            if banner.fromInbox {
                Button { model.backToOwnerInbox(item.requestId) } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "arrow.left").zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        Text(SessionRequestCopy.back)
                    }
                }
                .buttonStyle(CloudControlStyle(height: 32)).zoomPadding(.bottom, 6)
            }
            HStack(spacing: 8) {
                Circle().fill(CloudTheme.warning).zoomFrame(width: 8, height: 8).accessibilityHidden(true)
                Text(approval ? SessionRequestCopy.waitingApproval : SessionRequestCopy.waitingAnswer)
                if OwnerInbox.isUrgent(item) {
                    Label(SessionRequestCopy.urgent, systemImage: "exclamationmark.triangle").foregroundStyle(CloudTheme.warning)
                }
                Spacer(minLength: 8)
                if banner.more > 0 {
                    Text(SessionRequestCopy.more(banner.more)).foregroundStyle(CloudTheme.placeholder)
                }
            }
            .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
            Text(OwnerInbox.title(item)).zoomFont(size: 14, weight: .medium).foregroundStyle(CloudTheme.foreground)
                .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            HStack(spacing: 8) {
                Spacer(minLength: 0)
                if !banner.fromInbox {
                    Button(approval ? SessionRequestCopy.details : SessionRequestCopy.answerInInbox) {
                        model.backToOwnerInbox(item.requestId)
                    }
                    .buttonStyle(OwnerInboxLinkStyle()).zoomFont(size: 13).zoomPadding(.trailing, 4)
                }
                if approval {
                    Button { inbox.hold(item.requestId, .deny) } label: {
                        Label(OwnerInboxCopy.deny, systemImage: "xmark").zoomFont(size: 13, weight: .medium).zoomPadding(.horizontal, 10)
                    }
                    .buttonStyle(OwnerInboxDenyStyle(height: 28, radius: 6))
                    Button { inbox.hold(item.requestId, .approve) } label: {
                        Label(OwnerInboxCopy.approve, systemImage: "checkmark")
                    }
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 32, fontSize: 13))
                }
            }
            .zoomPadding(.top, 6)
        }
        .zoomPadding(.top, 16).zoomPadding(.horizontal, 16).zoomPadding(.bottom, 12)
        .background(CloudTheme.warningFill, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain)
    }

    /// For the Undo window: the outcome, the title and Undo, untinted.
    private func decided(_ held: OwnerInboxHeld, inbox: OwnerInboxModel) -> some View {
        HStack(spacing: 8) {
            Circle().fill(held.outcome == .denied ? CloudTheme.danger : CloudTheme.success)
                .zoomFrame(width: 8, height: 8).accessibilityHidden(true)
            Text(held.outcome.label).zoomFont(size: 13, weight: .medium).foregroundStyle(CloudTheme.foreground)
            Text(OwnerInbox.title(held.item)).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                .lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 8)
            Button(OwnerInboxCardCopy.undo) { inbox.undo() }
                .buttonStyle(OwnerInboxLinkStyle()).zoomFont(size: 13)
        }
        .zoomPadding(.vertical, 10).zoomPadding(.horizontal, 16)
    }
}
