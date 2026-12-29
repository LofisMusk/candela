using System.Diagnostics;
using Velopack;
using Velopack.Sources;

namespace Candela.Desktop;

/// <summary>
/// Updates through Velopack from the repository's GitHub Releases (docs/distribution.md).
/// Once per start, in the background: a newer release of this app's channel (win-x64 or
/// win-arm64, set when it was packed) is downloaded and installed when the app quits, so
/// the next start is the new version. Pre-releases only reach a pre-release. Copies that
/// were not installed by Velopack (a build, CI's smoke run) do nothing.
/// </summary>
internal static class Updates
{
    private const string Repository = "https://github.com/LofisMusk/candela";

    public static async Task CheckAsync()
    {
        try
        {
            var probe = new UpdateManager(new GithubSource(Repository, null, false));
            if (!probe.IsInstalled || SmokeLog.Enabled)
            {
                return;
            }
            var prerelease = probe.CurrentVersion?.IsPrerelease ?? false;
            var manager = prerelease ? new UpdateManager(new GithubSource(Repository, null, true)) : probe;
            var update = await manager.CheckForUpdatesAsync();
            if (update is null)
            {
                return;
            }
            await manager.DownloadUpdatesAsync(update);
            manager.WaitExitThenApplyUpdates(update.TargetFullRelease, silent: true, restart: false);
        }
        catch (Exception e)
        {
            // Offline, GitHub's rate limit, a release without this channel: try next start.
            Debug.WriteLine($"Candela: update check failed: {e}");
        }
    }
}
