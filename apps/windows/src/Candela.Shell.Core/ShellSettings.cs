using System.Text.Json;
using System.Text.Json.Serialization;

namespace Candela.Shell;

/// <summary>What the shell keeps between starts: the server and the first window's frame.</summary>
public sealed record ShellSettings
{
    /// <summary>The server as <see cref="ServerAddress.Parse"/> gave it.</summary>
    public string? Server { get; init; }

    public WindowFrame? MainWindow { get; init; }

    /// <summary>The saved server, if it still parses.</summary>
    [JsonIgnore]
    public Uri? ServerUrl => ServerAddress.Parse(Server);
}

/// <summary>A window's place on screen, in physical pixels.</summary>
public sealed record WindowFrame(int X, int Y, int Width, int Height, bool Maximized);

/// <summary>
/// Reads and writes <see cref="ShellSettings"/> as a small JSON file
/// (<c>%LOCALAPPDATA%\Candela\settings.json</c> in the app). A missing or broken file reads
/// as empty settings.
/// </summary>
public sealed class SettingsStore(string path)
{
    private static readonly JsonSerializerOptions Options = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
        WriteIndented = true,
    };

    public string Path { get; } = path;

    public ShellSettings Load()
    {
        try
        {
            return JsonSerializer.Deserialize<ShellSettings>(File.ReadAllText(Path), Options) ?? new ShellSettings();
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException or JsonException)
        {
            return new ShellSettings();
        }
    }

    /// <summary>Writes through a temporary file, so a crash leaves the old file whole.</summary>
    public void Save(ShellSettings settings)
    {
        Directory.CreateDirectory(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(Path))!);
        var temporary = Path + ".tmp";
        File.WriteAllText(temporary, JsonSerializer.Serialize(settings, Options));
        File.Move(temporary, Path, overwrite: true);
    }
}
