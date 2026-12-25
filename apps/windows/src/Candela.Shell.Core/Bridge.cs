using System.Text.Json;

namespace Candela.Shell;

/// <summary>
/// What the web app may ask of the shell (docs/architecture.md, "Desktop apps"). The page
/// finds the shell through <c>window.candelaShell</c> and sends <c>{ v: 1, type, ... }</c>
/// with <c>chrome.webview.postMessage</c>. Messages from another origin than the server's,
/// or of another version, are ignored; WebView2 hands the app only messages of the top
/// frame, and the script defines the object only there.
/// </summary>
public static class Bridge
{
    public const int Version = 1;

    /// <summary>The longest path <c>openWindow</c> accepts.</summary>
    public const int MaxPathLength = 2048;

    /// <summary>
    /// Run in every document before the page's own scripts. Besides the bridge it passes on
    /// the app's own keys (new window, close window, full screen) when the page did not take
    /// them, so the page sees every key first, as in a browser.
    /// </summary>
    public const string Script = """
        (() => {
          if (window !== window.top || !window.chrome || !window.chrome.webview) return;
          const webview = window.chrome.webview;
          const post = (message) => webview.postMessage(message);
          Object.defineProperty(window, "candelaShell", {
            value: Object.freeze({ version: 1, platform: "windows", post }),
            configurable: false, enumerable: false, writable: false,
          });
          const shortcut = (e) => {
            if (e.repeat || e.isComposing) return null;
            const ctrl = e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey;
            const bare = !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey;
            if (ctrl && (e.key === "n" || e.key === "N")) return "newWindow";
            if (ctrl && (e.key === "w" || e.key === "W")) return "closeWindow";
            if (bare && e.key === "F11") return "fullScreen";
            return null;
          };
          window.addEventListener("keydown", (e) => {
            const name = shortcut(e);
            if (!name) return;
            // After the event has reached every listener of the page.
            setTimeout(() => { if (!e.defaultPrevented) post({ v: 1, type: "key", name }); }, 0);
          });
        })();
        """;

    /// <summary>
    /// The request in a message, or null when the shell ignores it.
    /// <paramref name="source"/> is the address of the document that sent it
    /// (<c>CoreWebView2WebMessageReceivedEventArgs.Source</c>), <paramref name="json"/> the
    /// message (<c>WebMessageAsJson</c>).
    /// </summary>
    public static BridgeRequest? Read(string? source, string? json, Uri server)
    {
        if (!ServerAddress.SameOrigin(source, server) || string.IsNullOrEmpty(json))
        {
            return null;
        }
        try
        {
            using var document = JsonDocument.Parse(json);
            var body = document.RootElement;
            if (body.ValueKind != JsonValueKind.Object
                || !body.TryGetProperty("v", out var v)
                || v.ValueKind != JsonValueKind.Number
                || !v.TryGetInt32(out var version)
                || version != Version
                || !body.TryGetProperty("type", out var type)
                || type.ValueKind != JsonValueKind.String)
            {
                return null;
            }
            switch (type.GetString())
            {
                case "openWindow":
                    var path = body.TryGetProperty("path", out var p) && p.ValueKind == JsonValueKind.String
                        ? p.GetString()
                        : null;
                    return Page(path, server) is { } url ? new OpenWindow(url) : null;
                case "key":
                    var name = body.TryGetProperty("name", out var n) && n.ValueKind == JsonValueKind.String
                        ? n.GetString()
                        : null;
                    return name switch
                    {
                        "newWindow" => new Shortcut(ShellKey.NewWindow),
                        "closeWindow" => new Shortcut(ShellKey.CloseWindow),
                        "fullScreen" => new Shortcut(ShellKey.FullScreen),
                        _ => null,
                    };
                default:
                    return null;
            }
        }
        catch (JsonException)
        {
            return null;
        }
    }

    /// <summary>
    /// A path on the server (<c>/</c>, <c>/?layout=x</c>), taken relative to the server's
    /// address, so it may include the web app's base path. No path means the start page;
    /// anything that would leave the server's origin is null.
    /// </summary>
    public static Uri? Page(string? path, Uri server)
    {
        if (path is null)
        {
            return server;
        }
        // Browsers read a backslash as a slash, so "/\\host" would be "//host".
        if (!path.StartsWith('/') || path.StartsWith("//", StringComparison.Ordinal) || path.Contains('\\')
            || path.Length >= MaxPathLength)
        {
            return null;
        }
        return Uri.TryCreate(server, path[1..], out var url) && ServerAddress.SameOrigin(url, server) ? url : null;
    }
}

/// <summary>Something the web app asked for.</summary>
public abstract record BridgeRequest;

/// <summary>A new window of the app on <paramref name="Url"/>.</summary>
public sealed record OpenWindow(Uri Url) : BridgeRequest;

/// <summary>An app key the page did not take.</summary>
public sealed record Shortcut(ShellKey Key) : BridgeRequest;

public enum ShellKey
{
    NewWindow,
    CloseWindow,
    FullScreen,
}
