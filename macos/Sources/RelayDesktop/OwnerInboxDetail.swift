import RelayDesktopCore
import SwiftUI

/// The selected request (Part B §1.5) and its decision bar (§1.6), from the
/// fields a request carries today. `gtk/src/ui/owner_inbox/view.rs` on
/// Linux and Windows.
struct OwnerInboxDetail: View {
    @Environment(AppModel.self) private var model
    let inbox: OwnerInboxModel
    var focus: FocusState<OwnerInboxFocus?>.Binding

    var body: some View {
        let list = inbox.list
        switch list.tab {
        case .waiting:
            if let id = list.selected, let item = list.item(id) {
                card(item, outcome: nil, decide: true).id(id)
            } else if list.search.isEmpty, list.statusNote == nil, list.held == nil {
                quiet(OwnerInboxCardCopy.nothingWaitingDetail)
            }
        case .done:
            if let id = list.selected, let entry = list.decided.first(where: { $0.item.requestId == id }) {
                card(entry.item, outcome: entry).id(id)
            }
        }
    }

    private func quiet(_ text: String) -> some View {
        Text(text).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
            .multilineTextAlignment(.center).zoomPadding(.horizontal, 24)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The request, with Deny and Approve (or the answer field) right under
    /// its details while it waits.
    private func card(_ item: OwnerInboxItem, outcome: OwnerInboxDone?, decide: Bool = false) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                OwnerInboxCard(item: item, outcome: outcome,
                               sessionTitle: item.requesterName.flatMap { model.ownerInboxSessionTitle($0) }) { name in
                    model.openOwnerInboxSession(name, from: outcome == nil ? item.requestId : nil)
                }
                if decide { OwnerInboxDecisionBar(inbox: inbox, item: item, focus: focus) }
            }
                .frame(maxWidth: 680, alignment: .leading)
                .zoomPadding(.top, 32).zoomPadding(.horizontal, 40).zoomPadding(.bottom, 16)
                .frame(maxWidth: .infinity)
        }
    }
}

/// Who asked, what, the agent's note, what it wants to do and the details.
private struct OwnerInboxCard: View {
    let item: OwnerInboxItem
    let outcome: OwnerInboxDone?
    /// The session the request came from, shown over the agent's name.
    let sessionTitle: String?
    let openSession: (String) -> Void
    @State private var details = false
    @State private var raw = false

    var body: some View {
        VStack(alignment: .leading, spacing: 24) {
            VStack(alignment: .leading, spacing: 2) {
                if let sessionTitle {
                    Text(sessionTitle).zoomFont(size: 13, weight: .medium).lineLimit(1)
                        .foregroundStyle(CloudTheme.foreground)
                    Text(OwnerInbox.requester(item)).zoomFont(size: 12).lineLimit(1)
                        .foregroundStyle(CloudTheme.secondary)
                } else {
                    Text(OwnerInbox.requester(item)).zoomFont(size: 13, weight: .medium).lineLimit(1)
                        .foregroundStyle(CloudTheme.foreground)
                }
                // Where it was asked: "Agent reports: Codex · session 019b2f4e… · Bash · relay-app".
                if let source = OwnerInbox.sourceLine(item) {
                    Text(source).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .zoomPadding(.bottom, 4)
            Text(item.question ?? OwnerInbox.title(item))
                .zoomFont(size: 24, weight: .medium).kerning(-0.3)
                .foregroundStyle(CloudTheme.foreground)
                .fixedSize(horizontal: false, vertical: true)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)
            tags
            if item.note != nil || item.requesterName != nil { summary }
            let actions = OwnerInbox.cardActions(item)
            if item.kind == .approval, !actions.isEmpty { wantsTo(actions) }
            if let answer = outcome?.answer {
                VStack(alignment: .leading, spacing: 4) {
                    Text(OwnerInboxCardCopy.yourAnswer).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.placeholder)
                    Text("\u{201C}\(answer)\u{201D}").zoomFont(size: 14).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            detailsSection
        }
    }

    private var tags: some View {
        let approval = item.kind == .approval
        return HStack(spacing: 8) {
            ownerInboxTag(approval ? OwnerInboxCopy.approval : OwnerInboxCopy.question,
                          approval ? CloudTheme.primary : CloudTheme.question,
                          approval ? CloudTheme.approvalFill : CloudTheme.questionFill, vertical: 2, horizontal: 8)
            if let outcome {
                let denied = outcome.outcome == .denied
                ownerInboxTag("\(outcome.outcome.label) \(OwnerInbox.clock(outcome.at))",
                              denied ? CloudTheme.danger : CloudTheme.success,
                              denied ? CloudTheme.dangerFill : CloudTheme.successFill, vertical: 2, horizontal: 8)
            } else if approval, let clock = OwnerInbox.expiresClock(item) {
                HStack(spacing: 4) {
                    if OwnerInbox.isUrgent(item) { Image(systemName: "exclamationmark.triangle").zoomFont(size: 11, weight: .semibold) }
                    Text(OwnerInboxCardCopy.expires(clock)).zoomFont(size: 12, weight: .medium)
                }
                .foregroundStyle(OwnerInbox.isUrgent(item) ? CloudTheme.warning : CloudTheme.placeholder)
                Text(OwnerInboxCardCopy.countsAsDeny).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
            }
        }
    }

    /// The agent's own words, in quotes, and the way into its session.
    private var summary: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let note = item.note {
                Text("\u{201C}\(note)\u{201D}").zoomFont(size: 14).foregroundStyle(CloudTheme.foreground)
                    .lineSpacing(3).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                    .zoomPadding(.leading, 14)
                    .overlay(alignment: .leading) { Rectangle().fill(CloudTheme.hairline).frame(width: 2) }
            }
            if let name = item.requesterName {
                Button { openSession(name) } label: {
                    HStack(spacing: 2) {
                        Text(OwnerInboxCardCopy.seeInSession).underline(color: CloudTheme.hairline)
                        Image(systemName: "arrow.up.right").zoomFont(size: 11)
                    }
                    .zoomFont(size: 13)
                }
                .buttonStyle(OwnerInboxLinkStyle())
                .zoomPadding(.leading, 14)
            }
        }
    }

