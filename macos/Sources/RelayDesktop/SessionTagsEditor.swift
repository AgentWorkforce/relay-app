import SwiftUI
import RelayDesktopCore

struct SessionTagsEditor: View {
    @Environment(AppModel.self) private var model
    let source: String
    let sessionID: String
    @State private var draft = ""
    @State private var busy = true
    @State private var loaded = false
    @State private var error: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("Local tags").foregroundStyle(CloudTheme.secondary)
            TextField("Comma-separated tags", text: $draft)
                .onSubmit { save(draft) }
                .disabled(busy || !loaded)
            HStack {
                if loaded {
                    Button("Save tags") { save(draft) }
                    Button("Clear tags") { save("") }
                } else if !busy {
                    Button("Retry") { Task { await update(nil) } }
                }
            }.disabled(busy)
            if let error { Text(error).foregroundStyle(CloudTheme.warning) }
        }
        .task { await update(nil) }
    }

    private func save(_ value: String) {
        guard !busy, loaded else { return }
        busy = true
        Task { await update(value.components(separatedBy: ",")) }
    }

    private func update(_ tags: [String]?) async {
        busy = true
        defer { busy = false }
        do {
            let answer = try await model.client.sessionsTags(SessionTagsParams(sessionId: sessionID, source: source, tags: tags))
            draft = answer.tags.joined(separator: ", ")
            loaded = true
            error = nil
        } catch {
            self.error = loaded ? "Couldn’t save tags. Use up to 32 tags of 64 characters each." : "Couldn’t load tags."
        }
    }
}
