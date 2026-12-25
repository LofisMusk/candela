using System.Diagnostics;
using System.Reflection;
using Candela.Shell;
using Microsoft.UI.Xaml;
using Microsoft.Web.WebView2.Core;

namespace Candela.Desktop;

/// <summary>
/// The Windows app: windows that show the server's web app (docs/architecture.md,
/// "Desktop apps"). Every window has its own WebView2, all from one environment with one
/// user data folder, so they share the session as tabs of a browser do.
/// </summary>
public partial class App : Application
{
    /// <summary>%LOCALAPPDATA%\Candela: settings and the web view's data.</summary>
    public static string DataFolder { get; } =
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Candela");

    /// <summary>The app's version, as the user agent and About show it.</summary>
    public static string Version { get; } = ReadVersion();

    public static new App Current => (App)Application.Current;

    private readonly SettingsStore store = new(Path.Combine(DataFolder, "settings.json"));
    private readonly List<BrowserWindow> windows = [];
    private ShellSettings settings;
    private ConnectWindow? connect;
    private Task<CoreWebView2Environment>? environment;

    /// <summary>The window whose frame is kept for the next start.</summary>
    private BrowserWindow? mainWindow;

    public App()
    {
        InitializeComponent();
        settings = store.Load();
        UnhandledException += (_, e) =>
        {
            // A failed event handler should not take every window with it.
            Debug.WriteLine($"Candela: {e.Exception}");
            SmokeLog.Write($"unhandled {e.Exception}");
            e.Handled = true;
        };
    }

    /// <summary>The server whose web app the windows show; null until one is picked.</summary>
    public Uri? Server { get; private set; }

    protected override void OnLaunched(LaunchActivatedEventArgs args)
    {
        if (!WebViewRuntimeInstalled())
        {
            SmokeLog.Write("no WebView2 runtime");
            new RuntimeMissingWindow().Activate();
            return;
        }
        Server = settings.ServerUrl;
        SmokeLog.Write($"launched {Version} server {Server}");
        if (Server is null)
        {
            ChangeServer();
        }
        else
        {
            OpenWindow(null);
        }
    }

    /// <summary>
    /// A new window on <paramref name="url"/> (the server's start page when null). With
    /// <paramref name="forRequest"/> it loads nothing: WebView2 fills it for <c>window.open</c>.
    /// </summary>
    public BrowserWindow? OpenWindow(Uri? url, bool forRequest = false)
    {
        if (Server is not { } server)
        {
            ChangeServer();
            return null;
        }
        var isMain = mainWindow is null;
        var window = new BrowserWindow(server, forRequest ? null : url ?? server);
        window.Place(isMain ? settings.MainWindow : null, windows.LastOrDefault());
        window.Closed += (_, _) => WindowClosed(window);
        if (isMain)
        {
            mainWindow = window;
        }
        windows.Add(window);
        window.Activate();
        return window;
    }

    private void WindowClosed(BrowserWindow window)
    {
        windows.Remove(window);
        if (window == mainWindow)
        {
            mainWindow = null;
            if (window.Frame is { } frame)
            {
                Save(settings with { MainWindow = frame });
            }
        }
    }

    /// <summary>
    /// Asks for the server (first start, or the menu). A new server closes the windows of
    /// the old one.
    /// </summary>
    public void ChangeServer()
    {
        if (connect is not null)
        {
            connect.Activate();
            return;
        }
        connect = new ConnectWindow(Server, canCancel: Server is not null, picked =>
        {
            connect = null;
            if (picked is null)
            {
                if (windows.Count == 0 && Server is null)
                {
                    Exit();
                }
                return;
            }
            var changed = picked != Server;
            Server = picked;
            Save(settings with { Server = picked.AbsoluteUri });
            if (changed)
            {
                // The connect window is still open, so closing these does not end the app.
                foreach (var window in windows.ToList())
                {
                    window.Close();
                }
            }
            if (windows.Count == 0)
            {
                OpenWindow(null);
            }
        });
        connect.Activate();
    }

    /// <summary>The one web view environment every window uses.</summary>
    public Task<CoreWebView2Environment> EnvironmentAsync() => environment ??= CreateEnvironmentAsync();

    /// <summary>After the browser process ended: the next window gets a new environment.</summary>
    public void ForgetEnvironment(CoreWebView2Environment failed)
    {
        if (environment is { IsCompletedSuccessfully: true } current && current.Result == failed)
        {
            environment = null;
        }
    }

    private static async Task<CoreWebView2Environment> CreateEnvironmentAsync()
    {
        var folder = Path.Combine(DataFolder, "WebView2");
        Directory.CreateDirectory(folder);
        return await CoreWebView2Environment.CreateWithOptionsAsync("", folder, new CoreWebView2EnvironmentOptions());
    }

    private static bool WebViewRuntimeInstalled()
    {
        try
        {
            return !string.IsNullOrEmpty(CoreWebView2Environment.GetAvailableBrowserVersionString());
        }
        catch (Exception error)
        {
            Debug.WriteLine($"Candela: no WebView2 runtime: {error.Message}");
            return false;
        }
    }

    private void Save(ShellSettings changed)
    {
        settings = changed;
        try
        {
            store.Save(changed);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            Debug.WriteLine($"Candela: could not save settings: {error.Message}");
        }
    }

    private static string ReadVersion()
    {
        var version = typeof(App).Assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion
            ?? "0";
        var plus = version.IndexOf('+');
        return plus < 0 ? version : version[..plus];
    }
}
