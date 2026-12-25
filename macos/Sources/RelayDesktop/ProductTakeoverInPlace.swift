import Foundation

/// A takeover after an in-place replace: a build copied over another
/// product's app (Finder's Replace, `ditto`) leaves no bundle of that product
/// to find, but launchd keeps its core's registration and restarts it from
/// the same path, now this build. Such a core is recognised by where it
/// runs from and by who signed that place: a job under the core label of
/// another Agent Relay product (`isAgentRelayProduct`) whose program is
/// inside this app's own bundle, and only while that bundle is signed as
/// this product (`System.verifyProduct`), checked again right before any
/// product is acted on (`replaceOthers`). Stopping it only stops this
/// build's own code under the wrong label; this build's own core is never
/// stopped, and its data is never moved aside (`carryData`). After a product
/// is replaced, its relay-socket pointer and core socket, and the Claude
/// Code and Codex hooks that call its helper, are retired: clients and hooks
/// would otherwise keep reaching a core that is gone, or this build under
/// the other product's paths.
extension ProductTakeover {
    // MARK: Detection

    /// Other products whose core launchd runs from this app's bundle, with
    /// the labels found: an in-place replace of that product by this build.
    func inPlaceProducts() -> [String: [String]] {
        let list = system.launchctl(["list"])
        guard list.success else { return [:] }
        var found: [String: [String]] = [:]
        var ownBundleSigned: Bool?
        for line in list.output.split(separator: "\n") {
            guard let label = line.split(separator: "\t").last.map({ $0.trimmingCharacters(in: .whitespaces) }),
                  let id = Self.product(ofCoreLabel: label), isOther(id), Self.isAgentRelayProduct(id) else { continue }
            let job = system.launchctl(["print", "gui/\(getuid())/\(label)"])
            guard job.success, let program = Self.jobProgram(job.output), isInsideOwnBundle(program) else { continue }
            // Only this product's own signed code counts as running in that
            // product's place; an unsigned or re-signed copy proves nothing.
            if ownBundleSigned == nil {
                ownBundleSigned = system.verifyProduct(bundleURL, bundleIdentifier)
                if ownBundleSigned == false {
                    Self.logger.notice("not taking over in place: this app is not signed as \(bundleIdentifier, privacy: .public)")
                }
            }
            guard ownBundleSigned == true else { return [:] }
            Self.logger.notice("found the core of \(id, privacy: .public) running this app's bundle (\(label, privacy: .public), \(program, privacy: .public)): it was replaced in place")
            found[id, default: []].append(label)
        }
        return found
    }

    /// The product whose core a launchd label is (`labels(of:)`).
    static func product(ofCoreLabel label: String) -> String? {
        for suffix in [".core.local", ".core.session", ".core"] where label.hasSuffix(suffix) {
            let id = String(label.dropLast(suffix.count))
            return isProductID(id) ? id : nil
        }
        return nil
    }

    /// Whether an id is one of Agent Relay's own products: Agent Relay, or
    /// a variant under its bundle id (`com.agentrelay.desktop.<name>`), never
    /// a development build. Only such a product is taken over in place.
    static func isAgentRelayProduct(_ id: String) -> Bool {
        let production = AppInfo.productionBundleIdentifier
        if id == production { return true }
        guard id.hasPrefix(production + "."), isProductID(id) else { return false }
        return id != production + ".dev" && !id.hasSuffix(".dev")
    }

    /// The program a `launchctl print` job runs, or its property list when
    /// it names none.
    static func jobProgram(_ output: String) -> String? {
        var path: String?
        for line in output.split(separator: "\n") {
            let text = line.trimmingCharacters(in: .whitespaces)
            if text.hasPrefix("program = ") { return String(text.dropFirst("program = ".count)) }
            if path == nil, text.hasPrefix("path = ") { path = String(text.dropFirst("path = ".count)) }
        }
        return path
    }

    func isInsideOwnBundle(_ path: String) -> Bool {
        let own = [bundleURL.standardizedFileURL.path, canonicalPath(bundleURL)].map { $0 + "/" }
        let program = URL(fileURLWithPath: path)
        let candidates = [program.standardizedFileURL.path, program.standardizedFileURL.resolvingSymlinksInPath().path]
        return candidates.contains { candidate in own.contains { candidate.hasPrefix($0) } }
    }

    // MARK: Data replaced in place