    private func wantsTo(_ actions: [OwnerInboxAction]) -> some View {
        VStack(spacing: 0) {
            ForEach(Array(actions.enumerated()), id: \.offset) { index, action in
                if index > 0 { Rectangle().fill(CloudTheme.hairline).frame(height: 1) }
                factRow(action.verb, labelWidth: 56) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(action.target).foregroundStyle(CloudTheme.foreground).textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                        if let note = action.note {
                            Text(note).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
        }
        .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 12))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(OwnerInboxCardCopy.wantsTo)
    }

    private func factRow(_ label: String, labelWidth: CGFloat, @ViewBuilder value: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 16) {
            Text(label).foregroundStyle(CloudTheme.secondary).zoomFrame(minWidth: labelWidth, alignment: .leading)
                .fixedSize()
            value().frame(maxWidth: .infinity, alignment: .leading)
        }
        .zoomFont(size: 13)
        .zoomPadding(.vertical, 10).zoomPadding(.horizontal, 14)
    }

    private var detailsSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button { details.toggle() } label: {
                HStack(spacing: 4) {
                    Text(OwnerInboxCardCopy.details).zoomFont(size: 13, weight: .medium)
                    Image(systemName: "chevron.down").zoomFont(size: 10, weight: .semibold)
                        .rotationEffect(.degrees(details ? 180 : 0))
                }
                .zoomFrame(height: 24).contentShape(Rectangle())
            }
            .buttonStyle(OwnerInboxLinkStyle())
            .animation(.easeInOut(duration: 0.15), value: details)
            if details {
                VStack(spacing: 0) {
                    if let asked = OwnerInbox.requestedAt(item) {
                        factRow(OwnerInboxCardCopy.asked, labelWidth: 88) { Text(asked) }
                        Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                    }
                    if item.singleUse == true {
                        factRow(OwnerInboxCardCopy.covers, labelWidth: 88) { Text(OwnerInboxCardCopy.oneUse) }
                        Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                    }
                    factRow(OwnerInboxCardCopy.request, labelWidth: 88) {
                        Text(item.requestId).zoomFont(size: 12, design: .monospaced).textSelection(.enabled)
                    }
                    Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                    factRow(OwnerInboxCardCopy.rawRequest, labelWidth: 88) {
                        Button(raw ? OwnerInboxCardCopy.hide : OwnerInboxCardCopy.show) { raw.toggle() }
                            .buttonStyle(OwnerInboxLinkStyle())
                    }
                }
                .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 12))
                if raw {
                    Text(OwnerInbox.raw(item)).zoomFont(size: 12, design: .monospaced)
                        .textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .zoomPadding(.vertical, 12).zoomPadding(.horizontal, 16)
                        .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 8))
                }
            }
        }
    }
}

