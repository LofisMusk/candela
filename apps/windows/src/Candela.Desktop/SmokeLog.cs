namespace Candela.Desktop;

/// <summary>
/// What CI's smoke run checks (.github/workflows/windows.yml): with
/// <c>CANDELA_SMOKE_LOG</c> set to a file, the app writes what its windows did there.
/// Without it, nothing.
/// </summary>
internal static class SmokeLog
{
    private static readonly string? Path = Environment.GetEnvironmentVariable("CANDELA_SMOKE_LOG");

    public static bool Enabled => !string.IsNullOrEmpty(Path);

    public static void Write(string line)
    {
        if (string.IsNullOrEmpty(Path))
        {
            return;
        }
        try
        {
            File.AppendAllText(Path, line + Environment.NewLine);
        }
        catch (IOException)
        {
        }
    }
}