    /// Products replaced in place whose carry is still to finish: only Agent
    /// Relay's own products, as in a fresh detection (`inPlaceProducts`),
    /// whatever an earlier launch recorded. Like any takeover, a resumed carry
    /// also needs this app signed as itself (`replaceOthers`).
    func pendingInPlace() -> Set<String> {
        Set(((system.readDefaults(bundleIdentifier)?[Self.inPlacePendingKey] as? [String]) ?? [])
            .filter { Self.isProductID($0) && isOther($0) && Self.isAgentRelayProduct($0) })
    }

    func setPendingInPlace(_ ids: [String]) {
        var ours = system.readDefaults(bundleIdentifier) ?? [:]
        if ids.isEmpty {
            guard ours[Self.inPlacePendingKey] != nil else { return }
            ours.removeValue(forKey: Self.inPlacePendingKey)
        } else {
            ours[Self.inPlacePendingKey] = ids.sorted()
        }
        system.writeDefaults(ours, bundleIdentifier)
    }

    // MARK: Pointers

    /// The relay-socket pointer a product's core writes in
    /// `~/.agentworkforce/desktop`, as agent-relay-node names it: none for a
    /// development build or an id it would hash.
    static func relaySocketPointerName(of id: String) -> String? {
        if id == AppInfo.productionBundleIdentifier { return "relay-socket" }
        let prefix = AppInfo.productionBundleIdentifier + "."
        guard id.hasPrefix(prefix) else { return nil }
        let rest = String(id.dropFirst(prefix.count))
        guard rest != "dev", !rest.hasSuffix(".dev"), rest.count <= 40,
              rest.range(of: "^[a-z0-9-]+$", options: .regularExpression) != nil else { return nil }
        return "relay-socket.\(rest)"
    }

    private var pointerDirectory: URL {
        homeDirectory.appendingPathComponent(".agentworkforce/desktop", isDirectory: true)
    }

