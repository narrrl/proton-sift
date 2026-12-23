import SwiftUI
import WebKit

struct SignInView: View {
    let model: SiftModel
    let step: SignIn
    @State private var username = ""
    @State private var password = ""
    @State private var answer = ""
    @State private var withoutPasscode = false
    private let hasPasscode = KeychainSecretStore.deviceHasPasscode

    private var challenge: URL? {
        guard case .verification(let url) = step, !model.busy else { return nil }
        return URL(string: url)
    }
    private var ready: Bool {
        if model.busy { return false }
        guard step == .done else { return !answer.isEmpty }
        return !username.trimmingCharacters(in: .whitespaces).isEmpty && !password.isEmpty
            && (hasPasscode || withoutPasscode)
    }

    var body: some View {
        CenteredPage {
            Mark()
            Text("Sign in to Proton").font(.display(26))
            switch step {
            case .code:
                Note("Enter the code from your authenticator app.")
                TextField("Code", text: $answer).textContentType(.oneTimeCode).keyboardType(.numberPad).field()
            case .mailboxPassword:
                Note("Your account has a separate mailbox password.")
                SecureField("Mailbox password", text: $answer).field()
            default:
                Note("Sift reads names, sizes and dates. It never downloads your files.")
                TextField("Email or username", text: $username)
                    .textContentType(.username).keyboardType(.emailAddress).field()
                SecureField("Password", text: $password).textContentType(.password).field()
                if !hasPasscode {
                    Text("This device has no passcode. Anyone who picks it up can open Sift and see the names of everything in your Drive. Set a passcode in Settings first.")
                        .font(.inter(14)).foregroundStyle(Palette.danger)
                    Toggle("Continue without a passcode", isOn: $withoutPasscode)
                }
            }
            Problem(text: model.problem)
            Button { send(answer) } label: {
                Text(model.busy ? "Signing in…" : "Continue").frame(maxWidth: .infinity)
            }
            .buttonStyle(.pill).disabled(!ready)
            if step != .done {
                Button("Start again") { model.cancelSignIn() }.disabled(model.busy)
            }
            Note("Unofficial app, not made or endorsed by Proton. Your password is not saved.")
        }
        .onSubmit { if ready { send(answer) } }
        .onChange(of: step) { answer = "" }
        .sheet(isPresented: .init(get: { challenge != nil }, set: { shown in
            if !shown && challenge != nil { model.cancelSignIn() }
        })) {
            if let challenge { Verification(url: challenge, solved: send) { model.cancelSignIn() } }
        }
    }

    private func send(_ response: String) {
        model.signIn(username: username.trimmingCharacters(in: .whitespacesAndNewlines),
                     password: password, answer: response, withoutPasscode: withoutPasscode)
    }
}

private extension View {
    func field() -> some View {
        textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .padding(14)
            .background(Palette.card, in: RoundedRectangle(cornerRadius: 8))
    }
}

/// Proton's page that tells people from programs. Its answer comes back through
/// postMessage. Nothing of it stays on disk.
private struct Verification: View {
    let url: URL
    let solved: (String) -> Void
    let cancel: () -> Void

    var body: some View {
        NavigationStack {
            VerificationPage(url: url, solved: solved)
                .navigationTitle("Verification").navigationBarTitleDisplayMode(.inline)
                .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel", action: cancel) } }
        }
    }
}

private struct VerificationPage: UIViewRepresentable {
    private static let handler = "siftVerification"
    let url: URL
    let solved: (String) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(solved: solved) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        // Forward the page's own messages, and only those, to the app.
        config.userContentController.addUserScript(WKUserScript(source: """
            window.addEventListener('message', e => {
              if (e.origin === location.origin)
                window.webkit.messageHandlers.\(Self.handler).postMessage(JSON.stringify(e.data))
            })
            """, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        config.userContentController.add(context.coordinator, name: Self.handler)
        let web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = context.coordinator
        web.load(URLRequest(url: url))
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {}

    static func dismantleUIView(_ web: WKWebView, coordinator: Coordinator) {
        web.configuration.userContentController.removeScriptMessageHandler(forName: handler)
    }

    @MainActor
    final class Coordinator: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
        private let solved: (String) -> Void
        private var answered = false

        init(solved: @escaping (String) -> Void) { self.solved = solved }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard !answered, let text = message.body as? String, text.count <= 32768,
                  message.frameInfo.isMainFrame,
                  message.webView?.url?.absoluteString.hasPrefix("https://verify.proton.me/") == true,
                  isVerificationMessage(message: text) else { return }
            answered = true
            solved(text)
        }

        // Stay on Proton's own HTTPS pages.
        func webView(_ webView: WKWebView,
                     decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            let url = action.request.url
            let allowed = url?.scheme == "https" && (url?.host?.hasSuffix(".proton.me") ?? false)
            return allowed ? .allow : .cancel
        }
    }
}
