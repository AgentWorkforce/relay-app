import SwiftUI

// The chat's session rows. Each keeps its own state (expanded, on screen),
// so expanding a row or scrolling one in or out re-renders that row only,
// never the whole workspace view.

/// One session event: a prompt or reply as a bubble, a tool call or other
/// activity as a compact row. A relay message in the session is a bubble
/// under its "⇄ Agent Relay" marker: one to the agent on the person's side,
/// one it sent on its own. Long content is cut with "Show more".
struct SessionEventBubble: View {
    let row: SessionEventRow
    let agentName: String
    let accent: Color
    /// Draws the posted pictures a person's prompt names in its
    /// `Attachments:` block (`SessionAttachmentBlock`); nil leaves the text.
    var pictures: AttachmentPictureContext? = nil
    @State private var expanded = false
    private var alpha: Bool {
        #if RELAY_STAGING
        true
        #else
        false
        #endif
    }

    var body: some View {
        let attached = attachedPictures
        let text = attached?.text ?? row.text
        let preview = SessionTimeline.preview(text)
        let shown = expanded ? text : preview.text
        if let mark = row.mark {
            VStack(alignment: mark.isIncoming ? .trailing : .leading, spacing: 4) {
                Text(mark.label)
                    .font(.system(size: 10, weight: .medium)).foregroundStyle(accent).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: mark.isIncoming ? .trailing : .leading)
                    .accessibilityIdentifier("Relay marker")
                message(shown: shown, preview: preview, person: mark.isIncoming)
            }
        } else {
            switch row.event.role {
            case .person, .agent:
                message(shown: shown, preview: preview, person: row.event.role == .person,
                        attached: attached?.pictures ?? [])
            case .tool, .activity:
                compact(shown: shown, preview: preview)
            }
        }
    }

    /// The pictures of a person's own prompt, which the core hands the
    /// session as text with no relay envelope (owner native input), and
    /// that text without their lines. Only a whole prompt is read: a row
    /// the session store shortened, or one with a relay mark, keeps its text.
    private var attachedPictures: SessionAttachmentBlock.Parsed? {
        guard pictures != nil, row.mark == nil, row.event.role == .person,
              !row.event.contentTruncated else { return nil }
        return SessionAttachmentBlock.parse(row.text)
    }

    /// A bubble: the person's side (a prompt, or a relay message to the
    /// agent) or the agent's.
    private func message(shown: String, preview: (text: String, isCut: Bool), person: Bool,
                         attached: [SessionAttachmentBlock.Picture] = []) -> some View {
        HStack(alignment: .bottom) {
            if person { Spacer(minLength: 45) }
            VStack(alignment: .leading, spacing: 5) {
                if !shown.isEmpty || attached.isEmpty {
                    Text(ChatLinks.render(shown)).font(.system(size: alpha ? 17 : 14))
                        .textSelection(.enabled).tint(accent)
                }
                if preview.isCut || row.event.contentTruncated {
                    showMore(canExpand: preview.isCut)
                }
                if let pictures {
                    ForEach(Array(attached.enumerated()), id: \.offset) { _, item in
                        AttachmentPicture(attachment: item.attachment, context: pictures) {
                            // The line as written, never a link built from it.
                            Text(item.line).font(.system(size: 12)).foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                    }
                }
                if !alpha { Text(person ? "In session" : "\(agentName) · in session")
                    .font(.system(size: 10)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            .padding(.horizontal, alpha ? (person ? 14 : 0) : 12)
            .padding(.vertical, alpha ? (person ? 10 : 0) : 12)
            .background(alpha ? (person ? AlphaTheme.field : Color.clear)
                        : (person ? accent.opacity(0.06) : Color(.secondarySystemGroupedBackground)),
                        in: RoundedRectangle(cornerRadius: alpha ? 20 : 12))
            .overlay(RoundedRectangle(cornerRadius: alpha ? 20 : 12).strokeBorder(Color.secondary.opacity(alpha ? 0 : 0.15)))
            if !person { Spacer(minLength: alpha ? 0 : 45) }
        }
        .accessibilityIdentifier(person ? "Session prompt" : "Session reply")
    }

    private func compact(shown: String, preview: (text: String, isCut: Bool)) -> some View {
        let tool = row.event.role == .tool
        let collapsedLimit = 240
        let canExpand = preview.isCut || preview.text.count > collapsedLimit
            || preview.text.split(separator: "\n", omittingEmptySubsequences: false).count > 3
        let title = alpha && row.event.key.source == "relay_presence" ? "Live activity"
            : tool ? (row.event.toolName.isEmpty ? "Tool" : row.event.toolName)
            : (row.event.kind.isEmpty ? "Activity" : row.event.kind.replacingOccurrences(of: "_", with: " "))
        return VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Image(systemName: tool ? "wrench.and.screwdriver" : "circle.dotted")
                    .font(.system(size: 11)).foregroundStyle(.secondary)
                Text(title).font(.system(size: alpha ? 15 : 12, weight: .semibold, design: tool ? .monospaced : .default))
                if !row.event.toolStatus.isEmpty {
                    Text(row.event.toolStatus).font(.system(size: 11)).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            if !row.event.filesTouched.isEmpty {
                Text(SessionTimeline.filesSummary(row.event.filesTouched))
                    .font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary).lineLimit(1)
            }
            if !shown.isEmpty {
                // Collapsed rows are cut here rather than by a line limit, so
                // the text's size does not depend on its wrapped height.
                Text(expanded ? shown : SessionTimeline.collapsed(shown, characters: collapsedLimit))
                    .font(.system(size: alpha ? 13 : 11, design: tool ? .monospaced : .default))
                    .foregroundStyle(.secondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if canExpand || row.event.contentTruncated {
                showMore(canExpand: canExpand)
            }
        }
        .padding(.horizontal, alpha ? 12 : 10).padding(.vertical, alpha ? 10 : 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(alpha ? AlphaTheme.field : Color(.tertiarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: alpha ? 16 : 8))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(tool ? "Session tool row" : "Session activity row")
    }

    /// "Show more" for content cut here, and a note when the session store
    /// itself shortened it (shown once nothing more can be expanded).
    private func showMore(canExpand: Bool) -> some View {
        HStack(spacing: 8) {
            if canExpand {
                Button(expanded ? "Show less" : "Show more") { expanded.toggle() }
                    .font(.system(size: alpha ? 13 : 11, weight: .medium)).buttonStyle(.borderless)
            }
            if row.event.contentTruncated && (expanded || !canExpand) {
                Text("Shortened by the session store").font(.system(size: 10)).foregroundStyle(.secondary)
            }
        }
    }
}

/// The row above the oldest loaded session event. It reads the next older
/// page once it has stayed on screen for half a second (the person scrolled
/// up, or the chat is shorter than the screen; in a longer chat the first
/// scroll to the newest row moves it away before then), again when a page
/// moved the cursor while it stays there, or when tapped. It stops loading
/// on its own when `autoLoads` is false (the store stopped it after an
/// empty page, a failure or repeated restarts); a tap still loads.
struct OlderSessionRow: View {
    /// Changes when a page moves the older cursor.
    let cursorKey: String
    let autoLoads: Bool
    let load: @MainActor () async -> Void
    @State private var visible = false
    @State private var loading = false

    var body: some View {
        Button {
            Task { await run() }
        } label: {
            Label("Load earlier activity", systemImage: "arrow.up.circle")
                .font(.caption).foregroundStyle(.secondary)
        }
        .buttonStyle(.plain).frame(maxWidth: .infinity)
        .accessibilityIdentifier("Load earlier activity")
        .onAppear { if !visible { visible = true } }
        .onDisappear { if visible { visible = false } }
        .task(id: "\(cursorKey)|\(visible)|\(autoLoads)") {
            guard visible, autoLoads else { return }
            try? await Task.sleep(for: .milliseconds(500))
            guard !Task.isCancelled, visible, autoLoads else { return }
            await run()
        }
    }

    /// One load at a time from this row; the client also allows only one
    /// read per session.
    private func run() async {
        guard !loading else { return }
        loading = true
        await load()
        loading = false
    }
}

/// "Working…" at the end of the chat while the agent's turn is open
/// (`SessionTurn`). It only exists while the newest event is recent, and
/// then re-reads the rule every 30 seconds so it clears by age.
struct SessionWorkingRow: View {
    let open: Bool
    let newestEventAt: Date?
    let offline: Bool
    /// A fixed start, so a re-render does not restart the schedule.
    private static let start = Date(timeIntervalSinceReferenceDate: 0)

    var body: some View {
        if SessionTurn.showsWorking(open: open, newestEventAt: newestEventAt, offline: offline, now: Date()) {
            TimelineView(.periodic(from: Self.start, by: 30)) { context in
                if SessionTurn.showsWorking(open: open, newestEventAt: newestEventAt, offline: offline, now: context.date) {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Working…").font(.system(size: 12)).foregroundStyle(.secondary)
                        Spacer()
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityIdentifier("Agent working")
                }
            }
        }
    }
}

/// One run of tool work as a collapsed "Activity" group. Open, it lists
/// each call and result by its tool and target; a line opens that row.
///
/// What is open is kept by row (`ActivityExpansion`) beyond the view's
/// life: when newer tool work joins the run, the group's id changes and
/// SwiftUI makes a new view, which starts from what was open.
struct SessionActivityGroupView: View {
    let group: ActivityGroup
    let agentName: String
    let accent: Color
    @State private var expansion: ActivityExpansion

    /// Every group's open state, by row; read when a group view is made
    /// and written when it changes, on the main thread only.
    private static var kept = ActivityExpansion()

    init(group: ActivityGroup, agentName: String, accent: Color) {
        self.group = group
        self.agentName = agentName
        self.accent = accent
        _expansion = State(initialValue: Self.kept)
    }

    private var expanded: Bool { expansion.isExpanded(group) }
    private var alpha: Bool { RelaySite.current == .staging }

    private func icon(_ row: SessionEventRow) -> String {
        let name = row.event.toolName.lowercased()
        if name.contains("search") { return "magnifyingglass" }
        if name.contains("read") || name.contains("view") { return "doc.text" }
        if name.contains("edit") || name.contains("patch") { return "pencil" }
        return "terminal"
    }

    private func update(_ change: (inout ActivityExpansion) -> Void) {
        change(&expansion)
        change(&Self.kept)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                let open = !expanded
                update { $0.setExpanded(open, group) }
            } label: {
                HStack(spacing: 6) {
                    if !alpha { Image(systemName: expanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 10, weight: .semibold)).foregroundStyle(.secondary)
                    }
                    Text("Activity").font(.system(size: alpha ? 15 : 12, weight: alpha ? .regular : .semibold))
                    Text(group.rows.count == 1 ? "1 step" : "\(group.rows.count) steps")
                        .font(.system(size: alpha ? 15 : 11)).foregroundStyle(.secondary)
                    if alpha { Image(systemName: expanded ? "chevron.down" : "chevron.right").font(.system(size: 12)) }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("Session activity group")
            if expanded {
                VStack(spacing: 0) {
                ForEach(Array(group.rows.enumerated()), id: \.element.id) { index, row in
                    if alpha && index > 0 { Rectangle().fill(AlphaTheme.blue.opacity(0.16)).frame(height: 0.5).padding(.leading, 48) }
                    let line = ActivityGroup.line(for: row)
                    Button {
                        let open = !expansion.isOpened(row)
                        update { $0.setOpened(row, open) }
                    } label: {
                        HStack(spacing: 6) {
                            if alpha { Image(systemName: icon(row)).font(.system(size: 17)).frame(width: 24, height: 24).foregroundStyle(.secondary) }
                            Text(line.title).font(.system(size: alpha ? 15 : 11, weight: .semibold, design: alpha ? .default : .monospaced))
                            Text(line.target).font(.system(size: alpha ? 15 : 11, design: alpha ? .default : .monospaced))
                                .foregroundStyle(.secondary).lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .frame(minHeight: alpha ? 44 : 0)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("Session activity line")
                    if expansion.isOpened(row) {
                        SessionEventBubble(row: row, agentName: agentName, accent: accent)
                    }
                }
                }
                .padding(.horizontal, alpha ? 12 : 0)
                .padding(.leading, alpha ? 0 : 16)
                .background(alpha ? AlphaTheme.field : Color.clear, in: RoundedRectangle(cornerRadius: 16))
            }
        }
        .padding(.horizontal, alpha ? 0 : 10).padding(.vertical, alpha ? 0 : 7)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(alpha ? Color.clear : Color(.tertiarySystemGroupedBackground).opacity(0.6), in: RoundedRectangle(cornerRadius: 8))
    }
}

/// Whether the end of the open chat is on screen. A reference, so updating
/// it as rows scroll in and out re-renders nothing; it is only read when
/// new session events arrive.
final class ChatScrollPosition {
    var atBottom = true
}
