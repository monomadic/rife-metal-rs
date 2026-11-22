// swift-tools-version: 6.2
import PackageDescription
let package = Package(name: "RifeNative", platforms: [.macOS(.v14)],
    products: [.library(name: "RifeNative", type: .dynamic, targets: ["NativeRife"])],
    dependencies: [.package(path: "../../native/.build-deps/rife-metal")],
    targets: [.target(name: "RifeVideoCore"), .target(name: "NativeRife", dependencies: ["RifeVideoCore", .product(name: "RifeMetal", package: "rife-metal")])],
    swiftLanguageModes: [.v5])
