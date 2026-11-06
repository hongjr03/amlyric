import XCTest
import AmlyricChecks

/// The suite itself lives in `AmlyricChecks` (no XCTest dependency) so it can
/// also be run with `amlyric selftest` on machines that only have the
/// CommandLineTools. With full Xcode, `swift test` runs exactly the same cases.
final class CoreChecksTests: XCTestCase {
    func testAllChecks() {
        let failures = Checks.runAll().filter { !$0.passed }
        XCTAssertTrue(
            failures.isEmpty,
            failures.map { "\($0.name): \($0.failure ?? "")" }.joined(separator: "\n"))
    }
}
