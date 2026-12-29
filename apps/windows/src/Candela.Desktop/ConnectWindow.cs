using Candela.Shell;
using Microsoft.UI.Text;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;

namespace Candela.Desktop;

/// <summary>
/// Asks for the server on the first start and from the menu's "Change Server…". It checks
/// <c>/healthz</c> before it gives the address back.
/// </summary>
public sealed class ConnectWindow : Window
{
    private readonly Action<Uri?> done;
    private readonly TextBox field = new();
    private readonly TextBlock status = new();
    private readonly Button connectButton = new();
    private readonly ProgressRing spinner = new() { IsActive = false, Width = 20, Height = 20 };
    private CancellationTokenSource? probing;
    private bool finished;

    /// <param name="done">Called once, with the server or null when cancelled.</param>
    public ConnectWindow(Uri? current, bool canCancel, Action<Uri?> done)
    {
        this.done = done;
        AppWindow.SetIcon(App.IconPath);
        Title = "Candela Server";
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsResizable = false;
            presenter.IsMaximizable = false;
            presenter.IsMinimizable = false;
        }

        var heading = new TextBlock
        {
            Text = "Which Candela server do you use?",
            FontSize = 16,
            FontWeight = FontWeights.SemiBold,
        };
        field.Text = current is null ? ServerAddress.DefaultServer : ServerAddress.Display(current);
        field.PlaceholderText = ServerAddress.DefaultServer;
        field.KeyDown += (_, e) =>
        {
            if (e.Key == VirtualKey.Enter)
            {
                e.Handled = true;
                Connect();
            }
        };
        field.TextChanged += (_, _) => status.Visibility = Visibility.Collapsed;
        field.Loaded += (_, _) =>
        {
            field.Focus(FocusState.Programmatic);
            field.SelectAll();
        };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(field, "Server address");

        var hint = new TextBlock
        {
            Text = "For example candelatrade.online, or http://localhost:8080 for a server on this computer.",
            FontSize = 12,
            TextWrapping = TextWrapping.Wrap,
            Foreground = (Brush)Application.Current.Resources["TextFillColorSecondaryBrush"],
        };
        status.FontSize = 12;
        status.TextWrapping = TextWrapping.Wrap;
        status.Foreground = (Brush)Application.Current.Resources["SystemFillColorCriticalBrush"];
        status.Visibility = Visibility.Collapsed;

        connectButton.Content = "Connect";
        connectButton.Style = (Style)Application.Current.Resources["AccentButtonStyle"];
        connectButton.Click += (_, _) => Connect();
        var cancel = new Button { Content = canCancel ? "Cancel" : "Quit" };
        cancel.Click += (_, _) => Close();

        var buttons = new Grid { ColumnSpacing = 8 };
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        buttons.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        buttons.Children.Add(spinner);
        Grid.SetColumn(cancel, 2);
        Grid.SetColumn(connectButton, 3);
        buttons.Children.Add(cancel);
        buttons.Children.Add(connectButton);

        var stack = new StackPanel { Spacing = 10, Padding = new Thickness(24, 20, 24, 20) };
        stack.Children.Add(heading);
        stack.Children.Add(field);
        stack.Children.Add(hint);
        stack.Children.Add(status);
        stack.Children.Add(buttons);

        var root = new Grid
        {
            Background = (Brush)Application.Current.Resources["ApplicationPageBackgroundThemeBrush"],
            KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden,
        };
        var escape = new KeyboardAccelerator { Key = VirtualKey.Escape };
        escape.Invoked += (_, e) =>
        {
            e.Handled = true;
            Close();
        };
        root.KeyboardAccelerators.Add(escape);
        root.Children.Add(stack);
        Content = root;

        WindowSizing.Center(this, 480, 270);
        Closed += (_, _) => Finish(null);
    }

    private async void Connect()
    {
        if (ServerAddress.Parse(field.Text) is not { } server)
        {
            Fail("Enter an https:// address, or http:// for this computer (localhost).");
            return;
        }
        status.Visibility = Visibility.Collapsed;
        connectButton.IsEnabled = false;
        spinner.IsActive = true;
        probing?.Cancel();
        var cancellation = probing = new CancellationTokenSource();
        ProbeResult result;
        try
        {
            result = await ServerAddress.ProbeAsync(server, cancellation: cancellation.Token);
        }
        catch (OperationCanceledException)
        {
            return;
        }
        if (cancellation.IsCancellationRequested || finished)
        {
            return;
        }
        spinner.IsActive = false;
        connectButton.IsEnabled = true;
        switch (result.Outcome)
        {
            case ProbeOutcome.Ok:
                Finish(server);
                break;
            case ProbeOutcome.NotCandela:
                Fail($"{ServerAddress.Display(server)} answered, but it is not a Candela server.");
                break;
            default:
                Fail($"Can't reach {ServerAddress.Display(server)}: {result.Reason}");
                break;
        }
    }

    private void Fail(string message)
    {
        status.Text = message;
        status.Visibility = Visibility.Visible;
    }

    private void Finish(Uri? server)
    {
        if (finished)
        {
            return;
        }
        finished = true;
        probing?.Cancel();
        done(server);
        if (server is not null)
        {
            Close();
        }
    }
}