/// Muted text that inks on hover.
struct OwnerInboxLinkStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Styled(configuration: configuration) }
    private struct Styled: View {
        let configuration: Configuration
        @State private var hovered = false
        var body: some View {
            configuration.label
                .foregroundStyle(hovered || configuration.isPressed ? CloudTheme.foreground : CloudTheme.secondary)
                .onHover { hovered = $0 }
                .actionCursor()
        }
    }
}

/// Deny and Approve, or the answer field (Part B §1.6), under the
/// request's details.
private struct OwnerInboxDecisionBar: View {
    let inbox: OwnerInboxModel
    let item: OwnerInboxItem
    var focus: FocusState<OwnerInboxFocus?>.Binding

    var body: some View {
        let sending = inbox.list.sending == item.requestId
        VStack(spacing: 8) {
            if let notice = inbox.list.notice {
                Text(notice).zoomFont(size: 12, weight: .medium).foregroundStyle(CloudTheme.warning)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            if OwnerInbox.isExpired(item) {
                Text(OwnerInboxCopy.expired).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
                    .frame(maxWidth: .infinity).zoomFrame(height: 36)
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(CloudTheme.hairline))
            } else if item.kind == .approval {
                approval
            } else {
                answerControls(sending: sending)
                if inbox.hasChoiceDraft(item) {
                    Text("Send your typed answer, or clear it to select a choice.")
                        .zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
        .disabled(sending)
    }

    private var approval: some View {
        HStack(spacing: 8) {
            Button { inbox.hold(item.requestId, .deny) } label: {
                label("xmark", OwnerInboxCopy.deny, key: "D")
            }
            .buttonStyle(OwnerInboxDenyStyle())
            Button { inbox.hold(item.requestId, .approve) } label: {
                label("checkmark", OwnerInboxCopy.approve, key: "A")
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle(height: 36, fontSize: 13, expands: true))
        }
    }

    private func label(_ symbol: String, _ title: String, key: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).zoomFont(size: 12, weight: .semibold)
            Text(title).zoomFont(size: 13, weight: .medium)
            Text(key).zoomFont(size: 12).opacity(0.55).zoomPadding(.leading, 2)
        }
        .frame(maxWidth: .infinity)
    }

    /// How a question is answered: Yes and No, a button per choice, tick
    /// boxes and Submit, or words; a question that allows another answer
    /// adds the field. `owner_inbox_answer` in GTK's view matches.
    @ViewBuilder
    private func answerControls(sending: Bool) -> some View {
        let id = item.requestId
        switch OwnerInbox.answerStyle(item) {
        case .text:
            answer(sending: sending)
        case .yesNo(let yes, let no):
            HStack(alignment: .top, spacing: 8) {
                choiceButton(id, no, title: OwnerInboxCopy.no).buttonStyle(OwnerInboxChoiceStyle())
                choiceButton(id, yes, title: OwnerInboxCopy.yes)
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 36, fontSize: 13, expands: true))
            }
            if item.allowOther { answer(sending: sending, placeholder: OwnerInboxCopy.otherPlaceholder) }
        case .pick:
            VStack(spacing: 6) {
                ForEach(item.choices, id: \.id) { choice in
                    choiceButton(id, choice, title: choice.label).buttonStyle(OwnerInboxChoiceStyle())
                }
            }
            if item.allowOther { answer(sending: sending, placeholder: OwnerInboxCopy.otherPlaceholder) }
        case .tick:
            VStack(alignment: .leading, spacing: 6) {
                ForEach(item.choices, id: \.id) { choice in
                    Toggle(isOn: Binding(get: { inbox.list.open == id && inbox.list.picked.contains(choice.id) },
                                         set: { _ in inbox.toggleChoice(id, choice.id) })) {
                        choiceLabel(choice, title: choice.label, detail: true)
                    }
                    .toggleStyle(.checkbox)
                }
                Button(OwnerInboxCopy.submit) { inbox.submitChoices(id) }
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 36, fontSize: 13, expands: true))
                    .disabled(!inbox.canSubmitChoices(item))
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if item.allowOther { answer(sending: sending, placeholder: OwnerInboxCopy.tickOtherPlaceholder) }
        }
    }

    /// A choice as a button that answers with it in one tap. Yes and No
    /// keep the agent's own label and description under them.
    private func choiceButton(_ id: String, _ choice: OwnerInboxChoice, title: String) -> some View {
        Button { inbox.answerChoice(id, choice.id) } label: {
            choiceLabel(choice, title: title, detail: title != choice.label || choice.description != nil)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .accessibilityLabel(title == choice.label ? title : "\(title), \(choice.label)")
        .disabled(inbox.hasChoiceDraft(item))
    }

    /// A choice's title, with the agent's label (when the title is Yes or
    /// No) and its description under it.
    private func choiceLabel(_ choice: OwnerInboxChoice, title: String, detail: Bool) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).zoomFont(size: 13, weight: .medium).fixedSize(horizontal: false, vertical: true)
            if detail, let note = OwnerInbox.choiceNote(choice, title: title) {
                Text(note).zoomFont(size: 11).opacity(0.7).fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private func answer(sending: Bool, placeholder: String = OwnerInboxCardCopy.typeAnswer) -> some View {
        @Bindable var inbox = inbox
        return HStack(alignment: .bottom, spacing: 8) {
            TextField(placeholder, text: $inbox.answer, axis: .vertical)
                .textFieldStyle(.plain).zoomFont(size: 14).lineLimit(1...7)
                .zoomPadding(.vertical, 8).zoomPadding(.horizontal, 12)
                .zoomFrame(minHeight: 36)
                .background(CloudTheme.card, in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8)
                    .strokeBorder(focus.wrappedValue == .answer ? CloudTheme.ring : .clear, lineWidth: 2))
                .focused(focus, equals: .answer)
                .onChange(of: focus.wrappedValue) { _, now in if now == .answer { inbox.pinSelection() } }
                .onExitCommand { focus.wrappedValue = .page }
                .accessibilityLabel(OwnerInboxCardCopy.yourAnswer)
            Button { inbox.holdAnswer(item.requestId); focus.wrappedValue = .page } label: {
                HStack(spacing: 6) {
                    Text(OwnerInboxCardCopy.send)
                    Text("⌘↩").opacity(0.55)
                }
            }
            .buttonStyle(AgentRelayPrimaryButtonStyle(height: 36, fontSize: 13))
            .keyboardShortcut(.return, modifiers: .command)
            .disabled(!OwnerInbox.answerOK(inbox.answer))
        }
    }
}

