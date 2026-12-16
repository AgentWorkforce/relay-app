import Foundation

struct SkipWorkspaceReply: Equatable {
    struct Proposal: Identifiable, Equatable {
        let id: String
        let agent: RelayAgent
        let message: String
    }
    let text: String
    var links: [URL] = []
    var proposals: [Proposal] = []
    var owner = ""

    init(text: String) { self.text = text }

    init(response: JSONObject, roster: [RelayAgent], workspace: String, owner: String) {
        self.owner = owner
        text = AlphaSkip.visibleReply(response["message"] as? String ?? "")
        for ref in (response["references"] as? [JSONObject] ?? []).prefix(6) {
            guard let id = ref["sessionId"] as? String, !id.isEmpty, id != ".", id != "..",
                  let source = ref["source"] as? String, !source.isEmpty,
                  let encoded = id.addingPercentEncoding(withAllowedCharacters: .alphanumerics),
                  var url = URLComponents(string: RelaySite.current.origin) else { continue }
            url.percentEncodedPath = "/cloud/dashboard/sessions/" + encoded
            url.queryItems = [URLQueryItem(name: "source", value: source), URLQueryItem(name: "workspace", value: workspace)]
            if let link = url.url, !links.contains(link) { links.append(link) }
        }
        for action in (response["actions"] as? [JSONObject] ?? []).prefix(20) {
            guard action["type"] as? String == "send_message",
                  let id = action["id"] as? String, UUID(uuidString: id) != nil,
                  !proposals.contains(where: { $0.id == id }),
                  let target = action["agentId"] as? String,
                  let agent = roster.first(where: { $0.id == target && !$0.isHuman && $0.isListed }),
                  let message = action["message"] as? String, !message.isEmpty, message.utf16.count <= 8000 else { continue }
            proposals.append(Proposal(id: id, agent: agent, message: message))
        }
    }
}
