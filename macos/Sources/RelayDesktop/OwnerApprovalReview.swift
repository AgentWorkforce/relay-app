import Foundation
import RelayDesktopCore
import SwiftUI

struct OwnerApprovalReview: Identifiable {
    let item: OwnerInboxItem
    let decision: OwnerInboxDecision
    let identity: String
    var id: String { item.requestId }

    /// Summary strings are useful in a row; review must preserve every field.
    static func actionDetails(_ action: JSONValue) -> String {
        if case .string(let text) = action { return text }
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return (try? encoder.encode(action)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }

    func canConfirm(current: OwnerInboxItem?, identity: String, now: Date) -> Bool {
        guard identity == self.identity, let current else { return false }
        // Delivery bookkeeping can change while this sheet is open. Every
        // request field, including future contract fields, must still match.
        guard let data = try? JSONEncoder().encode(current),
              var fields = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any] else { return false }
        fields["alerted"] = item.alerted
        guard let normalized = try? JSONSerialization.data(withJSONObject: fields),
              let request = try? JSONDecoder().decode(OwnerInboxItem.self, from: normalized),
              request == item else { return false }
        guard let expires = item.expiresAt else { return true }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = formatter.date(from: expires) ?? ISO8601DateFormatter().date(from: expires) else { return false }
        return now < date
    }
}

struct OwnerApprovalReviewSheet: View {
    @Environment(AppModel.self) private var model
    let review: OwnerApprovalReview
    let inbox: OwnerInboxModel
    let close: () -> Void

    var body: some View {
        TimelineView(.periodic(from: .now, by: 1)) { clock in
            let sending = inbox.list.sending != nil
            let current = inbox.list.item(review.id)
            let valid = review.canConfirm(current: current, identity: model.readIdentity, now: clock.date)
            VStack(alignment: .leading, spacing: 16) {
                Text(review.decision == .approve ? "Review approval" : "Review denial").zoomFont(size: 18, weight: .medium)
                Text(OwnerInbox.requester(review.item)).zoomFont(size: 13, weight: .medium)
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        Text("Requested actions").foregroundStyle(CloudTheme.secondary)
                        ForEach(Array(review.item.actions.enumerated()), id: \.offset) { _, action in
                            Text(OwnerApprovalReview.actionDetails(action)).zoomFont(size: 12, design: .monospaced)
                                .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                        }
                        if let note = review.item.note { Text(note).textSelection(.enabled) }
                        if review.item.singleUse == true { Text(OwnerInboxCopy.singleUse) }
                        Text("Request: \(review.id)").textSelection(.enabled)
                        if let expires = review.item.expiresAt { Text("Expires: \(expires)") }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                }.frame(maxHeight: 360)
                if !valid { Text("This request changed or expired. Read the current request before deciding.").foregroundStyle(CloudTheme.warning) }
                if let notice = inbox.list.notice { Text(notice).foregroundStyle(CloudTheme.warning) }
                HStack {
                    Button("Cancel", action: close).keyboardShortcut(.cancelAction).disabled(sending)
                    Spacer()
                    Button(sending ? OwnerInboxCopy.sending : (review.decision == .approve ? "Approve" : "Deny")) {
                        Task {
                            guard review.canConfirm(current: inbox.list.item(review.id), identity: model.readIdentity, now: Date()) else { return }
                            await inbox.decide(review.id, review.decision)
                            if inbox.list.item(review.id) == nil { close() }
                        }
                    }.buttonStyle(AgentRelayPrimaryButtonStyle()).disabled(sending || !valid)
                }
            }.zoomFont(size: 13).zoomPadding(24).zoomFrame(width: 600)
        }
    }
}