/// A choice: the card's surface with a hairline, darker on hover.
private struct OwnerInboxChoiceStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { Styled(configuration: configuration) }
    private struct Styled: View {
        let configuration: Configuration
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovering = false
        var body: some View {
            configuration.label
                .foregroundStyle(CloudTheme.foreground)
                .zoomPadding(.vertical, 8).zoomPadding(.horizontal, 12)
                .zoomFrame(minHeight: 36)
                .background(isEnabled && (hovering || configuration.isPressed) ? CloudTheme.hover : CloudTheme.card,
                            in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(CloudTheme.hairline))
                .contentShape(Rectangle())
                .onHover { hovering = $0 }
                .opacity(isEnabled ? 1 : 0.35)
        }
    }
}

/// Deny: red text on red 16 %, 24 % on hover.
struct OwnerInboxDenyStyle: ButtonStyle {
    var height: CGFloat = 36
    var radius: CGFloat = 8
    func makeBody(configuration: Configuration) -> some View { Styled(configuration: configuration, height: height, radius: radius) }
    private struct Styled: View {
        let configuration: Configuration
        let height: CGFloat
        let radius: CGFloat
        @Environment(\.isEnabled) private var isEnabled
        @State private var hovered = false
        var body: some View {
            configuration.label
                .foregroundStyle(CloudTheme.danger)
                .zoomFrame(height: height)
                .background(hovered || configuration.isPressed ? CloudTheme.dangerFillHover : CloudTheme.dangerFill,
                            in: RoundedRectangle(cornerRadius: radius))
                .contentShape(Rectangle())
                .onHover { hovered = $0 }
                .opacity(isEnabled ? 1 : 0.35)
                .actionCursor()
        }
    }
}
