using System.Diagnostics;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using static StudyPal.Language;

namespace StudyPal;

/// The system's slider with a few levels, whose knob glides from one to the next. The pointer is handled
/// here: the slider itself would put the knob under it at once, and pull it back there while it glides.
sealed partial class LevelSlider : Grid
{
    private readonly Slider slider;
    private readonly Glide glide;
    private readonly int last;
    private bool own, tracking, moving;
    private long before;
    private int chosen;

    /// Another level is under the knob. `done` once it is released.
    public event Action<int, bool>? Changed;

    public LevelSlider(int count, int level)
    {
        last = Math.Max(1, count - 1);
        glide = new(level);
        chosen = level;
        slider = new()
        {
            Maximum = last, StepFrequency = 0.001, TickFrequency = 1, TickPlacement = TickPlacement.Outside, IsThumbToolTipEnabled = false, Value = level,
        };
        AutomationProperties.SetName(slider, Tr("思考强度"));
        slider.ValueChanged += (_, e) =>
        {
            if (own) return;
            // Only a screen reader sets it now.
            Point(e.NewValue);
            Start();
        };
        slider.PreviewKeyDown += (_, e) =>
        {
            var step = e.Key switch { VirtualKey.Left or VirtualKey.Down => -1, VirtualKey.Right or VirtualKey.Up => 1, _ => 0 };
            if (step == 0) return;
            e.Handled = true;
            var next = Math.Clamp(glide.Level + step, 0, last);
            if (next == glide.Level) return;
            glide.Set(chosen = next);
            Start();
            Changed?.Invoke(next, true);
        };
        slider.IsHitTestVisible = false;
        Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        PointerPressed += (_, e) =>
        {
            var at = e.GetCurrentPoint(this);
            if (!slider.IsEnabled || !at.Properties.IsLeftButtonPressed || !CapturePointer(e.Pointer)) return;
            e.Handled = true;
            slider.Focus(FocusState.Pointer);
            Press(at.Position.X);
        };
        PointerMoved += (_, e) => { if (tracking) Point(Value(e.GetCurrentPoint(this).Position.X)); };
        PointerReleased += (_, e) => ReleasePointerCapture(e.Pointer);
        PointerCaptureLost += (_, _) => Release();
        PointerEntered += (_, _) => { if (!tracking) Look("PointerOver"); };
        PointerExited += (_, _) => { if (!tracking) Look("Normal"); };
        Unloaded += (_, _) => Stop();
        Children.Add(slider);
    }
    public bool IsEnabled { set => slider.IsEnabled = value; }
    private void Look(string state) { if (slider.IsEnabled) VisualStateManager.GoToState(slider, state, true); }
    /// The knob is 18 wide and stays inside the track.
    private double Value(double x) => Math.Clamp((x - 9) / Math.Max(1, ActualWidth - 18), 0, 1) * last;
    private void Press(double x)
    {
        tracking = true;
        Look("Pressed");
        Point(Value(x));
    }
    private void Point(double wanted)
    {
        if (!glide.Point(wanted, last)) return;
        Changed?.Invoke(glide.Level, !tracking);
        if (!tracking) chosen = glide.Level;
        Start();
    }
    /// What a screen reader says about the level.
    public void Describe(string level) => AutomationProperties.SetHelpText(slider, level);
    public void Set(int level)
    {
        if (tracking || level == glide.Level) return;
        glide.Set(chosen = level);
        Start();
    }
    private void Release()
    {
        if (!tracking) return;
        tracking = false;
        Look("Normal");
        if (chosen == glide.Level) return;
        chosen = glide.Level;
        Changed?.Invoke(chosen, true);
    }
    private void Show()
    {
        own = true;
        slider.Value = glide.Shown;
        own = false;
    }
    private void Start()
    {
        if (Motion.Calm)
        {
            glide.Settle();
            Show();
            return;
        }
        if (moving) return;
        moving = true;
        before = Stopwatch.GetTimestamp();
        CompositionTarget.Rendering += Draw;
    }
    private void Stop()
    {
        if (moving) CompositionTarget.Rendering -= Draw;
        moving = false;
    }
    private void Draw(object? sender, object e)
    {
        var now = Stopwatch.GetTimestamp();
        glide.Move(Stopwatch.GetElapsedTime(before, now).TotalSeconds);
        before = now;
        Show();
        if (glide.Rests) Stop();
    }
#if TOUR
    internal Slider Knob => slider;
    internal void TourPress(double share) => Press(share * ActualWidth);
    internal void TourMove(double share) => Point(Value(share * ActualWidth));
    internal void TourRelease() => Release();
#endif
}