using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// Whether the person is with the window: it is the one in use, and was touched a moment ago. What moves
/// only to look nice rests otherwise.
static class Attention
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(30);
    private static bool away, tired;

    public static bool Here { get; private set; } = true;
    public static event Action? Changed;

    /// Once for the window of the app.
    public static void Watch(Window window)
    {
        DispatcherQueueTimer waiting = window.DispatcherQueue.CreateTimer();
        (waiting.Interval, waiting.IsRepeating) = (Patience, false);
        waiting.Tick += (_, _) =>
        {
            tired = true;
            Update();
        };
        void Touched(object sender, RoutedEventArgs e)
        {
            waiting.Start();
            tired = false;
            Update();
        }
        window.Content.AddHandler(UIElement.PointerMovedEvent, new PointerEventHandler(Touched), true);
        window.Content.AddHandler(UIElement.KeyDownEvent, new KeyEventHandler(Touched), true);
        window.Activated += (_, e) =>
        {
            away = e.WindowActivationState == WindowActivationState.Deactivated;
            if (!away) tired = false;
            waiting.Start();
            Update();
        };
        waiting.Start();
    }
    private static void Update()
    {
        if (Here == !(away || tired)) return;
        Here = !Here;
        Changed?.Invoke();
    }
}
