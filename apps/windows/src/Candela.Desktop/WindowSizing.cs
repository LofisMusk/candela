using System.Runtime.InteropServices;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.Graphics;

namespace Candela.Desktop;

/// <summary>Sizes and places windows. <c>AppWindow</c> works in physical pixels.</summary>
internal static class WindowSizing
{
    /// <summary>Physical pixels per view pixel of the screen the window is on.</summary>
    public static double Scale(Window window)
    {
        var dpi = GetDpiForWindow(Win32Interop.GetWindowFromWindowId(window.AppWindow.Id));
        return dpi == 0 ? 1 : dpi / 96.0;
    }

    /// <summary>
    /// <paramref name="width"/> × <paramref name="height"/> view pixels, at most the work
    /// area, centered on the screen the window is on.
    /// </summary>
    public static void Center(Window window, double width, double height)
    {
        var scale = Scale(window);
        var area = DisplayArea.GetFromWindowId(window.AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        var w = Math.Min((int)(width * scale), area.Width);
        var h = Math.Min((int)(height * scale), area.Height);
        window.AppWindow.MoveAndResize(new RectInt32(area.X + (area.Width - w) / 2, area.Y + (area.Height - h) / 2, w, h));
    }

    /// <summary>Whether a frame is at least partly on a screen that is still there.</summary>
    public static bool OnScreen(RectInt32 frame) =>
        frame.Width > 0 && frame.Height > 0 && DisplayArea.GetFromRect(frame, DisplayAreaFallback.None) is not null;

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(nint hwnd);
}
