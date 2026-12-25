import Foundation
import Testing
@testable import CandelaKit

struct LogoCacheTests {
    @Test func keepsPicturesForTheirMaxAge() throws {
        let server = "test-\(UUID().uuidString)"
        let cache = try #require(LogoDiskCache(server: server))
        defer { try? FileManager.default.removeItem(at: cache.folder) }
        #expect(cache.read("BINANCE:BTCUSDT") == nil)
        let bytes = Data([1, 2, 3, 4, 5])
        cache.write("BINANCE:BTCUSDT", data: bytes, maxAge: 3600)
        let fresh = try #require(cache.read("BINANCE:BTCUSDT"))
        #expect(fresh.data == bytes)
        #expect(fresh.fresh)
        cache.write("NASDAQ:AAPL", data: bytes, maxAge: -1)
        #expect(cache.read("NASDAQ:AAPL")?.fresh == false)
        cache.remove("BINANCE:BTCUSDT")
        #expect(cache.read("BINANCE:BTCUSDT") == nil)
        #expect(LogoDiskCache(server: "other")?.folder != cache.folder)
    }
}
