import AppKit
import UniformTypeIdentifiers
import WebKit

/// One window with the web app. Pages of the server stay in it; links elsewhere
/// open in the default browser; `window.open` on the server opens another window
/// of the app. Downloads (screenshots, exports) ask where to save.
@MainActor
final class BrowserWindowController: NSWindowController, NSWindowDelegate, WKNavigationDelegate, WKUIDelegate,
    WKDownloadDelegate
{
    let server: URL
    let webView: WKWebView
    var onClose: ((BrowserWindowController) -> Void)?

    private let failure = FailureView()
    private var titleObservation: NSKeyValueObservation?

    /// `load` nil: WebKit loads it (a window that `window.open` asked for).
    init(server: URL, configuration: WKWebViewConfiguration, load: URL?, first: Bool) {
        self.server = server
        webView = WKWebView(frame: .zero, configuration: configuration)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1440, height: 900),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable],
                              backing: .buffered, defer: false)
        window.title = "Candela"
        window.minSize = NSSize(width: 800, height: 560)
        window.tabbingMode = .disallowed
        window.titlebarSeparatorStyle = .line
        window.isReleasedWhenClosed = false
        super.init(window: window)

        webView.navigationDelegate = self
        webView.uiDelegate = self
        webView.allowsBackForwardNavigationGestures = false
        webView.allowsMagnification = false
        #if DEBUG
        webView.isInspectable = true
        #endif
        webView.underPageBackgroundColor = .windowBackgroundColor

        let root = NSView()
        webView.translatesAutoresizingMaskIntoConstraints = false
        failure.translatesAutoresizingMaskIntoConstraints = false
        failure.isHidden = true
        failure.onRetry = { [weak self] in self?.retry() }
        root.addSubview(webView)
        root.addSubview(failure)
        NSLayoutConstraint.activate([
            webView.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            webView.topAnchor.constraint(equalTo: root.topAnchor),
            webView.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            failure.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            failure.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            failure.topAnchor.constraint(equalTo: root.topAnchor),
            failure.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
        window.contentView = root
        window.delegate = self
        window.center()
        if first { window.setFrameAutosaveName("Candela main window") }

        titleObservation = webView.observe(\.title, options: [.new]) { [weak self] view, _ in
            MainActor.assumeIsolated {
                let title = view.title ?? ""
                self?.window?.title = title.isEmpty ? "Candela" : title
            }
        }
        if let load { webView.load(URLRequest(url: load)) }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    func windowWillClose(_ notification: Notification) {
        titleObservation = nil
        webView.stopLoading()
        onClose?(self)
    }

    // MARK: menu actions

    @objc func reloadPage(_ sender: Any?) {
        if failure.isHidden { webView.reload() } else { retry() }
    }

    @objc func zoomIn(_ sender: Any?) { setZoom(webView.pageZoom + 0.1) }
    @objc func zoomOut(_ sender: Any?) { setZoom(webView.pageZoom - 0.1) }
    @objc func actualSize(_ sender: Any?) { setZoom(1) }

    private func setZoom(_ zoom: CGFloat) {
        webView.pageZoom = min(max((zoom * 10).rounded() / 10, 0.5), 2)
    }

    private func retry() {
        failure.isHidden = true
        if webView.url == nil { webView.load(URLRequest(url: server)) } else { webView.reload() }
    }

    // MARK: navigation

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 preferences: WKWebpagePreferences) async -> (WKNavigationActionPolicy, WKWebpagePreferences) {
        if action.shouldPerformDownload { return (.download, preferences) }
        guard let url = action.request.url else { return (.cancel, preferences) }
        switch url.scheme?.lowercased() {
        case "about", "blob", "data":
            return (.allow, preferences)
        default:
            break
        }
        if ServerAddress.sameOrigin(url, server) { return (.allow, preferences) }
        // Another site: the default browser, never inside the app (mailto: too).
        if action.targetFrame?.isMainFrame ?? true { NSWorkspace.shared.open(url) }
        return (.cancel, preferences)
    }

    func webView(_ webView: WKWebView, decidePolicyFor response: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        if !response.canShowMIMEType { return .download }
        if let http = response.response as? HTTPURLResponse,
           (http.value(forHTTPHeaderField: "Content-Disposition") ?? "").lowercased().hasPrefix("attachment") {
            return .download
        }
        return .allow
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
        failure.isHidden = true
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
        show(error)
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
        show(error)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        webView.reload()
    }

    private func show(_ error: any Error) {
        let error = error as NSError
        // A navigation replaced by another, or one we turned into a download.
        if error.domain == NSURLErrorDomain, error.code == NSURLErrorCancelled { return }
        if error.domain == "WebKitErrorDomain", error.code == 102 { return }
        failure.show(server: ServerAddress.display(server), reason: error.localizedDescription)
    }

    // MARK: windows, panels

    func webView(_ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
                 for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        guard let url = action.request.url else { return nil }
        guard ServerAddress.sameOrigin(url, server),
              let app = NSApp.delegate as? AppDelegate,
              let controller = app.openWindow(at: url, configuration: configuration)
        else {
            if url.scheme == "https" || url.scheme == "http" || url.scheme == "mailto" { NSWorkspace.shared.open(url) }
            return nil
        }
        return controller.webView
    }

    func webViewDidClose(_ webView: WKWebView) {
        window?.close()
    }

    func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters,
                 initiatedByFrame frame: WKFrameInfo) async -> [URL]? {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = parameters.allowsMultipleSelection
        panel.canChooseDirectories = parameters.allowsDirectories
        panel.canChooseFiles = true
        guard let window else { return nil }
        let response = await panel.beginSheetModal(for: window)
        return response == .OK ? panel.urls : nil
    }

    func webView(_ webView: WKWebView, runJavaScriptAlertPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo) async {
        _ = await ask(message, buttons: ["OK"])
    }

    func webView(_ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
                 initiatedByFrame frame: WKFrameInfo) async -> Bool {
        await ask(message, buttons: ["OK", "Cancel"]) == .alertFirstButtonReturn
    }

    func webView(_ webView: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?,
                 initiatedByFrame frame: WKFrameInfo) async -> String? {
        let field = NSTextField(string: defaultText ?? "")
        field.frame = NSRect(x: 0, y: 0, width: 280, height: 24)
        let answer = await ask(prompt, buttons: ["OK", "Cancel"], accessory: field)
        return answer == .alertFirstButtonReturn ? field.stringValue : nil
    }

    private func ask(_ text: String, buttons: [String], accessory: NSView? = nil) async -> NSApplication.ModalResponse {
        let alert = NSAlert()
        alert.messageText = text
        for button in buttons { alert.addButton(withTitle: button) }
        alert.accessoryView = accessory
        guard let window else { return .cancel }
        return await alert.beginSheetModal(for: window)
    }

    // MARK: downloads

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse,
                  suggestedFilename: String) async -> URL? {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = suggestedFilename
        panel.canCreateDirectories = true
        guard let window, await panel.beginSheetModal(for: window) == .OK, let url = panel.url else { return nil }
        // WebKit refuses to write over a file; the panel already asked whether to.
        try? FileManager.default.removeItem(at: url)
        return url
    }

    func download(_ download: WKDownload, didFailWithError error: any Error, resumeData: Data?) {
        let alert = NSAlert(error: error)
        if let window { alert.beginSheetModal(for: window) }
    }
}

/// Shown over the web view when the server cannot be reached.
@MainActor
final class FailureView: NSView {
    var onRetry: (() -> Void)?

    private let title = NSTextField(labelWithString: "")
    private let detail = NSTextField(wrappingLabelWithString: "")

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
        title.font = .systemFont(ofSize: 17, weight: .semibold)
        detail.textColor = .secondaryLabelColor
        detail.alignment = .center
        detail.preferredMaxLayoutWidth = 420
        let retry = NSButton(title: "Try Again", target: self, action: #selector(retryPressed))
        retry.keyEquivalent = "\r"
        let change = NSButton(title: "Change Server…", target: nil, action: #selector(AppDelegate.changeServer(_:)))
        let buttons = NSStackView(views: [change, retry])
        let stack = NSStackView(views: [title, detail, buttons])
        stack.orientation = .vertical
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.widthAnchor.constraint(lessThanOrEqualToConstant: 440),
        ])
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    func show(server: String, reason: String) {
        title.stringValue = "Can't reach \(server)"
        detail.stringValue = reason
        isHidden = false
    }

    @objc private func retryPressed() {
        onRetry?()
    }

    override func updateLayer() {
        layer?.backgroundColor = NSColor.windowBackgroundColor.cgColor
    }
}
