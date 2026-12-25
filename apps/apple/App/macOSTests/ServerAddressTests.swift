import Foundation
import Testing

struct ServerAddressTests {
    @Test(arguments: [
        ("candelatrade.online", "https://candelatrade.online/"),
        ("  CandelaTrade.Online/ ", "https://candelatrade.online/"),
        ("https://candelatrade.online/healthz", "https://candelatrade.online/"),
        ("https://candelatrade.online/api/v1/", "https://candelatrade.online/"),
        ("example.com:8443/candela", "https://example.com:8443/candela/"),
        ("localhost:8080", "http://localhost:8080/"),
        ("127.0.0.1:8080/healthz", "http://127.0.0.1:8080/"),
        ("http://app.localhost:3000", "http://app.localhost:3000/"),
        ("https://localhost:8443", "https://localhost:8443/"),
        ("https://candelatrade.online/?x=1#y", "https://candelatrade.online/"),
    ])
    func readsWhatPeopleType(_ typed: String, _ expected: String) {
        #expect(ServerAddress.parse(typed)?.absoluteString == expected)
    }

    @Test(arguments: [
        "", "   ", "http://candelatrade.online", "ftp://candelatrade.online",
        "https://user:pw@candelatrade.online", "candela trade.online", "https://",
    ])
    func refusesTheRest(_ typed: String) {
        #expect(ServerAddress.parse(typed) == nil)
    }

    @Test func showsTheHostAndComparesOrigins() throws {
        let server = try #require(ServerAddress.parse("candelatrade.online"))
        #expect(ServerAddress.display(server) == "candelatrade.online")
        let local = try #require(ServerAddress.parse("localhost:8080"))
        #expect(ServerAddress.display(local) == "http://localhost:8080")

        #expect(ServerAddress.sameOrigin(URL(string: "https://candelatrade.online/settings"), server))
        #expect(ServerAddress.sameOrigin(URL(string: "https://CANDELATRADE.online:443/"), server))
        #expect(!ServerAddress.sameOrigin(URL(string: "http://candelatrade.online/"), server))
        #expect(!ServerAddress.sameOrigin(URL(string: "https://candelatrade.online:8443/"), server))
        #expect(!ServerAddress.sameOrigin(URL(string: "https://evil.candelatrade.online/"), server))
        #expect(!ServerAddress.sameOrigin(URL(string: "https://api.elbstream.com/logos"), server))
        #expect(!ServerAddress.sameOrigin(nil, server))
    }
}
