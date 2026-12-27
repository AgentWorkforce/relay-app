import Foundation

/// Display-only fields shared by pending and completed request details.
/// Reading a completed request never prepares or sends another decision.
struct OwnerApprovalDetails {
    struct Field: Equatable {
        let label: String
        let value: String
    }
    let fields: [Field]

    init(_ item: OwnerApprovalRequest) {
        var result: [Field] = []
        func add(_ label: String, _ value: String?, prose: Bool = false) {
            guard let value, !value.isEmpty else { return }
            result.append(Field(label: label, value: prose ? OwnerApprovalText.prose(value) : OwnerApprovalText.visible(value)))
        }
        func date(_ label: String, _ value: Date?) {
            guard let value else { return }
            add(label, value.formatted(date: .abbreviated, time: .standard))
        }
        add("Status", item.status.capitalized)
        if item.kind == "question" {
            if item.status == "answered" {
                // The API's answer already combines choice labels and typed words.
                // Older servers may return only the selected IDs.
                add("Answer", item.answer ?? OwnerApprovalText.answerLabel(item.other, choiceIDs: item.answeredChoiceIDs, of: item), prose: true)
                add("Selected choice IDs", item.answeredChoiceIDs?.joined(separator: ", "))
            }
            if let choices = item.structuredChoices {
                add("Options", choices.map { "[\($0.id)] " + OwnerApprovalText.choiceLine($0) }.joined(separator: "\n"), prose: true)
                add("Multiple choices", item.multi_select ? "Yes" : "No")
                add("Written answer allowed", item.allow_other ? "Yes" : "No")
            } else if let choices = item.choices, choices != .null {
                add("Options", choices.display)
            }
        }
        date("Requested", item.created_at)
        date("Decided", item.decided_at)
        date("Answered", item.answered_at)
        date("Cancelled", item.cancelled_at)
        if let expiry = item.expires_at { date("Expiry", expiry) }
        else { add("Expiry", "No request deadline") }
        if item.kind == "approval" {
            add("Environment", item.environment ?? "Not provided")
            if let singleUse = item.single_use { add("Single use", singleUse ? "Yes" : "No") }
            if let replacement = item.replacement_required { add("Replacement required", replacement ? "Yes" : "No") }
            add("Approval ID", item.approval_id)
        }
        if let source = item.source {
            add("Harness", source.harness.map(OwnerApprovalText.harnessName))
            add("Source session", source.session_id)
            add("Tool", source.tool)
            add("Working directory", source.cwd_label)
        }
        add("Origin session", item.origin_session_id)
        add("Session kind", item.origin_session_kind)
        add("Origin thread", item.origin_thread_id)
        add("Origin run", item.origin_run_id)
        add("Request ID", item.id)
        add("Action digest", item.action_digest)
        fields = result
    }
}
