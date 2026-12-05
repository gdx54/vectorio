import AppKit
import SwiftUI

@main
struct VectorioApp: App {
    @NSApplicationDelegateAdaptor(VectorioDelegate.self) private var delegate

    var body: some Scene {
        Window("Vectorio", id: "vectorio") {
            MainWindowView(model: delegate.model)
        }
        .defaultLaunchBehavior(.presented)
        .defaultSize(width: 1440, height: 900)
        .windowToolbarStyle(.unified)
        .commands { VectorioCommands(model: delegate.model) }

        Settings {
            VectorioSettingsView(model: delegate.model)
        }
    }
}

@MainActor
final class VectorioDelegate: NSObject, NSApplicationDelegate {
    let model = AppModel()

    func application(_ application: NSApplication, open urls: [URL]) { model.receive(urls) }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        model.requestTermination()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }
}

/// Intercepta el cierre y deja los demás mensajes en el delegado de SwiftUI.
struct WindowConnection: NSViewRepresentable {
    let model: AppModel
    func makeNSView(context: Context) -> ConnectionView { ConnectionView(model: model) }
    func updateNSView(_ view: ConnectionView, context: Context) {}
}

@MainActor
final class ConnectionView: NSView {
    private let model: AppModel
    private var relay: WindowRelay?
    init(model: AppModel) {
        self.model = model
        super.init(frame: .zero)
    }

    required init?(coder: NSCoder) { nil }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard let window else { return }
        let relay = WindowRelay(model: model, original: window.delegate)
        self.relay = relay
        window.delegate = relay
        model.window = window
        Task { @MainActor in model.drain() }
    }
}

@MainActor
final class WindowRelay: NSObject, NSWindowDelegate {
    private let model: AppModel
    nonisolated(unsafe) private weak var original: (any NSWindowDelegate)?
    private var allowsClose = false

    init(model: AppModel, original: (any NSWindowDelegate)?) {
        self.model = model
        self.original = original
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if allowsClose { return original?.windowShouldClose?(sender) ?? true }
        model.closeWindow { [weak self, weak sender] in
            guard let self, let sender else { return }
            allowsClose = true
            sender.performClose(nil)
            allowsClose = false
        }
        return false
    }

    override nonisolated func responds(to aSelector: Selector!) -> Bool {
        super.responds(to: aSelector) || original?.responds(to: aSelector) == true
    }

    override nonisolated func forwardingTarget(for aSelector: Selector!) -> Any? {
        if original?.responds(to: aSelector) == true { return original }
        return super.forwardingTarget(for: aSelector)
    }
}
