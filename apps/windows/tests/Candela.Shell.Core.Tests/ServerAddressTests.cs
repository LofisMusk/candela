using System.Net;
using Candela.Shell;

namespace Candela.Shell.Tests;

// The cases of apps/apple/App/macOSTests/ServerAddressTests.swift, plus Windows-only ones.
public class ServerAddressTests
{
    [Theory]
    [InlineData("candelatrade.online", "https://candelatrade.online/")]
    [InlineData("  CandelaTrade.Online/ ", "https://candelatrade.online/")]
    [InlineData("https://candelatrade.online/healthz", "https://candelatrade.online/")]
    [InlineData("https://candelatrade.online/api/v1/", "https://candelatrade.online/")]
    [InlineData("example.com:8443/candela", "https://example.com:8443/candela/")]
    [InlineData("localhost:8080", "http://localhost:8080/")]
    [InlineData("127.0.0.1:8080/healthz", "http://127.0.0.1:8080/")]
    [InlineData("http://app.localhost:3000", "http://app.localhost:3000/")]
    [InlineData("https://localhost:8443", "https://localhost:8443/")]
    [InlineData("https://candelatrade.online/?x=1#y", "https://candelatrade.online/")]
    [InlineData("HTTPS://candelatrade.online/candela/api/v1", "https://candelatrade.online/candela/")]
    [InlineData("[::1]:8080", "http://[::1]:8080/")]
    public void ReadsWhatPeopleType(string typed, string expected)
    {
        Assert.Equal(expected, ServerAddress.Parse(typed)?.AbsoluteUri);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("http://candelatrade.online")]
    [InlineData("ftp://candelatrade.online")]
    [InlineData("https://user:pw@candelatrade.online")]
    [InlineData("candela trade.online")]
    [InlineData("https://")]
    [InlineData("https://@candelatrade.online")]
    [InlineData(@"https://candelatrade.online\candela")]
    [InlineData("candela\ttrade.online")]
    [InlineData("file:///C:/candela")]
    [InlineData(null)]
    public void RefusesTheRest(string? typed)
    {
        Assert.Null(ServerAddress.Parse(typed));
    }

    [Fact]
    public void ShowsTheHostAndComparesOrigins()
    {
        var server = ServerAddress.Parse("candelatrade.online")!;
        Assert.Equal("candelatrade.online", ServerAddress.Display(server));
        var local = ServerAddress.Parse("localhost:8080")!;
        Assert.Equal("http://localhost:8080", ServerAddress.Display(local));
        Assert.Equal("example.com/candela", ServerAddress.Display(ServerAddress.Parse("example.com/candela")!));

        Assert.True(ServerAddress.SameOrigin("https://candelatrade.online/settings", server));
        Assert.True(ServerAddress.SameOrigin("https://CANDELATRADE.online:443/", server));
        Assert.False(ServerAddress.SameOrigin("http://candelatrade.online/", server));
        Assert.False(ServerAddress.SameOrigin("https://candelatrade.online:8443/", server));
        Assert.False(ServerAddress.SameOrigin("https://evil.candelatrade.online/", server));
        Assert.False(ServerAddress.SameOrigin("https://api.elbstream.com/logos", server));
        Assert.False(ServerAddress.SameOrigin("about:blank", server));
        Assert.False(ServerAddress.SameOrigin("/settings", server));
        Assert.False(ServerAddress.SameOrigin((string?)null, server));
        Assert.False(ServerAddress.SameOrigin((Uri?)null, server));
    }

    [Fact]
    public void AsksHealthzUnderThePath()
    {
        Assert.Equal("https://example.com/candela/healthz",
            ServerAddress.HealthUrl(ServerAddress.Parse("example.com/candela")!).AbsoluteUri);
    }

    [Theory]
    [InlineData("""{"status":"ok"}""", true)]
    [InlineData("""{ "status": "ok", "version": "0.0.1" }""", true)]
    [InlineData("""{"status":"down"}""", false)]
    [InlineData("""{"status":1}""", false)]
    [InlineData("""["ok"]""", false)]
    [InlineData("<html>ok</html>", false)]
    [InlineData("", false)]
    public void ReadsHealthz(string body, bool healthy)
    {
        Assert.Equal(healthy, ServerAddress.IsHealthy(body));
    }

    [Fact]
    public async Task ProbesTheServer()
    {
        var server = ServerAddress.Parse("example.com/candela")!;
        var ok = new FakeHandler(HttpStatusCode.OK, """{"status":"ok"}""");
        Assert.Equal(ProbeResult.Ok, await ServerAddress.ProbeAsync(server, ok));
        Assert.Equal("https://example.com/candela/healthz", ok.Asked?.AbsoluteUri);

        var other = new FakeHandler(HttpStatusCode.OK, "<html></html>");
        Assert.Equal(ProbeResult.NotCandela, await ServerAddress.ProbeAsync(server, other));
        var missing = new FakeHandler(HttpStatusCode.NotFound, """{"status":"ok"}""");
        Assert.Equal(ProbeResult.NotCandela, await ServerAddress.ProbeAsync(server, missing));

        var down = new FakeHandler(new HttpRequestException("No such host is known."));
        var result = await ServerAddress.ProbeAsync(server, down);
        Assert.Equal(ProbeOutcome.Unreachable, result.Outcome);
        Assert.Equal("No such host is known.", result.Reason);
    }

    private sealed class FakeHandler : HttpMessageHandler
    {
        private readonly HttpStatusCode status;
        private readonly string body = "";
        private readonly Exception? error;

        public FakeHandler(HttpStatusCode status, string body)
        {
            this.status = status;
            this.body = body;
        }

        public FakeHandler(Exception error) => this.error = error;

        public Uri? Asked { get; private set; }

        protected override Task<HttpResponseMessage> SendAsync(HttpRequestMessage request, CancellationToken cancellation)
        {
            Asked = request.RequestUri;
            if (error is not null)
            {
                throw error;
            }
            return Task.FromResult(new HttpResponseMessage(status) { Content = new StringContent(body) });
        }
    }
}
