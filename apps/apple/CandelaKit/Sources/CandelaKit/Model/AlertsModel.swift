import Foundation
import Observation
import CandelaCore

/// The user's alerts and what fired, kept current by the server's notices.
@MainActor
@Observable
public final class AlertsModel {
    public private(set) var alerts: [AlertInfo] = []
    public private(set) var log: [AlertFired] = []
    public private(set) var moreLog = false
    public var error: String?
    /// The newest alerts that fired while the app was open (for a banner).
    public private(set) var fired: [AlertFired] = []

    @ObservationIgnored private var core: CandelaCore?
    @ObservationIgnored private var live: Task<Void, Never>?
    @ObservationIgnored private var nextBefore: Int64?

    func attach(_ core: CandelaCore) {
        guard self.core !== core else { return }
        reset()
        self.core = core
        let stream = core.watchAlerts()
        live = Task { [weak self] in
            await self?.reload()
            while let notice = await stream.next() {
                guard let self, !Task.isCancelled else { return }
                switch notice {
                case .reload:
                    await self.reload()
                case let .fired(fired):
                    self.log.insert(fired, at: 0)
                    self.fired.append(fired)
                    if self.fired.count > 3 { self.fired.removeFirst() }
                case let .changed(alert):
                    self.upsert(alert)
                case let .deleted(id):
                    self.alerts.removeAll { $0.id == id }
                case let .error(message):
                    self.error = message
                }
            }
        }
    }

    func reset() {
        live?.cancel()
        live = nil
        core = nil
        alerts = []
        log = []
        fired = []
    }

    /// Reads the alerts and the first page of the log again.
    public func reload() async {
        guard let core else { return }
        do {
            alerts = try await core.alerts().sorted { $0.createdAt > $1.createdAt }
            let page = try await core.alertLog(before: nil, limit: 50)
            log = page.fired
            nextBefore = page.nextBefore
            moreLog = page.nextBefore != nil
            error = nil
        } catch {
            self.error = errorText(error)
        }
    }

    public func loadOlderLog() async {
        guard let core, let before = nextBefore else { return }
        do {
            let page = try await core.alertLog(before: before, limit: 50)
            log += page.fired
            nextBefore = page.nextBefore
            moreLog = page.nextBefore != nil
        } catch {
            self.error = errorText(error)
        }
    }

    public func create(_ alert: NewPriceAlert) async throws {
        guard let core else { return }
        upsert(try await core.createPriceAlert(alert: alert))
    }

    public func update(_ id: String, _ edit: AlertEdit) async throws {
        guard let core else { return }
        upsert(try await core.updateAlert(id: id, edit: edit))
    }

    public func togglePause(_ alert: AlertInfo) async {
        guard let core else { return }
        do {
            upsert(alert.status == .active
                   ? try await core.pauseAlert(id: alert.id)
                   : try await core.resumeAlert(id: alert.id))
        } catch {
            self.error = errorText(error)
        }
    }

    public func delete(_ alert: AlertInfo) async {
        guard let core else { return }
        do {
            try await core.deleteAlert(id: alert.id)
            alerts.removeAll { $0.id == alert.id }
        } catch {
            self.error = errorText(error)
        }
    }

    public func dismissFired() {
        fired = []
    }

    /// The alert's name, else a description of its condition.
    public static func title(_ alert: AlertInfo) -> String {
        alert.name.isEmpty ? "\(Format.ticker(alert.symbol)) \(describe(alert.rule))" : alert.name
    }

    /// The condition in words.
    public static func describe(_ rule: AlertRule) -> String {
        let v = { (x: Double) in Format.price(x, decimals: Format.decimalsFor(x)) }
        switch rule {
        case let .crossing(value): return String(localized: "Crossing \(v(value))")
        case let .crossingUp(value): return String(localized: "Crossing up \(v(value))")
        case let .crossingDown(value): return String(localized: "Crossing down \(v(value))")
        case let .greaterThan(value): return String(localized: "Greater than \(v(value))")
        case let .lessThan(value): return String(localized: "Less than \(v(value))")
        case let .enteringChannel(lower, upper): return String(localized: "Entering \(v(lower))–\(v(upper))")
        case let .exitingChannel(lower, upper): return String(localized: "Exiting \(v(lower))–\(v(upper))")
        case let .movingUp(percent, bars): return String(localized: "Moving up \(Format.plain(percent, decimals: 2))% in \(bars) bars")
        case let .movingDown(percent, bars): return String(localized: "Moving down \(Format.plain(percent, decimals: 2))% in \(bars) bars")
        case .script: return String(localized: "Script condition")
        case .other: return String(localized: "Other condition")
        }
    }

    private func upsert(_ alert: AlertInfo) {
        if let i = alerts.firstIndex(where: { $0.id == alert.id }) {
            alerts[i] = alert
        } else {
            alerts.insert(alert, at: 0)
        }
    }
}
