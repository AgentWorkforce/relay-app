import RelayDesktopCore
import SwiftUI

/// The Inbox (`DesktopPage.ownerInbox`; desktop design Part B §1): the
/// requests on the left with search and the filter, the selected one on the
/// right with its decision bar. A decision waits five seconds for Undo
/// before it is sent. J/K or the arrows move, A approves, D denies, Return
/// starts an answer and ⌘Z takes a decision back.
/// `gtk/src/ui/owner_inbox/view.rs` on Linux and Windows.
struct OwnerInboxPage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.uiZoom) private var zoom
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let inbox: OwnerInboxModel
    @FocusState private var focus: OwnerInboxFocus?

    var body: some View {
        let list = inbox.list
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                OwnerInboxFilterBar(inbox: inbox, focus: $focus)
                OwnerInboxListColumn(inbox: inbox) { focus = .page }
            }
            .frame(width: zoom.scale(360))
            Rectangle().fill(CloudTheme.hairline).frame(width: 1)
            OwnerInboxDetail(inbox: inbox, focus: $focus)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(CloudTheme.background)
        .overlay(alignment: .bottom) {
            if let held = list.held {
                OwnerInboxUndoBar(held: held, textFocused: focus == .search || focus == .answer) { inbox.undo() }
                    .id(held.token)
                    .transition(reduceMotion ? .opacity : .opacity.combined(with: .offset(y: 6)).combined(with: .scale(scale: 0.98)))
                    .zoomPadding(.bottom, 24).zoomPadding(.horizontal, 24)
            }
        }
        .animation(reduceMotion ? nil : .timingCurve(0.2, 0, 0, 1, duration: 0.22), value: list.held?.token)
        .focusable()
        .focused($focus, equals: .page)
        .focusEffectDisabled()
        .onKeyPress(phases: [.down, .repeat]) { handle($0) }
        .onAppear { focus = .page }
    }

    /// Inbox keys (Part B §1.8), only while no text field has focus.
    private func handle(_ press: KeyPress) -> KeyPress.Result {
        guard focus != .search, focus != .answer else { return .ignored }
        guard press.modifiers.isDisjoint(with: [.command, .control, .option]) else { return .ignored }
        let list = inbox.list
        let item = list.tab == .waiting ? list.selected.flatMap(list.item) : nil
        switch press.key {
        case .downArrow: inbox.step(1)
        case .upArrow: inbox.step(-1)
        case .return:
            guard let item, OwnerInbox.takesWords(item) else { return .ignored }
            focus = .answer
        default:
            switch press.characters.lowercased() {
            case "j": inbox.step(1)
            case "k": inbox.step(-1)
            case "a", "d":
                guard let item, item.kind == .approval, press.phase == .down else { return .ignored }
                inbox.hold(item.requestId, press.characters.lowercased() == "a" ? .approve : .deny)
            default: return .ignored
            }
        }
        return .handled
    }
}

enum OwnerInboxFocus: Hashable { case page, search, answer }

/// Search and the filter (Part B §1.3).
private struct OwnerInboxFilterBar: View {
    let inbox: OwnerInboxModel
    var focus: FocusState<OwnerInboxFocus?>.Binding
    @State private var open = false

