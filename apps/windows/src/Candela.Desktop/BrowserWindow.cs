using System.Diagnostics;
using Candela.Shell;
using Microsoft.UI;
using Microsoft.UI.Text;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.Web.WebView2.Core;
using Windows.Graphics;
using Windows.System;

namespace Candela.Desktop;

/// <summary>
/// One window with the web app. Pages of the server stay in it; links elsewhere open in the
/// default browser; <c>window.open</c> on the server opens another window of the app. The
/// chrome is a thin title bar with one menu; the web app has its own toolbar.
/// </summary>
public sealed class BrowserWindow : Window
{
    private const double TitleBarHeight = 32;

    /// <summary>Context menu entries that make no sense in an app window.</summary>
    private static readonly HashSet<string> HiddenMenuItems =
        ["back", "forward", "reload", "saveAs", "print", "share", "webCapture", "createQrCode"];

    private readonly Uri server;
    private readonly Grid page = new();
    private readonly Grid failure = new() { Visibility = Visibility.Collapsed };
    private readonly TextBlock failureTitle = new();
    private readonly TextBlock failureDetail = new();
    private readonly TextBlock titleText = new();
    private readonly RowDefinition titleRow = new() { Height = new GridLength(TitleBarHeight) };
    private readonly TaskCompletionSource<CoreWebView2> ready = new();

    private WebView2 webView;
    private Uri? lastUrl;
    private bool pageFullScreen;

