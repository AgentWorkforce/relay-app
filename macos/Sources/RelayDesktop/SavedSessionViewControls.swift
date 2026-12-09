import SwiftUI
import RelayDesktopCore

struct SavedSessionViewControls: View {
    @Environment(AppModel.self) private var model
    @State private var saving = false
    private var base: SessionViewConfiguration {
        SessionViewConfiguration(search: "", grouping: .thread, sort: LocalSessionSort(), columns: SessionColumnLayout(), showHidden: false)
    }
    private var changed: Bool { model.currentSavedSessionView == nil && model.sessionViewConfiguration != base }

    var body: some View {
        if changed || saving {
            HStack(spacing: 8) {
                Button("Reset") {
                    if let view = model.savedSessionViews.defaultView { model.applySessionView(view) }
                    else {
                        model.sessionSearch = ""; model.sessionGrouping = .thread; model.sessionSort = LocalSessionSort()
                        model.sessionColumns = SessionColumnLayout(); model.showHiddenSessions = false
                    }
                }.buttonStyle(.plain).underline().foregroundStyle(CloudTheme.secondary)
                Button("Save view") { model.showsSessionSearch = false; saving = true }
                    .buttonStyle(SessionDisplayButtonStyle(height: 28))
                    .popover(isPresented: $saving) { SaveSessionViewForm { saving = false }.environment(model) }
            }.zoomFont(size: 13, weight: .regular).fixedSize()
        }
    }
}

struct SaveSessionViewForm: View {
    @Environment(AppModel.self) private var model
    let close: () -> Void
    @State private var name = ""
    @State private var makeDefault = false
    @FocusState private var nameFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Save current view").zoomFont(.headline)
            Text("Keep this search, grouping, sort order, columns, and hidden-session display.")
                .zoomFont(.caption).foregroundStyle(CloudTheme.secondary).fixedSize(horizontal: false, vertical: true)
            TextField("View name", text: $name).textFieldStyle(.roundedBorder)
                .accessibilityLabel("View name").focused($nameFocused).onSubmit(save)
            if !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !model.savedSessionViews.canSave(name: name) {
                Text("A view with this name already exists.").zoomFont(.caption).foregroundStyle(CloudTheme.warning)
            }
            Toggle("Make default", isOn: $makeDefault).toggleStyle(.checkbox)
                .help("Open this view when the app starts")
            HStack {
                Button("Cancel", action: close).keyboardShortcut(.cancelAction)
                Spacer()
                Button("Save", action: save).keyboardShortcut(.defaultAction)
                    .buttonStyle(AgentRelayPrimaryButtonStyle(height: 32))
                    .disabled(!model.savedSessionViews.canSave(name: name))
            }
        }.zoomPadding(20).zoomFrame(width: 340).onAppear { nameFocused = true }
    }
    private func save() {
        guard model.savedSessionViews.save(name: name, configuration: model.sessionViewConfiguration, makeDefault: makeDefault) != nil else { return }
        close()
    }
}
