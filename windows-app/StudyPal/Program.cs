using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;

namespace StudyPal;

static partial class Program
{
    [STAThread]
    static int Main(string[] args)
    {
        // The capture process is this same program. It must not load anything of the interface.
        if (args is ["--sensors", ..]) return NativeTransport.Sensors();
        RunApp();
        return 0;
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static void RunApp()
    {
        // The Windows App SDK lies beside the program instead of being installed.
        Environment.SetEnvironmentVariable("MICROSOFT_WINDOWSAPPRUNTIME_BASE_DIRECTORY", AppContext.BaseDirectory);
        Environment.SetEnvironmentVariable("MICROSOFT_WINDOWSAPPRUNTIME_BASE_DIRECTORY_PID", Environment.ProcessId.ToString());
        Marshal.ThrowExceptionForHR(WindowsAppRuntime_EnsureIsLoaded());
        WinRT.ComWrappersSupport.InitializeComWrappers();
        Microsoft.UI.Xaml.Application.Start(args =>
        {
            SynchronizationContext.SetSynchronizationContext(new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread()));
            new App();
        });
    }

    [LibraryImport("Microsoft.WindowsAppRuntime.dll")]
    private static partial int WindowsAppRuntime_EnsureIsLoaded();
}
