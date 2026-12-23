import SwiftUI
import UIKit

/// The suite's colours, as Proton Read and the Android client resolve them.
/// Violet marks actions. Copper marks a warning or a highlight.
enum Palette {
    private static func dynamic(_ dark: UInt32, _ light: UInt32) -> Color {
        Color(UIColor { $0.userInterfaceStyle == .light ? UIColor(hex: light) : UIColor(hex: dark) })
    }
    static let page = dynamic(0x100E17, 0xFAF9FC)
    static let card = dynamic(0x1E1A29, 0xF3F0F9)
    static let track = dynamic(0x3A324B, 0xE0D9EE)
    static let ink = dynamic(0xF4F2FA, 0x1B1340)
    static let muted = dynamic(0xAAA4BD, 0x5F5873)
    static let accent = Color(UIColor(hex: 0x6D4AFF))
    static let accentInk = dynamic(0xA395FF, 0x5636DB)
    static let accentDim = dynamic(0x412C9B, 0xE4DCFF)
    static let copper = dynamic(0xD69B77, 0xA35F37)
    static let danger = dynamic(0xE5858B, 0xB4233C)
}

extension UIColor {
    convenience init(hex: UInt32) {
        self.init(red: CGFloat((hex >> 16) & 0xFF) / 255, green: CGFloat((hex >> 8) & 0xFF) / 255,
                  blue: CGFloat(hex & 0xFF) / 255, alpha: 1)
    }
}

/// Inter, scaled with Dynamic Type.
extension Font {
    static func inter(_ size: CGFloat, semibold: Bool = false, relativeTo style: Font.TextStyle = .body) -> Font {
        .custom(semibold ? "Inter-SemiBold" : "Inter-Regular", size: size, relativeTo: style)
    }
    static func display(_ size: CGFloat, relativeTo style: Font.TextStyle = .largeTitle) -> Font {
        .custom("InterDisplay-Bold", size: size, relativeTo: style)
    }
}

struct PillButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var enabled
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.inter(15, semibold: true, relativeTo: .headline))
            .padding(.horizontal, 20).frame(minHeight: 48)
            .foregroundStyle(.white)
            .background(Palette.accent, in: Capsule())
            .opacity(enabled ? (configuration.isPressed ? 0.8 : 1) : 0.45)
    }
}

extension ButtonStyle where Self == PillButtonStyle {
    static var pill: PillButtonStyle { PillButtonStyle() }
}

/// The app's mark: three bars, each narrower than the one before.
struct Mark: View {
    var body: some View {
        VStack(spacing: 6) {
            Capsule().fill(.white).frame(width: 34, height: 7)
            Capsule().fill(.white.opacity(0.8)).frame(width: 23, height: 7)
            Capsule().fill(Color(UIColor(hex: 0xF2C9AA))).frame(width: 10, height: 7)
        }
        .frame(width: 64, height: 64)
        .background(Palette.accent, in: RoundedRectangle(cornerRadius: 16))
        .accessibilityHidden(true)
    }
}

struct Note: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text).font(.inter(14)).foregroundStyle(Palette.muted).fixedSize(horizontal: false, vertical: true)
    }
}

struct Problem: View {
    let text: String?
    var body: some View {
        if let text { Text(text).font(.inter(14)).foregroundStyle(Palette.danger) }
    }
}

/// A centred column that scrolls when the keyboard or large text needs room.
struct CenteredPage<Content: View>: View {
    @ViewBuilder let content: Content
    var body: some View {
        GeometryReader { space in
            ScrollView {
                VStack(spacing: 16) { content }
                    .padding(24)
                    .frame(maxWidth: 420)
                    .frame(maxWidth: .infinity, minHeight: space.size.height)
            }
            .scrollBounceBehavior(.basedOnSize)
        }
    }
}
