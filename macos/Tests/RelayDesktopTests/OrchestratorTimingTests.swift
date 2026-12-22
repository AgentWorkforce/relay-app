import RelayDesktopCore
import XCTest

final class OrchestratorTimingTests: XCTestCase {
    func testDurationsReadLikeTheDesign() {
        XCTAssertEqual(OrchestratorTiming.duration(0), "0s")
        XCTAssertEqual(OrchestratorTiming.duration(4.9), "4s")
        XCTAssertEqual(OrchestratorTiming.duration(65), "1m 05s")
        XCTAssertEqual(OrchestratorTiming.duration(3_725), "1h 02m")
        XCTAssertEqual(OrchestratorTiming.duration(-3), "0s")
        XCTAssertEqual(OrchestratorTiming.duration(.nan), "0s")
        XCTAssertEqual(OrchestratorTiming.workedFor(12), "Worked for 12s")
    }
}
