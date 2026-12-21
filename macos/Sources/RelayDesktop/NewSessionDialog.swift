import AppKit
import SwiftUI
import RelayDesktopCore

/// The title bar's "+ New session" (desktop design Part A §2): on every page
/// but the Orchestrator, where you ask in the chat instead.
struct NewSessionButton: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Button { model.showsNewSession = true } label: {
            Label(NewSessionCopy.button, systemImage: "plus").zoomFont(size: 13)
        }
        .buttonStyle(CloudControlStyle(flat: true, height: 28, horizontalPadding: 10))
        .keyboardShortcut("n", modifiers: .command)
        .help(NewSessionCopy.button)
    }
}

/// Starts an agent on a prompt (desktop design Part A §6.2): it opens in a
/// new Terminal window in the project's folder, with the prompt as its first
/// message.
struct NewSessionDialog: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var prompt = ""
    @State private var tool: NewSessionTool = .claude
    @State private var directory: String?
    @State private var error: String?
    @State private var starting = false
    @FocusState private var focused: Bool

    private var projects: [String] {
        NewSessionStart.projects(model.localSessionRows.map { ($0.directory, $0.updatedAt) })
    }
    private var start: NewSessionStart? {
        directory.flatMap { NewSessionStart(tool: tool, directory: $0, prompt: prompt) }
    }
    static var machine: String { Host.current().localizedName ?? NewSessionCopy.thisMachine }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(NewSessionCopy.title).zoomFont(size: 14, weight: .medium)
                Spacer(minLength: 0)
                Button { dismiss() } label: { Image(systemName: "xmark").zoomFrame(width: 24, height: 24) }
                    .buttonStyle(.plain).foregroundStyle(CloudTheme.secondary)
                    .accessibilityLabel(NewSessionCopy.close)
                    .keyboardShortcut(.cancelAction)
            }
            .zoomPadding(.leading, 20).zoomPadding(.trailing, 12).zoomPadding(.top, 14).zoomPadding(.bottom, 10)
            Divider().hidden().overlay(CloudTheme.border)
            TextEditor(text: $prompt)
                .zoomFont(size: 14)
                .scrollContentBackground(.hidden)
                .focused($focused)
                .zoomFrame(minHeight: 140)
                .overlay(alignment: .topLeading) {
                    if prompt.isEmpty {
                        Text(NewSessionCopy.placeholder).zoomFont(size: 14)
                            .foregroundStyle(CloudTheme.placeholder).allowsHitTesting(false)
                            .zoomPadding(.leading, 5)
                    }
                }
                .zoomPadding(.horizontal, 20).zoomPadding(.vertical, 16)
                .accessibilityLabel(NewSessionCopy.placeholder)
            if let error {
                Text(error).zoomFont(size: 12).foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .zoomPadding(.horizontal, 20).zoomPadding(.bottom, 6)
            }
            HStack(spacing: 10) {
                Menu {
                    Text(Self.machine)
                } label: { compact(Self.machine) }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .help("Agents start in a new Terminal window on this Mac")
                Menu {
                    ForEach(NewSessionTool.allCases) { option in
                        Button(option.label) { tool = option }
                    }
                } label: { compact(tool.label) }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                Menu {
                    ForEach(projects, id: \.self) { folder in
                        Button(NewSessionStart.projectName(folder)) { directory = folder }.help(folder)
                    }
                    if !projects.isEmpty { Divider() }
                    Button(NewSessionCopy.chooseFolder) { chooseFolder() }
                } label: { compact(directory.map(NewSessionStart.projectName) ?? NewSessionCopy.noProject) }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .help(directory ?? NewSessionCopy.noProject)
                Spacer(minLength: 0)
                Text(NewSessionCopy.hint).zoomFont(size: 12).foregroundStyle(CloudTheme.placeholder)
                Button { Task { await run() } } label: {
                    Image(systemName: "arrow.up").zoomFont(size: 16, weight: .semibold)
                        .zoomFrame(width: 32, height: 32)
                        .foregroundStyle(start == nil ? CloudTheme.placeholder : .white)
                        .background(RoundedRectangle(cornerRadius: 8)
                            .fill(start == nil ? CloudTheme.muted : CloudTheme.settingsAction))
                }
                .buttonStyle(.plain)
                .disabled(start == nil || starting)
                .keyboardShortcut(.return, modifiers: .command)
                .accessibilityLabel(NewSessionCopy.start)
            }
            .zoomPadding(.horizontal, 12).zoomPadding(.top, 10).zoomPadding(.bottom, 12)
        }
        .zoomFrame(width: 520)
        .onAppear {
            focused = true
            if directory == nil { directory = projects.first }
        }
    }

    private func compact(_ title: String) -> some View {
        HStack(spacing: 4) {
            Text(title).lineLimit(1)
            Image(systemName: "chevron.down").zoomFont(size: 9, weight: .semibold)
        }
        .zoomFont(size: 12)
        .zoomPadding(.leading, 8).zoomPadding(.trailing, 6)
        .zoomFrame(height: 26)
        .background(RoundedRectangle(cornerRadius: 6).fill(CloudTheme.muted))
        .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(CloudTheme.border))
    }

    private func chooseFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Choose"
        if panel.runModal() == .OK, let url = panel.url { directory = url.path }
    }

    @MainActor private func run() async {
        guard let start, !starting else { return }
        starting = true
        defer { starting = false }
        error = await SessionOpenButton.openInTerminal(start.shellLine)
        if error == nil {
            model.newSessionNotice = NewSessionCopy.started(start.tool, machine: Self.machine)
            dismiss()
        }
    }
}
