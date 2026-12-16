import AppKit
import SwiftUI
import RelayDesktopCore

@MainActor @Observable
final class TasksModel {
    var list = RelayTaskList()
    var error: String?
    var busy = false
    var refreshing = false
    private var generation = 0
    let client: any RelayTasksClient
    init(client: any RelayTasksClient) { self.client = client }
    func refresh() async {
        generation += 1
        let request = generation
        refreshing = true
        defer { if request == generation { refreshing = false } }
        do {
            let result = try await client.list()
            guard request == generation else { return }
            list = result; error = nil
        } catch {
            if request == generation { self.error = error.localizedDescription }
        }
    }
    func perform(_ action: () async throws -> Void) async -> Bool {
        guard !busy else { return false }
        generation += 1; refreshing = false
        busy = true; defer { busy = false }
        do { try await action(); await refresh(); return true }
        catch { let message = error.localizedDescription; await refresh(); self.error = message; return false }
    }
}

struct TasksPage: View {
    @Environment(AppModel.self) private var app
    var body: some View {
        TasksView(client: CoreRelayTasksClient(core: app.client, workspaceID: app.workspaceID ?? ""), roster: app.relay.roster, personID: app.account.person?.id,
                  openSession: { id in
                      if let row = app.localSessionRows.first(where: { $0.id == id || $0.sessionID == id }) {
                          app.page = .sessions; app.selectedLocalSession = row
                      } else if let url = SessionNavigation.cloudURL(siteURL: app.siteURL, sessionId: id, workspaceID: app.workspaceID) {
                          NSWorkspace.shared.open(url)
                      }
                  })
            .id("\(app.siteURL)|\(app.accountID ?? "")|\(app.workspaceID ?? "")")
    }
}

struct TasksView: View {
    @State private var model: TasksModel
    var roster: [RosterAgent]
    var personID: String?
    var openSession: (String) -> Void
    @State private var editing: RelayTask?
    @State private var creating = false
    @State private var spawning: RelayTask?
    init(client: any RelayTasksClient, roster: [RosterAgent] = [], personID: String? = nil, openSession: @escaping (String) -> Void = { _ in }, initialList: RelayTaskList = RelayTaskList()) {
        let model = TasksModel(client: client); model.list = initialList
        _model = State(initialValue: model); self.roster = roster; self.personID = personID; self.openSession = openSession
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Tasks").zoomFont(size: 24, weight: .semibold)
                Spacer()
                if model.refreshing { ProgressView().controlSize(.small) }
                Button("Refresh") { Task { await model.refresh() } }.disabled(model.busy)
                Button("New task", systemImage: "plus") { creating = true; editing = RelayTask(title: "") }
                    .buttonStyle(AgentRelayPrimaryButtonStyle()).disabled(model.busy)
            }
            if let error = model.error {
                Label(error, systemImage: "exclamationmark.triangle").foregroundStyle(.red).textSelection(.enabled)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(model.list.sections, id: \.title) { section in
                        WorkspaceListSectionFrame(first: section.title == "Owned") {
                            HStack {
                                WorkspaceSectionTitle(title: section.title)
                                Spacer()
                                Text("\(section.tasks.count) \(section.tasks.count == 1 ? "task" : "tasks")").zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                            }.zoomPadding(.horizontal, 12).zoomFrame(height: 52)
                        }
                        if section.tasks.isEmpty {
                            Text("No \(section.title.lowercased()) tasks").foregroundStyle(CloudTheme.secondary).zoomPadding(10)
                        }
                        ForEach(section.tasks) { task in row(task) }
                    }
                }
            }
        }
        .zoomPadding(24).background(CloudTheme.background)
        .task {
            while !Task.isCancelled {
                await model.refresh()
                do { try await Task.sleep(for: .seconds(30)) } catch { break }
            }
        }
        .sheet(item: $editing) { task in
            TaskEditor(task: task, creating: creating, roster: roster, personID: personID, model: model)
        }
        .sheet(item: $spawning) { task in TaskSpawnSheet(task: task, model: model) }
    }
    private func row(_ task: RelayTask) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Button { Task { var done = task; done.status = "done"; _ = await model.perform { try await model.client.save(done, creating: false) } } } label: {
                Image(systemName: task.status == "done" ? "checkmark.circle.fill" : "circle")
            }.buttonStyle(.plain).disabled(model.busy || task.status == "done").accessibilityLabel("Complete \(task.title)")
            VStack(alignment: .leading, spacing: 6) {
                Text(task.title).zoomFont(size: 14, weight: .medium)
                HStack {
                    if let due = task.dueDate { Text(due, style: .date) }
                    if task.status != "done" && task.overdue { Label("Overdue", systemImage: "exclamationmark.circle").foregroundStyle(.red) }
                    if task.status != "done" && task.due_today { Text("Due today").foregroundStyle(.orange).padding(.horizontal, 5).padding(.vertical, 2).background(Color.orange.opacity(0.1), in: Capsule()) }
                    if let state = task.spawn_state { Text("Spawn " + state).help("The state of the linked agent launch") }
                    Text(task.status == "todo" ? "To do" : task.status.replacingOccurrences(of: "_", with: " ").capitalized)
                        .padding(.horizontal, 6).padding(.vertical, 3).background(CloudTheme.muted, in: Capsule())
                    Label(task.ownerLabel, systemImage: task.owner_kind == "agent" ? "terminal" : "person")
                        .padding(.horizontal, 6).padding(.vertical, 3).background(CloudTheme.muted, in: Capsule())
                }.zoomFont(.caption).foregroundStyle(CloudTheme.secondary)
                if let result = task.result_summary, !result.isEmpty { Text(result).zoomFont(.callout).textSelection(.enabled) }
                if let url = task.result_url.flatMap(URL.init(string:)), ["https", "http"].contains(url.scheme ?? "") { Link("View result", destination: url) }
                if let session = task.session_id { Button("Open session") { openSession(session) } }
            }
            Spacer()
            Button("Edit") { creating = false; editing = task }.disabled(model.busy)
            if !task.owned && task.status != "done" && task.spawn_id == nil { Button("Spawn agent") { spawning = task }.disabled(model.busy) }
        }
        .zoomPadding(12).frame(maxWidth: .infinity, alignment: .leading)
        .background(task.overdue && task.status != "done" ? Color.red.opacity(0.07) : CloudTheme.card,
                    in: RoundedRectangle(cornerRadius: 8))
    }
}

