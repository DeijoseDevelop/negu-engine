import XCTest
import Negu
import PortableControl

final class PortableTests: XCTestCase {
    func testImages() throws {
        let image = try Data(contentsOf: XCTUnwrap(Bundle.module.url(forResource: "number", withExtension: "nbc")))
        XCTAssertEqual(try runNumber(image), 42)
        XCTAssertThrowsError(try runNumber(Data(image.prefix(1))))
        let control = try Data(contentsOf: XCTUnwrap(Bundle.module.url(forResource: "control", withExtension: "nbc")))
        let mode = try String(contentsOf: XCTUnwrap(Bundle.module.url(forResource: "variant", withExtension: "txt")), encoding: .utf8)
        let failure = control.withUnsafeBytes { (bytes: UnsafeRawBufferPointer) in
            negu_control(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, mode == "compiler")
        }
        XCTAssertEqual(failure, 0)
    }
}
