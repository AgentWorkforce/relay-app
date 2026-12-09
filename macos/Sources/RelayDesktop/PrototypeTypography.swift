import CoreText
import SwiftUI

/// Inter is bundled under the SIL Open Font License and registered only for
/// this process. The prototype uses Inter Variable with -0.15 point tracking.
enum PrototypeTypography {
    private static let register: Void = {
        let resources = Bundle.main.url(forResource: "RelayDesktop_RelayDesktop", withExtension: "bundle")
            .flatMap { Bundle(url: $0) } ?? .module
        if let url = resources.url(forResource: "Inter-Variable", withExtension: "ttf") {
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }()

    static func font(size: CGFloat, weight: Font.Weight? = nil, design: Font.Design? = nil) -> Font {
        guard design != .monospaced else { return .system(size: size, weight: weight, design: design) }
        _ = register
        // Select the variable font's actual axis rather than asking SwiftUI
        // to synthesize a weight over its default named instance.
        let value: CGFloat = switch weight {
        case .ultraLight: 200
        case .thin, .light: 300
        case .medium, .semibold, .bold, .heavy, .black: 500
        default: 400
        }
        let descriptor = CTFontDescriptorCreateWithAttributes([
            kCTFontNameAttribute: "Inter-Regular",
            kCTFontVariationAttribute: [2003265652: value, 1869640570: min(32, max(14, size))]
        ] as CFDictionary)
        return Font(CTFontCreateWithFontDescriptor(descriptor, size, nil))
    }
}