    /// <param name="server">The server this window belongs to.</param>
    /// <param name="load">What to load; null when WebView2 fills the window for <c>window.open</c>.</param>
    public BrowserWindow(Uri server, Uri? load)
    {
        this.server = server;
        lastUrl = load;
        Title = "Candela";
        SystemBackdrop = new MicaBackdrop();
        AppWindow.SetIcon(App.IconPath);
        ExtendsContentIntoTitleBar = true;
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Standard;
        AppWindow.TitleBar.ButtonBackgroundColor = Colors.Transparent;
        AppWindow.TitleBar.ButtonInactiveBackgroundColor = Colors.Transparent;

        var dragArea = new Grid { Background = new SolidColorBrush(Colors.Transparent) };
        titleText.Text = Title;
        titleText.FontSize = 12;
        titleText.VerticalAlignment = VerticalAlignment.Center;
        titleText.TextTrimming = TextTrimming.CharacterEllipsis;
        titleText.Margin = new Thickness(4, 0, 0, 0);
        dragArea.Children.Add(titleText);
        Grid.SetColumn(dragArea, 1);

        var titleBar = new Grid { Height = TitleBarHeight };
        titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        // Room for the system's minimize, maximize and close buttons.
        titleBar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(140) });
        titleBar.Children.Add(MenuButton());
        titleBar.Children.Add(dragArea);

        BuildFailure();
        webView = NewWebView(load);
        page.Children.Add(webView);
        page.Children.Add(failure);
        Grid.SetRow(page, 1);

        var root = new Grid { KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden };
        root.RowDefinitions.Add(titleRow);
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.Children.Add(titleBar);
        root.Children.Add(page);
        AddAccelerators(root);
        Content = root;
        SetTitleBar(dragArea);
        AppWindow.Changed += (_, e) =>
        {
            if (e.DidPositionChange || e.DidSizeChange || e.DidPresenterChange)
            {
                RememberFrame();
            }
        };
    }

    /// <summary>The web view, once it is ready.</summary>
    public Task<CoreWebView2> Ready => ready.Task;

    /// <summary>Where the window is, for the next start.</summary>
    public WindowFrame? Frame { get; private set; }

    /// <summary>
    /// Puts the window where it was last time (<paramref name="saved"/>), else 1440 × 900
    /// centered, or a step down from <paramref name="previous"/>.
    /// </summary>
    public void Place(WindowFrame? saved, Window? previous)
    {
        if (saved is not null)
        {
            var frame = new RectInt32(saved.X, saved.Y, saved.Width, saved.Height);
            if (WindowSizing.OnScreen(frame))
            {
                AppWindow.MoveAndResize(frame);
                if (saved.Maximized && AppWindow.Presenter is OverlappedPresenter presenter)
                {
                    presenter.Maximize();
                }
                return;
            }
        }
        WindowSizing.Center(this, 1440, 900);
        if (previous is not null)
        {
            var step = (int)(32 * WindowSizing.Scale(this));
            var from = previous.AppWindow.Position;
            AppWindow.Move(new PointInt32(from.X + step, from.Y + step));
        }
    }

    // MARK: web view

    private WebView2 NewWebView(Uri? load)
    {
        var view = new WebView2();
        view.Loaded += async (_, _) =>
        {
            try
            {
                await StartAsync(view, load);
            }
            catch (Exception error)
            {
                Debug.WriteLine($"Candela: web view failed to start: {error}");
                ShowFailure("Candela could not start its web view.", error.Message);
            }
        };
        return view;
    }

    private async Task StartAsync(WebView2 view, Uri? load)
    {
        if (view.CoreWebView2 is not null)
        {
            return;
        }
        await view.EnsureCoreWebView2Async(await App.Current.EnvironmentAsync());
        var core = view.CoreWebView2 ?? throw new InvalidOperationException("WebView2 did not start.");
        var settings = core.Settings;
        settings.UserAgent = $"{settings.UserAgent} CandelaDesktop/{App.Version}";
        settings.IsStatusBarEnabled = false;
        settings.IsSwipeNavigationEnabled = false;
        settings.IsPinchZoomEnabled = false;
#if DEBUG
        settings.AreDevToolsEnabled = true;
#else
        settings.AreDevToolsEnabled = false;
#endif
        await core.AddScriptToExecuteOnDocumentCreatedAsync(Bridge.Script);

        core.DocumentTitleChanged += (_, _) => SetTitle(core.DocumentTitle);
        core.NavigationStarting += OnNavigationStarting;
        core.NavigationCompleted += OnNavigationCompleted;
        core.NewWindowRequested += OnNewWindowRequested;
        core.WebMessageReceived += OnWebMessageReceived;
        core.WindowCloseRequested += (_, _) => Close();
        core.ContainsFullScreenElementChanged += (_, _) =>
        {
            pageFullScreen = core.ContainsFullScreenElement;
            SetFullScreen(pageFullScreen);
        };
        core.ContextMenuRequested += (_, e) =>
        {
            for (var i = e.MenuItems.Count - 1; i >= 0; i--)
            {
                if (HiddenMenuItems.Contains(e.MenuItems[i].Name))
                {
                    e.MenuItems.RemoveAt(i);
                }
            }
        };
        core.ProcessFailed += OnProcessFailed;

        ready.TrySetResult(core);
        if (load is not null)
        {
            core.Navigate(load.AbsoluteUri);
        }
    }

    private void OnNavigationStarting(CoreWebView2 sender, CoreWebView2NavigationStartingEventArgs e)
    {
        if (!Uri.TryCreate(e.Uri, UriKind.Absolute, out var url))
        {
            e.Cancel = true;
            return;
        }
        if (url.Scheme is "about" or "blob" or "data")
        {
            return;
        }
        if (ServerAddress.SameOrigin(url, server))
        {
            lastUrl = url;
            return;
        }
        // Another site: the default browser, never inside the app.
        e.Cancel = true;
        OpenOutside(url);
    }

    private void OnNavigationCompleted(CoreWebView2 sender, CoreWebView2NavigationCompletedEventArgs e)
    {
        if (SmokeLog.Enabled)
        {
            LogForSmokeRun(sender, e.IsSuccess);
        }
        if (e.IsSuccess)
        {
            failure.Visibility = Visibility.Collapsed;
            return;
        }
        switch (e.WebErrorStatus)
        {
            // A navigation replaced by another, cancelled above, or turned into a download.
            case CoreWebView2WebErrorStatus.OperationCanceled:
            case CoreWebView2WebErrorStatus.ConnectionAborted:
                return;
            default:
                ShowFailure($"Can't reach {ServerAddress.Display(server)}", Describe(e.WebErrorStatus));
                return;
        }
    }

    private async void OnNewWindowRequested(CoreWebView2 sender, CoreWebView2NewWindowRequestedEventArgs e)
    {
        if (!ServerAddress.SameOrigin(e.Uri, server))
        {
            e.Handled = true;
            if (Uri.TryCreate(e.Uri, UriKind.Absolute, out var outside))
            {
                OpenOutside(outside);
            }
            return;
        }
        var deferral = e.GetDeferral();
        try
        {
            if (App.Current.OpenWindow(null, forRequest: true) is { } window)
            {
                e.NewWindow = await window.Ready;
            }
            else
            {
                e.Handled = true;
            }
        }
        catch (Exception error)
        {
            Debug.WriteLine($"Candela: new window failed: {error}");
            e.Handled = true;
        }
        finally
        {
            deferral.Complete();
        }
    }

    private void OnWebMessageReceived(CoreWebView2 sender, CoreWebView2WebMessageReceivedEventArgs e)
    {
        var request = Bridge.Read(e.Source, e.WebMessageAsJson, server);
        SmokeLog.Write($"message {request?.ToString() ?? "ignored"}");
        switch (request)
        {
            case OpenWindow open:
                App.Current.OpenWindow(open.Url);
                break;
            case Shortcut { Key: ShellKey.NewWindow }:
                App.Current.OpenWindow(null);
                break;
            case Shortcut { Key: ShellKey.CloseWindow }:
                Close();
                break;
            case Shortcut { Key: ShellKey.FullScreen }:
                ToggleFullScreen();
                break;
        }
    }

    private void OnProcessFailed(CoreWebView2 sender, CoreWebView2ProcessFailedEventArgs e)
    {
        switch (e.ProcessFailedKind)
        {
            case CoreWebView2ProcessFailedKind.RenderProcessExited:
            case CoreWebView2ProcessFailedKind.RenderProcessUnresponsive:
                sender.Reload();
                break;
            case CoreWebView2ProcessFailedKind.BrowserProcessExited:
                // Every web view of the environment is gone: start again with a new one.
                App.Current.ForgetEnvironment(sender.Environment);
                ReplaceWebView();
                break;
        }
    }

    private async void LogForSmokeRun(CoreWebView2 core, bool success)
    {
        SmokeLog.Write($"navigated {core.Source} {success}");
        try
        {
            var platform = await core.ExecuteScriptAsync("window.candelaShell && window.candelaShell.platform");
            SmokeLog.Write($"shell {platform} title {Title}");
        }
        catch (Exception error)
        {
            SmokeLog.Write($"shell error {error.Message}");
        }
    }

    private void ReplaceWebView()
    {
        page.Children.Remove(webView);
        webView.Close();
        webView = NewWebView(lastUrl ?? server);
        page.Children.Insert(0, webView);
    }

    private void SetTitle(string title)
    {
        Title = string.IsNullOrWhiteSpace(title) ? "Candela" : title;
        titleText.Text = Title;
    }

    private static void OpenOutside(Uri url)
    {
        if (url.Scheme is not ("https" or "http" or "mailto"))
        {
            return;
        }
        _ = Launcher.LaunchUriAsync(url);
    }

    // MARK: commands

    private void Reload()
    {
        if (failure.Visibility == Visibility.Visible || webView.CoreWebView2 is null)
        {
            Retry();
        }
        else
        {
            webView.CoreWebView2.Reload();
        }
    }

    private void Retry()
    {
        failure.Visibility = Visibility.Collapsed;
        if (webView.CoreWebView2 is { } core)
        {
            core.Navigate((lastUrl ?? server).AbsoluteUri);
        }
        else
        {
            ReplaceWebView();
        }
    }

    private void ToggleFullScreen() =>
        SetFullScreen(AppWindow.Presenter.Kind != AppWindowPresenterKind.FullScreen);

    private void SetFullScreen(bool on)
    {
        AppWindow.SetPresenter(on ? AppWindowPresenterKind.FullScreen : AppWindowPresenterKind.Overlapped);
        titleRow.Height = new GridLength(on ? 0 : TitleBarHeight);
        if (!on && pageFullScreen && webView.CoreWebView2 is { } core)
        {
            pageFullScreen = false;
            _ = core.ExecuteScriptAsync("document.fullscreenElement && document.exitFullscreen()");
        }
    }

    private async void ShowAbout()
    {
        var text = new StackPanel { Spacing = 8 };
        text.Children.Add(new TextBlock { Text = $"Version {App.Version}" });
        text.Children.Add(new TextBlock
        {
            Text = $"Shows the web app of {ServerAddress.Display(server)}.",
            TextWrapping = TextWrapping.Wrap,
        });
        text.Children.Add(new HyperlinkButton
        {
            Content = "Candela on GitHub",
            NavigateUri = new Uri("https://github.com/LofisMusk/candela"),
            Padding = new Thickness(0),
        });
        var dialog = new ContentDialog
        {
            Title = "Candela",
            Content = text,
            CloseButtonText = "OK",
            DefaultButton = ContentDialogButton.Close,
            XamlRoot = Content.XamlRoot,
        };
        try
        {
            await dialog.ShowAsync();
        }
        catch (Exception error)
        {
            // Another dialog is open.
            Debug.WriteLine($"Candela: {error.Message}");
        }
    }

    // MARK: chrome

    private Button MenuButton()
    {
        var menu = new MenuFlyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft };
        menu.Items.Add(Item("New Window", "Ctrl+N", () => App.Current.OpenWindow(null)));
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(Item("Reload", "Ctrl+R", Reload));
        menu.Items.Add(Item("Full Screen", "F11", ToggleFullScreen));
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(Item("Change Server…", null, () => App.Current.ChangeServer()));
        menu.Items.Add(Item("About Candela", null, ShowAbout));
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(Item("Close Window", "Ctrl+W", Close));

        var button = new Button
        {
            Content = new FontIcon { Glyph = "\uE700", FontSize = 14 },
            Width = 44,
            Height = TitleBarHeight,
            Padding = new Thickness(0),
            Background = new SolidColorBrush(Colors.Transparent),
            BorderThickness = new Thickness(0),
            CornerRadius = new CornerRadius(0),
            Flyout = menu,
        };
        ToolTipService.SetToolTip(button, "Menu");
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(button, "Menu");
        return button;
    }

    private static MenuFlyoutItem Item(string text, string? shortcut, Action action)
    {
        var item = new MenuFlyoutItem { Text = text };
        if (shortcut is not null)
        {
            // Shown only; the keys are handled in AddAccelerators and by the page script.
            item.KeyboardAcceleratorTextOverride = shortcut;
        }
        item.Click += (_, _) => action();
        return item;
    }

    /// <summary>
    /// The app's keys while focus is outside the web view (the title bar, the "Can't reach"
    /// view). In the web view the page sees keys first: the bridge script passes on the ones
    /// it does not take, and WebView2 itself reloads and zooms.
    /// </summary>
    private void AddAccelerators(UIElement root)
    {
        void Add(VirtualKey key, VirtualKeyModifiers modifiers, Action action)
        {
            var accelerator = new KeyboardAccelerator { Key = key, Modifiers = modifiers };
            accelerator.Invoked += (_, e) =>
            {
                if (FocusManager.GetFocusedElement(Content.XamlRoot) is WebView2)
                {
                    return;
                }
                e.Handled = true;
                action();
            };
            root.KeyboardAccelerators.Add(accelerator);
        }

        Add(VirtualKey.N, VirtualKeyModifiers.Control, () => App.Current.OpenWindow(null));
        Add(VirtualKey.W, VirtualKeyModifiers.Control, Close);
        Add(VirtualKey.R, VirtualKeyModifiers.Control, Reload);
        Add(VirtualKey.F5, VirtualKeyModifiers.None, Reload);
        Add(VirtualKey.F11, VirtualKeyModifiers.None, ToggleFullScreen);
    }

    private void BuildFailure()
    {
        failure.Background = (Brush)Application.Current.Resources["ApplicationPageBackgroundThemeBrush"];
        failureTitle.FontSize = 17;
        failureTitle.FontWeight = FontWeights.SemiBold;
        failureTitle.HorizontalAlignment = HorizontalAlignment.Center;
        failureDetail.TextWrapping = TextWrapping.Wrap;
        failureDetail.TextAlignment = TextAlignment.Center;
        failureDetail.HorizontalAlignment = HorizontalAlignment.Center;
        failureDetail.Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"];

        var change = new Button { Content = "Change Server…" };
        change.Click += (_, _) => App.Current.ChangeServer();
        var retry = new Button
        {
            Content = "Try Again",
            Style = (Style)Application.Current.Resources["AccentButtonStyle"],
        };
        retry.Click += (_, _) => Retry();
        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            Spacing = 8,
            HorizontalAlignment = HorizontalAlignment.Center,
        };
        buttons.Children.Add(change);
        buttons.Children.Add(retry);

        var stack = new StackPanel
        {
            Spacing = 12,
            MaxWidth = 440,
            HorizontalAlignment = HorizontalAlignment.Center,
            VerticalAlignment = VerticalAlignment.Center,
        };
        stack.Children.Add(failureTitle);
        stack.Children.Add(failureDetail);
        stack.Children.Add(buttons);
        failure.Children.Add(stack);
    }

    private void ShowFailure(string title, string detail)
    {
        failureTitle.Text = title;
        failureDetail.Text = detail;
        failure.Visibility = Visibility.Visible;
    }

    private static string Describe(CoreWebView2WebErrorStatus status) => status switch
    {
        CoreWebView2WebErrorStatus.HostNameNotResolved => "The server's name could not be found.",
        CoreWebView2WebErrorStatus.CannotConnect or CoreWebView2WebErrorStatus.ServerUnreachable =>
            "The server did not accept the connection.",
        CoreWebView2WebErrorStatus.Timeout => "The server did not answer in time.",
        CoreWebView2WebErrorStatus.Disconnected => "This computer is offline.",
        CoreWebView2WebErrorStatus.ConnectionReset => "The connection was reset.",
        CoreWebView2WebErrorStatus.CertificateCommonNameIsIncorrect
            or CoreWebView2WebErrorStatus.CertificateExpired
            or CoreWebView2WebErrorStatus.CertificateIsInvalid
            or CoreWebView2WebErrorStatus.CertificateRevoked
            or CoreWebView2WebErrorStatus.ClientCertificateContainsErrors => "The server's certificate is not valid.",
        _ => $"The page did not load ({status}).",
    };

    /// <summary>
    /// Keeps the frame as it changes, so it is known when the window closes. A maximized
    /// window keeps the frame it had before, to go back to.
    /// </summary>
    private void RememberFrame()
    {
        var presenter = AppWindow.Presenter as OverlappedPresenter;
        if (presenter is null || presenter.State == OverlappedPresenterState.Minimized)
        {
            return;
        }
        var position = AppWindow.Position;
        var size = AppWindow.Size;
        var current = new WindowFrame(position.X, position.Y, size.Width, size.Height, Maximized: false);
        Frame = presenter.State == OverlappedPresenterState.Maximized
            ? (Frame ?? current) with { Maximized = true }
            : current;
    }
}
