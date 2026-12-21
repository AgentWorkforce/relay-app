import XCTest
@testable import RelayDesktopCore

final class MessagePickTests: XCTestCase {
    private func agent(_ name: String, address: String?, title: String, host: String?, where place: RosterWhere,
                       liveness: Liveness = .live, kind: String = "agent") -> RosterAgent {
        RosterAgent(address: address, description: title, host: host, isSelf: place == .thisComputer, kind: kind,
                    liveness: liveness, name: name, status: "active", where: place)
    }

    private var roster: [RosterAgent] {
        [agent("web", address: "web@desk", title: "Fix the login", host: "desk", where: .thisComputer),
         agent("api", address: nil, title: "Docs", host: nil, where: .cloud, liveness: .offline),
         agent("web", address: "web@laptop", title: "Landing page", host: "laptop", where: .otherDesktop),
         agent("ada", address: "ada@x", title: "", host: nil, where: .otherDesktop, kind: "human")]
    }

    func testOptionsListRunningAgentsFirstAndNameTheirPlace() {
        let options = MessagePick.options(roster, query: "")
        XCTAssertEqual(options.map(\.endpoint), ["web@desk", "web@laptop", "@api"])
        XCTAssertEqual(options.map(\.place), ["desk", "laptop", "Cloud"])
        XCTAssertEqual(options.map(\.shared), [true, true, false])
        XCTAssertTrue(options[2].offline)
    }

    func testAQueryMatchesNameSessionOrPlaceWithoutTheAt() {
        XCTAssertEqual(MessagePick.options(roster, query: "@WEB").count, 2)
        XCTAssertEqual(MessagePick.options(roster, query: "login").map(\.endpoint), ["web@desk"])
        XCTAssertEqual(MessagePick.options(roster, query: "laptop").map(\.endpoint), ["web@laptop"])
        XCTAssertTrue(MessagePick.options(roster, query: "ada").isEmpty, "people are not listed")
    }

    func testEndpointsNameTheirAgent() {
        XCTAssertEqual(MessagePick.name("@bot"), "bot")
        XCTAssertEqual(MessagePick.name("bot@box"), "bot")
        XCTAssertEqual(MessagePick.option("@API", roster: roster)?.endpoint, "@api")
        XCTAssertEqual(MessagePick.option("web@laptop", roster: roster)?.title, "Landing page")
        XCTAssertEqual(MessagePickCopy.arrives("Fix the login", place: "desk"), "Arrives in “Fix the login” on desk")
        XCTAssertEqual(MessagePickCopy.noMatch("zed"), "No agent on the relay matches “zed”.")
    }
}
