using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Velopack;

namespace Candela.Desktop;

/// <summary>
/// The entry point, in place of the one XAML generates (DISABLE_XAML_GENERATED_MAIN in
/// the project): Velopack's hooks must run first, before any window, because the
/// installer and updater start the app with their own arguments and expect it to quit.
/// </summary>
public static class Program
{
    [STAThread]
    public static void Main(string[] args)
    {
        VelopackApp.Build().Run();
        WinRT.ComWrappersSupport.InitializeComWrappers();
        Application.Start(p =>
        {
            var context = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
            SynchronizationContext.SetSynchronizationContext(context);
            _ = new App();
        });
    }
}
