using Candela.Shell;

namespace Candela.Shell.Tests;

public class BridgeTests
{
    private static readonly Uri Server = ServerAddress.Parse("candelatrade.online")!;
    private static readonly Uri Prefixed = ServerAddress.Parse("example.com/candela")!;

    [Theory]
    [InlineData("/", "https://candelatrade.online/")]
    [InlineData("/?layout=abc", "https://candelatrade.online/?layout=abc")]
    [InlineData("/chart?symbol=AAPL#x", "https://candelatrade.online/chart?symbol=AAPL#x")]
    public void OpensPagesOfTheServer(string path, string expected)
    {
        Assert.Equal(expected, Bridge.Page(path, Server)?.AbsoluteUri);
    }

    [Fact]
    public void TakesPathsRelativeToTheServersBase()
    {
        Assert.Equal("https://example.com/candela/?layout=abc", Bridge.Page("/?layout=abc", Prefixed)?.AbsoluteUri);
        Assert.Equal("https://example.com/candela/", Bridge.Page("/", Prefixed)?.AbsoluteUri);
    }

    [Fact]
    public void NoPathIsTheStartPage()
    {
        Assert.Equal(Server, Bridge.Page(null, Server));
    }

    [Theory]
    [InlineData("")]
    [InlineData("layout")]
    [InlineData("//evil.example/")]
    [InlineData("/https://evil.example/")]
    [InlineData("/javascript:alert(1)")]
    [InlineData("/data:text/html,hi")]
    [InlineData(@"/\\evil.example/")]
    [InlineData("https://candelatrade.online/")]
    public void RefusesPathsOffTheServer(string path)
    {
        Assert.Null(Bridge.Page(path, Server));
    }

    [Fact]
    public void RefusesLongPaths()
    {
        Assert.NotNull(Bridge.Page("/?" + new string('a', Bridge.MaxPathLength - 3), Server));
        Assert.Null(Bridge.Page("/?" + new string('a', Bridge.MaxPathLength - 2), Server));
    }

    [Fact]
    public void ReadsOpenWindow()
    {
        var request = Bridge.Read("https://candelatrade.online/?layout=a",
            """{"v":1,"type":"openWindow","path":"/?layout=b"}""", Server);
        Assert.Equal(new OpenWindow(new Uri("https://candelatrade.online/?layout=b")), request);

        var noPath = Bridge.Read("https://candelatrade.online/", """{"v":1,"type":"openWindow"}""", Server);
        Assert.Equal(new OpenWindow(Server), noPath);
    }

    [Theory]
    [InlineData("newWindow", ShellKey.NewWindow)]
    [InlineData("closeWindow", ShellKey.CloseWindow)]
    [InlineData("fullScreen", ShellKey.FullScreen)]
    public void ReadsKeys(string name, ShellKey key)
    {
        var request = Bridge.Read("https://candelatrade.online/", $$"""{"v":1,"type":"key","name":"{{name}}"}""", Server);
        Assert.Equal(new Shortcut(key), request);
    }

    [Theory]
    // Another origin.
    [InlineData("https://evil.example/", """{"v":1,"type":"openWindow","path":"/"}""")]
    [InlineData("http://candelatrade.online/", """{"v":1,"type":"openWindow","path":"/"}""")]
    [InlineData("https://candelatrade.online:8443/", """{"v":1,"type":"openWindow","path":"/"}""")]
    [InlineData("about:blank", """{"v":1,"type":"openWindow","path":"/"}""")]
    [InlineData(null, """{"v":1,"type":"openWindow","path":"/"}""")]
    // Another version, or no version.
    [InlineData("https://candelatrade.online/", """{"v":2,"type":"openWindow","path":"/"}""")]
    [InlineData("https://candelatrade.online/", """{"v":"1","type":"openWindow","path":"/"}""")]
    [InlineData("https://candelatrade.online/", """{"v":1.5,"type":"openWindow","path":"/"}""")]
    [InlineData("https://candelatrade.online/", """{"type":"openWindow","path":"/"}""")]
    // Not a request the shell knows.
    [InlineData("https://candelatrade.online/", """{"v":1,"type":"quit"}""")]
    [InlineData("https://candelatrade.online/", """{"v":1,"type":"key","name":"reload"}""")]
    [InlineData("https://candelatrade.online/", """{"v":1,"type":"key"}""")]
    [InlineData("https://candelatrade.online/", """{"v":1}""")]
    [InlineData("https://candelatrade.online/", """{"v":1,"type":"openWindow","path":"//evil.example/"}""")]
    [InlineData("https://candelatrade.online/", "\"openWindow\"")]
    [InlineData("https://candelatrade.online/", "[1]")]
    [InlineData("https://candelatrade.online/", "{")]
    [InlineData("https://candelatrade.online/", "")]
    [InlineData("https://candelatrade.online/", null)]
    public void IgnoresTheRest(string? source, string? json)
    {
        Assert.Null(Bridge.Read(source, json, Server));
    }

    [Fact]
    public void ScriptDefinesTheShellOnlyInTheTopFrame()
    {
        Assert.Contains("window !== window.top", Bridge.Script);
        Assert.Contains("platform: \"windows\"", Bridge.Script);
        Assert.Contains("version: 1", Bridge.Script);
        Assert.Contains("Object.freeze", Bridge.Script);
    }
}
