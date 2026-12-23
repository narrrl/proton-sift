import SwiftUI

@main
struct ProtonSiftApp: App {
    @State private var model = SiftModel()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            ZStack {
                Palette.page.ignoresSafeArea()
                RootView(model: model)
                // iOS photographs the app for the switcher as it goes inactive.
                if phase != .active {
                    Palette.page.ignoresSafeArea()
                    Mark()
                }
            }
            .font(.inter(15))
            .foregroundStyle(Palette.ink)
            .tint(Palette.accentInk)
            .task { model.start() }
            .onChange(of: phase) { _, now in
                switch now {
                case .background: model.left()
                case .active: model.returned()
                default: break
                }
            }
        }
    }
}

private struct RootView: View {
    let model: SiftModel

    var body: some View {
        switch model.screen {
        case .starting:
            CenteredPage {
                if model.problem == nil { ProgressView() } else {
                    Problem(text: model.problem)
                    Button("Try again") { model.start() }.buttonStyle(.pill)
                }
            }
        case .signIn(let step): SignInView(model: model, step: step)
        case .locked: LockedView(model: model)
        case .open: MainView(model: model)
        }
    }
}

private struct LockedView: View {
    let model: SiftModel

    var body: some View {
        CenteredPage {
            Mark()
            Text("Sift is locked").font(.display(26))
            Note("Your index is encrypted, and its key is not in memory.")
            Problem(text: model.problem)
            Button { model.unlock() } label: { Text("Unlock").frame(maxWidth: .infinity) }
                .buttonStyle(.pill)
            Button("Sign out") { model.signOut() }
        }
        .disabled(model.busy)
    }
}