    var body: some View {
        let list = inbox.list
        HStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass").zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                TextField(OwnerInboxCardCopy.search, text: Binding(get: { inbox.list.search }, set: { inbox.setSearch($0) }))
                    .textFieldStyle(.plain).zoomFont(size: 13)
                    .focused(focus, equals: .search)
                    .onExitCommand { inbox.setSearch(""); focus.wrappedValue = .page }
                    .accessibilityLabel(OwnerInboxCardCopy.search)
                if !list.search.isEmpty {
                    Button { inbox.setSearch("") } label: {
                        Image(systemName: "xmark").zoomFont(size: 8, weight: .semibold)
                            .zoomFrame(width: 18, height: 18)
                            .background(CloudTheme.muted, in: Circle())
                    }
                    .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
                    .accessibilityLabel(OwnerInboxCardCopy.clearSearch)
                }
            }
            .zoomPadding(.leading, 10).zoomPadding(.trailing, 8).zoomFrame(height: 28)
            .background(focus.wrappedValue == .search ? CloudTheme.background : CloudTheme.card, in: RoundedRectangle(cornerRadius: 6))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(focus.wrappedValue == .search ? CloudTheme.input : .clear))

            Button { open.toggle() } label: {
                HStack(spacing: 6) {
                    Image(systemName: "line.3.horizontal.decrease").zoomFont(size: 12)
                    if list.filter != .all { Circle().fill(dot(list.filter)).zoomFrame(width: 8, height: 8) }
                    Text(list.tab.label).zoomFont(size: 13)
                    Text("\(list.count(list.tab))").zoomFont(size: 13).monospacedDigit().foregroundStyle(CloudTheme.placeholder)
                    Image(systemName: "chevron.down").zoomFont(size: 9, weight: .semibold).foregroundStyle(CloudTheme.secondary)
                }
                .zoomPadding(.horizontal, 8).zoomFrame(height: 28)
                .contentShape(Rectangle())
            }
            .buttonStyle(SessionFilterRowStyle())
            .accessibilityLabel("\(OwnerInboxCardCopy.filter): \(list.tab.label), \(list.filter.label)")
            .popover(isPresented: $open, arrowEdge: .bottom) { menu(list) }
        }
        .zoomPadding(.vertical, 8).zoomPadding(.horizontal, 10)
    }

    private func menu(_ list: OwnerInboxList) -> some View {
        VStack(spacing: 0) {
            ForEach(OwnerInboxTab.allCases, id: \.self) { tab in
                row(tab.label, count: list.count(tab), on: list.tab == tab, dot: nil) { inbox.setTab(tab) }
            }
            Divider().zoomPadding(.vertical, 4)
            ForEach(OwnerInboxFilter.allCases, id: \.self) { kind in
                row(kind.label, count: list.count(list.tab, kind), on: list.filter == kind, dot: dot(kind)) { inbox.setFilter(kind) }
            }
        }
        .zoomPadding(4).zoomFrame(width: 200)
    }

    private func row(_ title: String, count: Int, on: Bool, dot: Color?, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: "checkmark").zoomFont(size: 11, weight: .medium).opacity(on ? 1 : 0)
                if let dot { Circle().fill(dot).zoomFrame(width: 8, height: 8) }
                Text(title).zoomFont(size: 13)
                Spacer(minLength: 12)
                Text("\(count)").zoomFont(size: 12).monospacedDigit().foregroundStyle(CloudTheme.placeholder)
            }
            .zoomPadding(.horizontal, 8).zoomFrame(height: 28)
            .contentShape(Rectangle())
        }
        .buttonStyle(SessionFilterRowStyle())
        .accessibilityAddTraits(on ? .isSelected : [])
    }

    private func dot(_ kind: OwnerInboxFilter) -> Color {
        switch kind {
        case .all: return CloudTheme.placeholder
        case .questions: return CloudTheme.question
        case .approvals: return CloudTheme.primary
        }
    }
}

/// The rows (Part B §1.4): who and when, the title, and the kind or outcome.
private struct OwnerInboxListColumn: View {
    @Environment(\.uiZoom) private var zoom
    let inbox: OwnerInboxModel
    let picked: () -> Void