private struct TaskEditor: View {
    @Environment(\.dismiss) private var dismiss
    @State var task: RelayTask
    let creating: Bool
    let roster: [RosterAgent]
    let personID: String?
    var model: TasksModel
    @State private var hasDueDate = false
    @State private var dueDate = Date()
    @State private var dateOnly = true
    @State private var originalTask: RelayTask?
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text(creating ? "New task" : "Edit task").font(.title2)
            TextField("Title", text: $task.title)
            Text("Notes").font(.caption)
            TextEditor(text: $task.notes).frame(height: 100)
            Toggle("Due date", isOn: $hasDueDate)
            if hasDueDate {
                Toggle("Date only", isOn: $dateOnly)
                if dateOnly { DatePicker("Due", selection: $dueDate, displayedComponents: .date) }
                else { DatePicker("Due", selection: $dueDate, displayedComponents: [.date, .hourAndMinute]) }
            }
            Picker("Owner", selection: Binding(get: {
                if task.owner_kind == "person" { return task.owner_user_id == personID ? "me" : "current" }
                return task.owner_agent_name.map { "agent:" + $0 } ?? ""
            }, set: { value in
                guard value != "current" else { return }
                task.owner_kind = value == "me" ? "person" : value.isEmpty ? nil : "agent"
                task.owner_agent_name = value.hasPrefix("agent:") ? String(value.dropFirst(6)) : nil
                task.owner_agent_id = nil; task.owner_user_id = value == "me" ? personID : nil
            })) {
                Text("Unassigned").tag("")
                if personID != nil { Text("Me").tag("me") }
                if task.owner_kind == "person", task.owner_user_id != personID { Text("Current person owner").tag("current") }
                if let current = task.owner_agent_name, !roster.contains(where: { $0.name == current }) { Text(current).tag("agent:" + current) }
                ForEach(roster.filter { $0.kind == "agent" }, id: \.name) { Text($0.name).tag("agent:" + $0.name) }
            }
            Picker("Status", selection: $task.status) {
                Text("To do").tag("todo")
                Text("In progress").tag("in_progress")
                Text("Done").tag("done")
            }
            if let error = model.error { Text(error).foregroundStyle(.red) }
            HStack {
                Spacer(); Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Save") {
                    var saved = task; saved.title = saved.title.trimmingCharacters(in: .whitespacesAndNewlines)
                    saved.due_at = hasDueDate ? RelayTaskDueDate.string(dueDate, dateOnly: dateOnly) : nil
                    Task { if await model.perform({ try await model.client.save(saved, creating: creating, ownerChanged: !saved.hasSameOwner(as: originalTask ?? task)) }) { dismiss() } }
                }.keyboardShortcut(.defaultAction).disabled(model.busy || task.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }.padding(24).frame(width: 500)
        .onAppear { originalTask = task; hasDueDate = task.due_at != nil; dateOnly = task.due_at?.count == 10 || task.due_at == nil; dueDate = task.dueDate ?? Date() }
    }
}

private struct TaskSpawnSheet: View {
    @Environment(\.dismiss) private var dismiss
    let task: RelayTask
    var model: TasksModel
    @State private var targets: [RelayTaskTarget] = []
    @State private var machine = ""
    @State private var cli = "codex"
    @State private var error: String?
    private var selected: RelayTaskTarget? { targets.first { $0.id == machine } }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Spawn agent").font(.title2)
            Text(task.title)
            Text("The agent will own this task and receive its notes and due date.").foregroundStyle(.secondary)
            Picker("Machine", selection: $machine) { ForEach(targets) { Text($0.name).tag($0.id) } }
            Picker("Harness", selection: $cli) {
                ForEach(selected?.supportedHarnesses ?? [], id: \.self) { Text($0 == "codex" ? "Codex" : "Claude").tag($0) }
            }
            if targets.isEmpty { Text("No allowed machines with Codex or Claude are available.").foregroundStyle(.secondary) }
            if let error = error ?? model.error { Text(error).foregroundStyle(.red) }
            HStack {
                Spacer(); Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
                Button("Spawn agent") {
                    guard let selected else { return }
                    Task { if await model.perform({ try await model.client.spawn(task, target: selected, cli: cli) }) { dismiss() } }
                }.disabled(model.busy || selected?.supportedHarnesses.contains(cli) != true)
            }
        }.padding(24).frame(width: 500)
        .task {
            do { targets = try await model.client.targets().filter { $0.isEligible && !$0.supportedHarnesses.isEmpty }; machine = targets.first?.id ?? ""; cli = selected?.supportedHarnesses.first ?? "codex" }
            catch { self.error = error.localizedDescription }
        }
        .onChange(of: machine) { cli = selected?.supportedHarnesses.first ?? "codex" }
    }
}
