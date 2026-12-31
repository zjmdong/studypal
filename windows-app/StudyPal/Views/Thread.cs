using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Foundation;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// The messages of a conversation, one below the other. While the window changes its width only those in
/// view and near it are laid out again each time. The others follow a moment later, a few at a time, and
/// what is in view stays where it is.
sealed partial class Thread : Panel
{
    private const double Gap = 24;
    private const int Few = 6;
    private readonly ScrollViewer scroll;
    private readonly ScrollFollower follower;
    private readonly DispatcherQueueTimer calm;
    private readonly Dictionary<UIElement, Place> places = [];
    private double width;
    private sealed class Place
    {
        /// The width it was laid out for, and where it is now.
        public double Width, Top, Height;
    }

    public Thread(ScrollViewer scroll, ScrollFollower follower)
    {
        (this.scroll, this.follower) = (scroll, follower);
        calm = DispatcherQueue.CreateTimer();
        calm.Tick += (_, _) => Follow();
        Unloaded += (_, _) => calm.Stop();
    }
    protected override Size MeasureOverride(Size room)
    {
        width = room.Width;
        var (top, bottom) = (scroll.VerticalOffset - scroll.ViewportHeight, scroll.VerticalOffset + 2 * scroll.ViewportHeight);
        var (height, late) = (0.0, false);
        foreach (var child in Children)
        {
            var known = places.TryGetValue(child, out var place);
            if (place is null) places[child] = place = new();
            var far = known && scroll.ViewportHeight > 0 && (place.Top + place.Height < top || place.Top > bottom);
            if (!far) place.Width = width;
            late |= place.Width != width;
            // Without a change this costs nothing.
            child.Measure(new(place.Width, double.PositiveInfinity));
            place.Height = child.DesiredSize.Height;
            height += place.Height + Gap;
        }
        if (places.Count > Children.Count) foreach (var gone in places.Keys.Except(Children).ToList()) places.Remove(gone);
        if (late)
        {
            calm.Interval = TimeSpan.FromMilliseconds(180);
            calm.Start();
        }
        return new(room.Width, Math.Max(0, height - Gap));
    }
    protected override Size ArrangeOverride(Size room)
    {
        var top = 0.0;
        foreach (var child in Children)
        {
            var place = places[child];
            place.Top = top;
            child.Arrange(new(0, top, place.Width == width ? room.Width : place.Width, place.Height));
            top += place.Height + Gap;
        }
        return room;
    }
    /// The window rests. The next few get their width, those nearest to the view first.
    private void Follow()
    {
        var at = scroll.VerticalOffset;
        var late = Children.Select(child => (Child: child, Place: places.GetValueOrDefault(child))).Where(pair => pair.Place is not null && pair.Place.Width != width).OrderBy(pair => Math.Abs(pair.Place!.Top - at)).ToList();
        if (late.Count <= Few) calm.Stop(); else calm.Interval = TimeSpan.FromMilliseconds(16);
        Lay(late.Take(Few).Select(pair => pair.Place!));
    }
    /// Now, for a place that has to be exact.
    public void Settle()
    {
        calm.Stop();
        Lay(places.Values.Where(place => place.Width != width));
    }
    private void Lay(IEnumerable<Place> late)
    {
        var at = scroll.VerticalOffset;
        var first = places.Values.Where(place => place.Top + place.Height > at).MinBy(place => place.Top);
        var before = first?.Top;
        foreach (var place in late.ToList()) place.Width = width;
        InvalidateMeasure();
        UpdateLayout();
        if (first is null || follower.Follows || Math.Abs(first.Top - before!.Value) < 0.5) return;
        scroll.ChangeView(null, at + first.Top - before.Value, null, true);
    }
}