    /// Removes a replaced product's relay-socket pointer and its core's
    /// socket. They are retired, not pointed at this build: a client never
    /// falls back from one build's pointer to another's, so pointing them
    /// here would send that product's clients to a different product.
    /// This build writes its own pointer when its core starts.
    func retireSockets(of id: String) {
        var files: [URL] = [pointerDirectory.appendingPathComponent(AppInfo.coreSocketName(bundleIdentifier: id))]
        if let name = Self.relaySocketPointerName(of: id) {
            files.insert(pointerDirectory.appendingPathComponent(name), at: 0)
        }
        for file in files where FileManager.default.fileExists(atPath: file.path) {
            do {
                try system.removeItem(file)
                Self.logger.notice("retired \(file.lastPathComponent, privacy: .public) of \(id, privacy: .public)")
            } catch {
                Self.logger.error("could not retire \(file.lastPathComponent, privacy: .public): \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    // MARK: Hooks

    /// The hook files a replaced product writes entries into.
    var hookFiles: [URL] {
        [homeDirectory.appendingPathComponent(".claude/settings.json"),
         homeDirectory.appendingPathComponent(".codex/hooks.json")]
    }

    /// Takes a replaced product's hooks out of the Claude Code and Codex hook
    /// files: every turn would otherwise run a helper that is gone, or this
    /// build's helper as that product. This build adds its own when it signs
    /// in. Other entries, other products' hooks and hooks whose helper is in
    /// none of the product's `bundles` stay as they are.
    func retireHooks(of id: String, bundles: [URL]) {
        let paths = Set(bundles.flatMap { [$0.standardizedFileURL.path, canonicalPath($0)] })
        guard !paths.isEmpty else { return }
        for file in hookFiles {
            guard let data = try? Data(contentsOf: file),
                  let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let (kept, removed) = Self.removingHooks(of: id, from: root, support: supportDirectory, bundles: paths),
                  removed > 0,
                  let text = try? JSONSerialization.data(withJSONObject: kept, options: [.prettyPrinted, .sortedKeys]) else {
                continue
            }
            do {
                try (text + Data("\n".utf8)).write(to: file, options: .atomic)
                Self.logger.notice("removed \(removed) hook(s) of \(id, privacy: .public) from \(file.path, privacy: .public)")
            } catch {
                Self.logger.error("could not remove the hooks of \(id, privacy: .public) from \(file.path, privacy: .public): \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// The hook file without the hooks of the product with `id`, and how
    /// many were taken out; nil when its shape is unknown.
    static func removingHooks(of id: String, from root: [String: Any], support: URL,
                              bundles: Set<String>) -> ([String: Any], Int)? {
        guard let events = root["hooks"] as? [String: Any] else { return (root, 0) }
        var removed = 0
        var keptEvents: [String: Any] = [:]
        for (event, value) in events {
            guard let groups = value as? [[String: Any]] else {
                keptEvents[event] = value
                continue
            }
            var keptGroups: [[String: Any]] = []
            for group in groups {
                guard let hooks = group["hooks"] as? [[String: Any]] else {
                    keptGroups.append(group)
                    continue
                }
                let kept = hooks.filter { !isHook(of: id, $0, support: support, bundles: bundles) }
                removed += hooks.count - kept.count
                if kept.isEmpty, !hooks.isEmpty { continue }
                var copy = group
                copy["hooks"] = kept
                keptGroups.append(copy)
            }
            if !keptGroups.isEmpty || groups.isEmpty { keptEvents[event] = keptGroups }
        }
        var result = root
        if keptEvents.isEmpty { result.removeValue(forKey: "hooks") } else { result["hooks"] = keptEvents }
        return (result, removed)
    }

    /// The hook commands Agent Relay's helper installs.
    static let hookCommands: Set<String> = [
        "claude-attestation-hook", "claude-session-hook", "codex-stop-hook", "copilot-hook",
        "cursor-guide-hook", "cursor-hook", "devin-hook", "teammate-context-hook"
    ]

    /// Whether a hook runs an Agent Relay helper as the product with `id`:
    /// an Agent Relay helper (`Agent Relay … Helper`) inside an Agent Relay
    /// app (`Agent Relay….app`), running one of its hook commands
    /// (`hookCommands`), for that build, from one of the `bundles` that
    /// product was found at (standardized paths). Another app's helper never
    /// matches, even one with the same name, nor a copy of Agent Relay kept
    /// elsewhere. Agent Relay's own hooks run its own
    /// helper (`Agent Relay Helper`) and name no build; a profile build's
    /// name it with `--profile` or its socket in its data directory; Agent
    /// Relay Dev's say `--dev`.
    static func isHook(of id: String, _ hook: [String: Any], support: URL, bundles: Set<String>) -> Bool {
        guard let words = hookWords(hook), let program = words.first else { return false }
        let parts = program.components(separatedBy: ".app/Contents/Helpers/")
        guard parts.count == 2,
              URL(fileURLWithPath: parts[0]).lastPathComponent.hasPrefix("Agent Relay"),
              parts[1].hasPrefix("Agent Relay"), parts[1].hasSuffix(" Helper"), !parts[1].contains("/"),
              let command = words.dropFirst().first, hookCommands.contains(command),
              bundles.contains(URL(fileURLWithPath: parts[0] + ".app").standardizedFileURL.path) else { return false }
        let rest = Array(words.dropFirst())
        let profile = rest.enumerated().compactMap { index, word -> String? in
            if word.hasPrefix("--profile=") { return String(word.dropFirst("--profile=".count)) }
            return word == "--profile" && index + 1 < rest.count ? rest[index + 1] : nil
        }.first
        let socket = rest.firstIndex(of: "--socket").flatMap { $0 + 1 < rest.count ? rest[$0 + 1] : nil }
        if rest.contains("--dev") { return false }
        if id == AppInfo.productionBundleIdentifier {
            return parts[1] == "Agent Relay Helper" && profile == nil && socket == nil
        }
        let prefix = AppInfo.productionBundleIdentifier + "."
        if let profile, id.hasPrefix(prefix), String(id.dropFirst(prefix.count)) == profile { return true }
        guard let socket else { return false }
        return socket.hasPrefix(support.appendingPathComponent(id, isDirectory: true).path + "/")
    }

    /// A hook's program and words: the one-line command, split on spaces
    /// outside quotes, or the exec form's `command` and `args`.
    static func hookWords(_ hook: [String: Any]) -> [String]? {
        guard let command = hook["command"] as? String else { return nil }
        if let args = hook["args"] as? [String] { return [command] + args }
        var words: [String] = []
        var word = ""
        var quote: Character?
        var inWord = false
        for character in command {
            if let open = quote {
                if character == open { quote = nil } else { word.append(character) }
            } else if character == "'" || character == "\"" {
                quote = character
                inWord = true
            } else if character == " " {
                if inWord { words.append(word) }
                word = ""
                inWord = false
            } else {
                word.append(character)
                inWord = true
            }
        }
        if inWord { words.append(word) }
        return words.isEmpty ? nil : words
    }
}
