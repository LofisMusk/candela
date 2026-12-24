using System.Text.Json;

namespace Candela.Shell;

/// <summary>
/// The Candela server whose web app the windows show, as people type it. The same rules
/// as the macOS shell (apps/apple/App/macOS/ServerAddress.swift).
/// </summary>
public static class ServerAddress
{
    public const string DefaultServer = "candelatrade.online";

    /// <summary>How long <see cref="ProbeAsync"/> waits for <c>/healthz</c>.</summary>
    public static readonly TimeSpan ProbeTimeout = TimeSpan.FromSeconds(8);

    private static readonly string[] DroppedSuffixes = ["/healthz", "/api/v1"];

    /// <summary>
    /// <c>host</c>, <c>host:port</c> or a whole address; <c>https</c>, or plain <c>http</c>
    /// for this computer only. A pasted <c>/healthz</c> or <c>/api/v1</c> is dropped, a path
    /// under which the server runs is kept. Always ends in <c>/</c>. Null when it is not a
    /// server address.
    /// </summary>
    public static Uri? Parse(string? text)
    {
        text = text?.Trim();
        if (string.IsNullOrEmpty(text) || text.Any(char.IsWhiteSpace) || text.Contains('\\'))
        {
            return null;
        }
        if (!text.Contains("://", StringComparison.Ordinal))
        {
            var authority = text.Split('/', StringSplitOptions.RemoveEmptyEntries).FirstOrDefault() ?? text;
            text = (IsLocal(HostOf(authority)) ? "http://" : "https://") + text;
        }
        if (!Uri.TryCreate(text, UriKind.Absolute, out var uri))
        {
            return null;
        }
        var scheme = uri.Scheme.ToLowerInvariant();
        var host = HostName(uri);
        if (host.Length == 0
            || !(scheme == "https" || (scheme == "http" && IsLocal(host)))
            || uri.UserInfo.Length > 0
            || AuthorityOf(text).Contains('@', StringComparison.Ordinal))
        {
            return null;
        }
        var path = uri.AbsolutePath.TrimEnd('/');
        foreach (var suffix in DroppedSuffixes)
        {
            if (path.EndsWith(suffix, StringComparison.Ordinal))
            {
                path = path[..^suffix.Length];
            }
        }
        path = path.TrimEnd('/');
        var port = uri.IsDefaultPort ? "" : $":{uri.Port}";
        return Uri.TryCreate($"{scheme}://{host}{port}{path}/", UriKind.Absolute, out var server) ? server : null;
    }

    /// <summary>
    /// What to show in the field for a saved server: the host, with the scheme only when it
    /// is not <c>https</c>.
    /// </summary>
    public static string Display(Uri server)
    {
        var text = server.AbsoluteUri;
        if (text.StartsWith("https://", StringComparison.Ordinal))
        {
            text = text["https://".Length..];
        }
        return text.TrimEnd('/');
    }

    /// <summary>Whether <paramref name="url"/> is on the server's origin (scheme, host and port).</summary>
    public static bool SameOrigin(Uri? url, Uri server)
    {
        if (url is null || !url.IsAbsoluteUri || !server.IsAbsoluteUri)
        {
            return false;
        }
        var host = HostName(url);
        return host.Length > 0
            && string.Equals(url.Scheme, server.Scheme, StringComparison.OrdinalIgnoreCase)
            && host == HostName(server)
            && url.Port == server.Port;
    }

    /// <summary><see cref="SameOrigin(Uri?, Uri)"/> for an address as WebView2 reports it.</summary>
    public static bool SameOrigin(string? url, Uri server) =>
        url is not null && Uri.TryCreate(url, UriKind.Absolute, out var uri) && SameOrigin(uri, server);

    /// <summary>Whether <paramref name="host"/> is this computer.</summary>
    public static bool IsLocal(string host)
    {
        host = host.ToLowerInvariant();
        return host is "localhost" or "127.0.0.1" or "::1" or "[::1]" || host.EndsWith(".localhost", StringComparison.Ordinal);
    }

    /// <summary>The page <c>healthz</c> under the server, which answers <c>{"status":"ok"}</c>.</summary>
    public static Uri HealthUrl(Uri server) => new(server, "healthz");

    /// <summary>
    /// Asks <c>GET /healthz</c>, which a Candela server answers with <c>{"status":"ok"}</c>.
    /// <paramref name="handler"/> is for tests; the real one is the default.
    /// </summary>
    public static async Task<ProbeResult> ProbeAsync(
        Uri server, HttpMessageHandler? handler = null, CancellationToken cancellation = default)
    {
        using var client = handler is null ? new HttpClient() : new HttpClient(handler, disposeHandler: false);
        client.Timeout = ProbeTimeout;
        try
        {
            using var response = await client.GetAsync(HealthUrl(server), cancellation).ConfigureAwait(false);
            if ((int)response.StatusCode != 200)
            {
                return ProbeResult.NotCandela;
            }
            var body = await response.Content.ReadAsStringAsync(cancellation).ConfigureAwait(false);
            return IsHealthy(body) ? ProbeResult.Ok : ProbeResult.NotCandela;
        }
        catch (TaskCanceledException) when (!cancellation.IsCancellationRequested)
        {
            return ProbeResult.Unreachable($"No answer within {ProbeTimeout.TotalSeconds:0} seconds.");
        }
        catch (HttpRequestException error)
        {
            return ProbeResult.Unreachable(error.InnerException?.Message ?? error.Message);
        }
    }

    /// <summary>Whether a <c>/healthz</c> body says <c>{"status":"ok"}</c>.</summary>
    public static bool IsHealthy(string body)
    {
        try
        {
            using var json = JsonDocument.Parse(body);
            return json.RootElement.ValueKind == JsonValueKind.Object
                && json.RootElement.TryGetProperty("status", out var status)
                && status.ValueKind == JsonValueKind.String
                && status.GetString() == "ok";
        }
        catch (JsonException)
        {
            return false;
        }
    }

    /// <summary>The host in lower case, IPv6 in brackets, other names in Punycode.</summary>
    private static string HostName(Uri uri) =>
        (uri.HostNameType == UriHostNameType.IPv6 ? uri.Host : uri.IdnHost).ToLowerInvariant();

    private static string HostOf(string authority)
    {
        if (authority.StartsWith('['))
        {
            var end = authority.IndexOf(']');
            return end < 0 ? authority : authority[..(end + 1)];
        }
        var colon = authority.IndexOf(':');
        return colon < 0 ? authority : authority[..colon];
    }

    /// <summary>What comes between <c>://</c> and the path.</summary>
    private static string AuthorityOf(string text)
    {
        var start = text.IndexOf("://", StringComparison.Ordinal) + 3;
        var end = text.IndexOfAny(['/', '?', '#'], start);
        return end < 0 ? text[start..] : text[start..end];
    }
}

/// <summary>What <see cref="ServerAddress.ProbeAsync"/> found.</summary>
public sealed record ProbeResult(ProbeOutcome Outcome, string? Reason = null)
{
    public static readonly ProbeResult Ok = new(ProbeOutcome.Ok);
    public static readonly ProbeResult NotCandela = new(ProbeOutcome.NotCandela);

    public static ProbeResult Unreachable(string reason) => new(ProbeOutcome.Unreachable, reason);
}

public enum ProbeOutcome
{
    Ok,
    NotCandela,
    Unreachable,
}
