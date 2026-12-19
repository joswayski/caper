import CoreText
import Foundation
#if os(iOS)
import UIKit
#else
import AppKit
#endif

public enum CaperFontLoader {
    private static let names = [
        "Figtree-Regular",
        "Figtree-Medium",
        "Figtree-Bold",
        "Figtree-Black",
        "Nunito-Bold",
        "Nunito-ExtraBold",
        "PaperMono-Regular",
        "PaperMono-Medium",
        "PaperMono-Bold",
    ]
    private static var registered = false

    public static func register() {
        guard !registered else { return }
        registered = true
        for name in names {
            guard let url = Bundle.main.url(forResource: name, withExtension: "ttf", subdirectory: "Fonts")
                ?? Bundle.main.url(forResource: name, withExtension: "ttf") else { continue }
            CTFontManagerRegisterFontsForURL(url as CFURL, .process, nil)
        }
    }

    /// Paper Mono, Caper's face for code, invite links and diagnostics, or
    /// the system monospace face when the bundled one is missing.
    public static func mono(_ size: CGFloat, weight: PlatformComposerFont.Weight = .regular) -> PlatformComposerFont {
        #if os(macOS)
        register()
        #endif
        return PlatformComposerFont(name: monoName(weight), size: size) ?? .monospacedSystemFont(ofSize: size, weight: weight)
    }

    static func monoName(_ weight: PlatformComposerFont.Weight) -> String {
        switch weight {
        case .bold, .heavy, .semibold, .black: "PaperMono-Bold"
        case .medium: "PaperMono-Medium"
        default: "PaperMono-Regular"
        }
    }
}
