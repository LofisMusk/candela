import AppKit

/// Asks for the server on the first start and from Candela → Change Server….
/// It checks `/healthz` before it gives the address back.
@MainActor
final class ConnectWindowController: NSWindowController, NSWindowDelegate, NSTextFieldDelegate {
    /// The server, or nil when cancelled.
    var onDone: ((URL?) -> Void)?

    private let field = NSTextField()
    private let status = NSTextField(wrappingLabelWithString: "")
    private let connectButton = NSButton(title: "Connect", target: nil, action: nil)
    private let spinner = NSProgressIndicator()
    private var probing: Task<Void, Never>?
    private var finished = false

    init(current: URL?, canCancel: Bool) {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 200),
                              styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.title = "Candela Server"
        window.isReleasedWhenClosed = false
        super.init(window: window)
        window.delegate = self

        let heading = NSTextField(labelWithString: "Which Candela server do you use?")
        heading.font = .systemFont(ofSize: 15, weight: .semibold)
        field.stringValue = current.map(ServerAddress.display) ?? ServerAddress.defaultServer
        field.placeholderString = ServerAddress.defaultServer
        field.delegate = self
        let hint = NSTextField(wrappingLabelWithString: "For example candelatrade.online, or http://localhost:8080 for a server on this Mac.")
        hint.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        hint.textColor = .secondaryLabelColor
        status.font = .systemFont(ofSize: NSFont.smallSystemFontSize)
        status.textColor = .systemRed
        status.isHidden = true
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false

        connectButton.target = self
        connectButton.action = #selector(connect)
        connectButton.keyEquivalent = "\r"
        let cancel = NSButton(title: canCancel ? "Cancel" : "Quit", target: self, action: #selector(cancelPressed))
        cancel.keyEquivalent = "\u{1b}"
        let buttons = NSStackView(views: [spinner, NSView(), cancel, connectButton])
        buttons.distribution = .fill

        let stack = NSStackView(views: [heading, field, hint, status, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 20, bottom: 20, right: 20)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let root = NSView()
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            stack.topAnchor.constraint(equalTo: root.topAnchor),
            stack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            field.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40),
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40),
            status.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40),
            hint.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -40),
        ])
        window.contentView = root
        window.center()
        window.initialFirstResponder = field
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    @objc private func connect() {
        guard let server = ServerAddress.parse(field.stringValue) else {
            fail("Enter an https:// address, or http:// for this Mac (localhost).")
            return
        }
        status.isHidden = true
        connectButton.isEnabled = false
        spinner.startAnimation(nil)
        probing?.cancel()
        probing = Task { [weak self] in
            let result = await ServerAddress.probe(server)
            guard let self, !Task.isCancelled else { return }
            self.spinner.stopAnimation(nil)
            self.connectButton.isEnabled = true
            switch result {
            case .ok:
                self.finish(server)
            case .notCandela:
                self.fail("\(ServerAddress.display(server)) answered, but it is not a Candela server.")
            case let .unreachable(reason):
                self.fail("Can't reach \(ServerAddress.display(server)): \(reason)")
            }
        }
    }

    @objc private func cancelPressed() {
        window?.close()
    }

    private func fail(_ message: String) {
        status.stringValue = message
        status.isHidden = false
        fitWindow()
    }

    private func finish(_ server: URL?) {
        guard !finished else { return }
        finished = true
        probing?.cancel()
        onDone?(server)
        if server != nil { window?.close() }
    }

    func windowWillClose(_ notification: Notification) {
        finish(nil)
    }

    func controlTextDidChange(_ obj: Notification) {
        guard !status.isHidden else { return }
        status.isHidden = true
        fitWindow()
    }

    /// Grows or shrinks the window to its content, keeping its top edge.
    private func fitWindow() {
        guard let window, let content = window.contentView else { return }
        content.layoutSubtreeIfNeeded()
        let size = NSSize(width: content.frame.width, height: content.fittingSize.height)
        var frame = window.frameRect(forContentRect: NSRect(origin: .zero, size: size))
        frame.origin = NSPoint(x: window.frame.minX, y: window.frame.maxY - frame.height)
        window.setFrame(frame, display: true, animate: false)
    }
}
