// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "Negu",
    platforms: [.iOS(.v16), .macOS(.v14)],
    products: [.library(name: "Negu", targets: ["Negu"])],
    targets: [
        .binaryTarget(name: "CNegu", path: "Negu.xcframework"),
        .target(name: "Negu", dependencies: ["CNegu"]),
        .target(name: "PortableControl", dependencies: ["CNegu"]),
        .testTarget(name: "NeguTests", dependencies: ["Negu", "PortableControl"],
                    resources: [.process("Fixtures")])
    ]
)
