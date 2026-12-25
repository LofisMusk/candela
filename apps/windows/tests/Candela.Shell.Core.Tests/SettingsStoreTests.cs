using Candela.Shell;

namespace Candela.Shell.Tests;

public sealed class SettingsStoreTests : IDisposable
{
    private readonly string folder = Path.Combine(Path.GetTempPath(), "candela-tests-" + Guid.NewGuid().ToString("N"));

    public void Dispose()
    {
        if (Directory.Exists(folder))
        {
            Directory.Delete(folder, recursive: true);
        }
    }

    [Fact]
    public void MissingFileIsEmpty()
    {
        var settings = new SettingsStore(Path.Combine(folder, "settings.json")).Load();
        Assert.Null(settings.Server);
        Assert.Null(settings.ServerUrl);
        Assert.Null(settings.MainWindow);
    }

    [Fact]
    public void KeepsServerAndWindow()
    {
        var store = new SettingsStore(Path.Combine(folder, "Candela", "settings.json"));
        var saved = new ShellSettings
        {
            Server = "https://example.com/candela/",
            MainWindow = new WindowFrame(10, -20, 1440, 900, Maximized: true),
        };
        store.Save(saved);
        var loaded = store.Load();
        Assert.Equal(saved, loaded);
        Assert.Equal("https://example.com/candela/", loaded.ServerUrl?.AbsoluteUri);
        Assert.False(File.Exists(store.Path + ".tmp"));

        store.Save(loaded with { MainWindow = null });
        Assert.Null(store.Load().MainWindow);
        Assert.Equal(saved.Server, store.Load().Server);
    }

    [Fact]
    public void BrokenFileIsEmpty()
    {
        Directory.CreateDirectory(folder);
        var path = Path.Combine(folder, "settings.json");
        File.WriteAllText(path, "{ not json");
        Assert.Equal(new ShellSettings(), new SettingsStore(path).Load());
    }

    [Fact]
    public void ServerThatNoLongerParsesIsNone()
    {
        Directory.CreateDirectory(folder);
        var path = Path.Combine(folder, "settings.json");
        File.WriteAllText(path, """{ "server": "http://not-local.example/" }""");
        Assert.Null(new SettingsStore(path).Load().ServerUrl);
    }
}
