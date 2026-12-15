import SwiftUI

/// An allowlist of four scalars. Never retain a URL, error, credential or event.
struct SessionEventsDiagnostic: Equatable {
    let workspaceID: UUID?
    let sessionID: UUID?
    let httpStatus: Int?
    let decodedCount: Int

    init(workspaceID: String?, sessionID: String, httpStatus: Int? = nil, decodedCount: Int = 0) {
        self.workspaceID = workspaceID.flatMap(UUID.init(uuidString:))
        self.sessionID = UUID(uuidString: sessionID)
        self.httpStatus = httpStatus.flatMap { (100...599).contains($0) ? $0 : nil }
        self.decodedCount = max(0, decodedCount)
    }
    var text: String {
        "Workspace: \(workspaceID?.uuidString.lowercased() ?? "Unavailable")\n"
        + "Session: \(sessionID?.uuidString.lowercased() ?? "Unavailable")\n"
        + "HTTP: \(httpStatus.map(String.init) ?? "Not received")\n"
        + "Decoded events: \(decodedCount)"
    }
}

struct SessionEventsDiagnosticView: View {
    @Environment(\.dismiss) private var dismiss
    let diagnostic: SessionEventsDiagnostic
    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 20) {
                Text(verbatim: diagnostic.text).font(.system(.footnote, design: .monospaced))
                    .textSelection(.enabled).accessibilityIdentifier("Session events diagnostic values")
                Button("Copy diagnostics", systemImage: "doc.on.doc") {
                    UIPasteboard.general.string = diagnostic.text
                }.frame(minHeight: 44)
                Spacer()
            }.padding(20).frame(maxWidth: .infinity, alignment: .leading)
                .background(RelaySurface.grouped)
                .navigationTitle("Session diagnostics").navigationBarTitleDisplayMode(.inline)
                .toolbar { Button("Done") { dismiss() } }
        }
    }
}