    var body: some View {
        let list = inbox.list
        VStack(spacing: 0) {
            if let note = list.statusNote {
                Text(note).zoomFont(size: 12).foregroundStyle(CloudTheme.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .zoomPadding(.horizontal, 20).zoomPadding(.bottom, 8)
            }
            TimelineView(.periodic(from: .now, by: 30)) { clock in
                if list.tab == .waiting { waiting(list, now: clock.date) } else { done(list) }
            }
        }
    }

    @ViewBuilder private func waiting(_ list: OwnerInboxList, now: Date) -> some View {
        let rows = list.shown
        if rows.isEmpty {
            empty(list.search.isEmpty ? (list.statusNote == nil ? OwnerInboxCardCopy.nothingWaiting : "")
                  : OwnerInboxCardCopy.noMatches(list.search))
        } else {
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(spacing: 0) {
                        Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                        ForEach(rows, id: \.requestId) { item in
                            row(item, selected: list.selected == item.requestId, when: when(item, now: now),
                                tag: ownerInboxTag(item.kind == .approval ? OwnerInboxCopy.approval : OwnerInboxCopy.question,
                                         item.kind == .approval ? CloudTheme.primary : CloudTheme.question,
                                         item.kind == .approval ? CloudTheme.approvalFill : CloudTheme.questionFill))
                            .id(item.requestId)
                            Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                        }
                        if list.truncated {
                            Text(OwnerInboxCopy.truncated).zoomFont(size: 11).foregroundStyle(CloudTheme.secondary)
                                .zoomPadding(12)
                        }
                    }
                }
                .onChange(of: list.selected) { _, id in if let id { proxy.scrollTo(id) } }
            }
        }
    }

    @ViewBuilder private func done(_ list: OwnerInboxList) -> some View {
        let rows = list.decided
        if rows.isEmpty {
            empty(list.search.isEmpty ? OwnerInboxCardCopy.nothingDecided : OwnerInboxCardCopy.noMatches(list.search))
        } else {
            ScrollView {
                LazyVStack(spacing: 0) {
                    Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                    ForEach(rows, id: \.item.requestId) { entry in
                        let denied = entry.outcome == .denied
                        row(entry.item, selected: list.selected == entry.item.requestId,
                            when: AnyView(Text(OwnerInbox.clock(entry.at)).foregroundStyle(CloudTheme.placeholder)),
                            tag: ownerInboxTag(entry.outcome.label, denied ? CloudTheme.danger : CloudTheme.success,
                                     denied ? CloudTheme.dangerFill : CloudTheme.successFill))
                        Rectangle().fill(CloudTheme.hairline).frame(height: 1)
                    }
                }
            }
        }
    }

    private func empty(_ text: String) -> some View {
        Text(text).zoomFont(size: 13).foregroundStyle(CloudTheme.secondary)
            .multilineTextAlignment(.center).zoomPadding(.horizontal, 20)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func row(_ item: OwnerInboxItem, selected: Bool, when: AnyView, tag: some View) -> some View {
        let title = OwnerInbox.title(item)
        return Button {
            inbox.select(item.requestId)
            picked()
        } label: {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text(OwnerInbox.requester(item)).lineLimit(1).truncationMode(.tail)
                        .foregroundStyle(CloudTheme.secondary)
                    Spacer(minLength: 8)
                    when
                }
                .zoomFont(size: 12)
                Text(title).zoomFont(size: 14, weight: .medium).lineLimit(1).truncationMode(.tail)
                    .foregroundStyle(CloudTheme.foreground).help(title)
                tag
            }
            .zoomPadding(.vertical, 10).zoomPadding(.horizontal, 20)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .buttonStyle(OwnerInboxRowStyle(selected: selected))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    /// "now", "4m"; an urgent approval counts its minutes down in amber.
    private func when(_ item: OwnerInboxItem, now: Date) -> AnyView {
        guard OwnerInbox.isUrgent(item) else {
            return AnyView(Text(OwnerInbox.ago(item, now: now)).foregroundStyle(CloudTheme.placeholder))
        }
        let left = item.kind == .approval ? OwnerInbox.minutesLeft(item, now: now) : nil
        let words = item.kind == .approval && OwnerInbox.isExpired(item, now: now) ? OwnerInboxCardCopy.expired
            : left.map(OwnerInboxCardCopy.minutesLeft) ?? OwnerInbox.ago(item, now: now)
        return AnyView(HStack(spacing: 4) {
            Image(systemName: "exclamationmark.triangle").zoomFont(size: 11, weight: .semibold)
            Text(words)
        }
        .foregroundStyle(CloudTheme.warning)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(OwnerInboxCopy.urgent), \(words)"))
    }
}

/// A kind or outcome tag: 12 pt medium on its own tint.
func ownerInboxTag(_ text: String, _ ink: Color, _ fill: Color, vertical: CGFloat = 0, horizontal: CGFloat = 6) -> some View {
    Text(text).zoomFont(size: 12, weight: .medium).foregroundStyle(ink)
        .zoomPadding(.vertical, vertical).zoomPadding(.horizontal, horizontal)
        .zoomFrame(minHeight: 16)
        .background(fill, in: RoundedRectangle(cornerRadius: 6))
}

/// Hover fills, selected keeps the card fill.
private struct OwnerInboxRowStyle: ButtonStyle {
    let selected: Bool
    func makeBody(configuration: Configuration) -> some View { Row(configuration: configuration, selected: selected) }
    private struct Row: View {
        let configuration: Configuration
        let selected: Bool
        @State private var hovered = false
        var body: some View {
            configuration.label
                .background(selected ? CloudTheme.card : hovered || configuration.isPressed ? CloudTheme.muted : .clear)
                .onHover { hovered = $0 }
        }
    }
}

/// The Undo bar (Part B §1.7): the outcome, the title, Undo ⌘Z and a line
/// that runs out with the five seconds.
private struct OwnerInboxUndoBar: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let held: OwnerInboxHeld
    let textFocused: Bool
    let undo: () -> Void
    @State private var runningOut = false

    var body: some View {
        HStack(spacing: 8) {
            Circle().fill(held.outcome == .denied ? Color(red: 0xd9 / 255, green: 0x5b / 255, blue: 0x63 / 255) : CloudTheme.success)
                .zoomFrame(width: 8, height: 8)
            Text(held.outcome.label).zoomFont(size: 13, weight: .medium)
            Text(OwnerInbox.title(held.item)).zoomFont(size: 13).lineLimit(1).truncationMode(.tail).opacity(0.6)
            Spacer(minLength: 8)
            Button(action: undo) {
                HStack(spacing: 6) {
                    Text(OwnerInboxCardCopy.undo).zoomFont(size: 13, weight: .medium)
                    Text("⌘Z").zoomFont(size: 11).zoomPadding(.horizontal, 4)
                        .overlay(RoundedRectangle(cornerRadius: 4).strokeBorder(.primary.opacity(1)))
                        .opacity(0.5)
                }
                .zoomPadding(.horizontal, 10).zoomFrame(height: 28)
                .background(CloudTheme.background.opacity(0.14), in: RoundedRectangle(cornerRadius: 6))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .keyboardShortcut(textFocused ? nil : KeyboardShortcut("z", modifiers: .command))
        }
        .foregroundStyle(CloudTheme.background)
        .zoomPadding(EdgeInsets(top: 6, leading: 14, bottom: 6, trailing: 6))
        .background(CloudTheme.foreground, in: RoundedRectangle(cornerRadius: 8))
        .overlay(alignment: .bottomLeading) {
            GeometryReader { box in
                Rectangle().fill(CloudTheme.background.opacity(0.35))
                    .frame(width: runningOut ? 0 : box.size.width, height: 2)
                    .frame(maxHeight: .infinity, alignment: .bottom)
            }
            .clipShape(RoundedRectangle(cornerRadius: 8))
            .allowsHitTesting(false)
        }
        .frame(maxWidth: 520)
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.updatesFrequently)
        .onAppear {
            withAnimation(.linear(duration: 5)) { runningOut = true }
        }
    }
}
