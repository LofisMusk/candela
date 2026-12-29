using Microsoft.UI.Text;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace Candela.Desktop;

/// <summary>
/// Shown instead of the app when the WebView2 runtime is missing. Windows 11 has it; some
/// Windows 10 installations do not.
/// </summary>
public sealed class RuntimeMissingWindow : Window
{
    public const string DownloadPage = "https://developer.microsoft.com/microsoft-edge/webview2/";

    public RuntimeMissingWindow()
    {
        AppWindow.SetIcon(App.IconPath);
        Title = "Candela";
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsResizable = false;
            presenter.IsMaximizable = false;
        }

        var stack = new StackPanel { Spacing = 10, Padding = new Thickness(24, 20, 24, 20) };
        stack.Children.Add(new TextBlock
        {
            Text = "Candela needs the Microsoft Edge WebView2 Runtime",
            FontSize = 16,
            FontWeight = FontWeights.SemiBold,
            TextWrapping = TextWrapping.Wrap,
        });
        stack.Children.Add(new TextBlock
        {
            Text = "It is part of Windows 11. On Windows 10, install the Evergreen runtime from Microsoft, "
                + "then start Candela again.",
            TextWrapping = TextWrapping.Wrap,
        });
        stack.Children.Add(new HyperlinkButton
        {
            Content = "Download the WebView2 Runtime",
            NavigateUri = new Uri(DownloadPage),
            Padding = new Thickness(0),
        });
        var quit = new Button { Content = "Quit", HorizontalAlignment = HorizontalAlignment.Right };
        quit.Click += (_, _) => Close();
        stack.Children.Add(quit);

        Content = new Grid
        {
            Background = (Brush)Application.Current.Resources["ApplicationPageBackgroundThemeBrush"],
            Children = { stack },
        };
        WindowSizing.Center(this, 520, 240);
    }
}
