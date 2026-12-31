import XCTest
@testable import Shop

final class PriceTests: XCTestCase {
    func testPrice() {
        XCTAssertEqual(10, low() + high())
        XCTAssertEqual(1, first([1]))
        XCTAssertEqual("a", first(["a"]))
        XCTAssertEqual([2], doubled([1]))
    }
}
