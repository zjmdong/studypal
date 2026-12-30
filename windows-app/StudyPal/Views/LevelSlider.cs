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

/// The system's slider with a few levels, whose knob glides from one to the next.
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
            // The slider has gone to the pointer already. Before it is drawn, the knob goes back to its own place.
            var changed = glide.Point(e.NewValue, last);
            Show();
            if (!changed) return;
            Changed?.Invoke(glide.Level, !tracking);
            if (!tracking) chosen = glide.Level;
            Start();
        };
        slider.AddHandler(PointerPressedEvent, new PointerEventHandler((_, _) => tracking = true), true);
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
        // The slider takes the pointer, so the end of a drag shows as its loss.
        slider.AddHandler(PointerCaptureLostEvent, new PointerEventHandler((_, _) => Release()), true);
        slider.AddHandler(PointerReleasedEvent, new PointerEventHandler((_, _) => Release()), true);
        Unloaded += (_, _) => Stop();
        Children.Add(slider);
    }
    public bool IsEnabled { set => slider.IsEnabled = value; }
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
    internal double Shown => glide.Shown;
#endif
}