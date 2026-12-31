using System.Numerics;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics.Imaging;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// Light that travels around the composer: a long blue tail, an ice-blue crest, and the orange accent
/// from the dot of the StudyPal mark. Drawing it costs more than all the rest of a waiting window, so it
/// moves 30 times a second, not with each frame of the screen, and rests while another window is in use or
/// nothing has been touched for a while.
sealed partial class EdgeLight : Grid
{
    /// How far the light reaches outside the composer.
    public const double Reach = 30;
    private const int Side = 256;
    private readonly double radius;
    private readonly Compositor compositor = ElementCompositionPreview.GetElementVisual(new Border()).Compositor;
    private readonly SpriteVisual sprite;
    private readonly CompositionSurfaceBrush light;
    private static (LoadedImageSurface Light, LoadedImageSurface Ring)? pictures;
    private const double Round = 7.4;
    private const int Parts = 74, Steps = 3;
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(30);
    private readonly DispatcherQueueTimer waiting;
    private bool rests, tired;
    private List<double> turns = [];
    private ScalarKeyFrameAnimation? travel;
    private bool moves;
    /// How far around the light was when it came to rest.
    private float reached = 6f / Parts;

    public EdgeLight(double radius)
    {
        this.radius = radius;
        IsHitTestVisible = false;
        Margin = new(-Reach);
        sprite = compositor.CreateSpriteVisual();
        light = compositor.CreateSurfaceBrush();
        light.Stretch = CompositionStretch.None;
        (light.HorizontalAlignmentRatio, light.VerticalAlignmentRatio) = (0.5f, 0.5f);
        ElementCompositionPreview.SetElementChildVisual(this, sprite);
        SizeChanged += (_, _) => Place();
        void Watch(object sender, WindowActivatedEventArgs e)
        {
            rests = e.WindowActivationState == WindowActivationState.Deactivated;
            Rest();
        }
        waiting = DispatcherQueue.CreateTimer();
        (waiting.Interval, waiting.IsRepeating) = (Patience, false);
        waiting.Tick += (_, _) =>
        {
            tired = true;
            Rest();
        };
        void Touched(object sender, RoutedEventArgs e)
        {
            waiting.Start();
            if (!tired) return;
            tired = false;
            Rest();
        }
        var (moved, typed) = (new PointerEventHandler(Touched), new KeyEventHandler(Touched));
        this.Lives(() =>
        {
            App.Window.Activated += Watch;
            App.Window.Content.AddHandler(PointerMovedEvent, moved, true);
            App.Window.Content.AddHandler(KeyDownEvent, typed, true);
            waiting.Start();
        }, () =>
        {
            App.Window.Activated -= Watch;
            App.Window.Content.RemoveHandler(PointerMovedEvent, moved);
            App.Window.Content.RemoveHandler(KeyDownEvent, typed);
            waiting.Stop();
        });
        Loaded += async (_, _) =>
        {
            pictures ??= (await Surface(Light(), Side), await Surface(Ring(radius), RingSide(radius)));
            light.Surface = pictures.Value.Light;
            var ring = compositor.CreateSurfaceBrush(pictures.Value.Ring);
            ring.Stretch = CompositionStretch.Fill;
            // Only the straight parts of the outline grow with the field.
            var stretched = compositor.CreateNineGridBrush();
            stretched.Source = ring;
            stretched.SetInsets((float)(Reach + radius));
            var mask = compositor.CreateMaskBrush();
            (mask.Source, mask.Mask) = (light, stretched);
            sprite.Brush = mask;
            Place();
        };
    }
    private static int RingSide(double radius) => (int)(2 * (Reach + radius)) + 2;
    private static async Task<LoadedImageSurface> Surface(byte[] pixels, int side)
    {
        var data = await Pictures.Encode(BitmapEncoder.PngEncoderId, pixels, (uint)side, (uint)side);
        return LoadedImageSurface.StartLoadFromStream(new MemoryStream(data).AsRandomAccessStream());
    }
    private static void Paint(byte[] pixels, int at, double red, double green, double blue, double alpha)
    {
        (pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]) = ((byte)(blue * alpha), (byte)(green * alpha), (byte)(red * alpha), (byte)(255 * alpha));
    }
    /// The colours once around a centre, from the top.
    private static byte[] Light()
    {
        var pixels = new byte[Side * Side * 4];
        for (var y = 0; y < Side; y++)
            for (var x = 0; x < Side; x++)
            {
                var u = (Math.Atan2(x - Side / 2.0 + 0.5, Side / 2.0 - 0.5 - y) / (2 * Math.PI) + 1) % 1;
                double Lobe(double centre, double width)
                {
                    var d = (u - centre + 1.5) % 1 - 0.5;
                    return Math.Exp(-0.5 * d * d / (width * width));
                }
                double tail = Lobe(0.79, 0.18), crest = Lobe(0.975, 0.082), ember = Lobe(0.16, 0.055), tip = Lobe(0.15, 0.019);
                var (blue, ice, orange, gold) = (0.19 + 0.76 * tail, 0.82 * crest, 0.93 * ember, 0.34 * tip);
                var total = blue + ice + orange + gold;
                Paint(pixels, (y * Side + x) * 4, (blue * 57 + ice * 116 + orange * 255 + gold * 255) / total, (blue * 139 + ice * 216 + orange * 135 + gold * 194) / total,
                    (blue * 255 + ice * 255 + orange * 61 + gold * 119) / total, Math.Min(1, 0.095 + 0.47 * tail + 0.52 * crest + 0.63 * ember));
            }
        return pixels;
    }
    /// The soft outline that lets the light through.
    private static byte[] Ring(double radius)
    {
        var side = RingSide(radius);
        var (pixels, half) = (new byte[side * side * 4], side / 2.0);
        for (var y = 0; y < side; y++)
            for (var x = 0; x < side; x++)
            {
                // How far from the edge of a box with round corners.
                var (dx, dy) = (Math.Abs(x + 0.5 - half) - (half - Reach - radius), Math.Abs(y + 0.5 - half) - (half - Reach - radius));
                var d = Math.Sqrt(Math.Pow(Math.Max(dx, 0), 2) + Math.Pow(Math.Max(dy, 0), 2)) + Math.Min(Math.Max(dx, dy), 0) - radius;
                double Part(double height, double width) => height * Math.Exp(-0.5 * d * d / (width * width));
                var strength = d >= Reach ? 0 : Part(0.28, 1.05) + Part(0.41, 3.1) + Part(0.3, 9.3);
                Paint(pixels, (y * side + x) * 4, 255, 255, 255, strength);
            }
        return pixels;
    }

    private void Place()
    {
        var (w, h) = (ActualWidth, ActualHeight);
        if (w <= 2 * Reach || h <= 2 * Reach) return;
        sprite.Size = new((float)w, (float)h);
        light.CenterPoint = new((float)(w / 2), (float)(h / 2));
        light.Scale = new((float)(Math.Sqrt(w * w + h * h) / Side * 1.42));
        // Angles that move the light along the outline at an even pace, although it is much wider than high.
        var (width, height) = (w - 2 * Reach, h - 2 * Reach);
        turns = [];
        for (var i = 0; i <= Parts; i++)
        {
            var s = 2 * (width + height) * i / Parts;
            var (x, y) = s <= width ? (s - width / 2, -height / 2) : s <= width + height ? (width / 2, s - width - height / 2)
                : s <= 2 * width + height ? (width / 2 - (s - width - height), height / 2) : (-width / 2, height / 2 - (s - 2 * width - height));
            var angle = Math.Atan2(x, -y);
            while (i > 0 && angle < turns[^1] - 1e-9) angle += 2 * Math.PI;
            turns.Add(angle);
        }
        Stop();
        travel = null;
        if (Motion.Calm) return;
        travel = compositor.CreateScalarKeyFrameAnimation();
        for (var i = 0; i <= Parts; i++) travel.InsertKeyFrame((float)i / Parts, (float)turns[i], compositor.CreateStepEasingFunction(Steps));
        travel.Duration = TimeSpan.FromSeconds(Round);
        travel.IterationBehavior = AnimationIterationBehavior.Forever;
        Rest();
    }
    /// A paused animation would still have the window drawn with every frame of the screen, so there is none at rest.
    private void Stop()
    {
        if (moves && light.TryGetAnimationController("RotationAngle") is { } motion) reached = motion.Progress;
        moves = false;
        light.StopAnimation("RotationAngle");
        light.RotationAngle = (float)turns[Math.Clamp((int)(reached * Parts), 0, Parts)];
    }
    private void Rest()
    {
        if (travel is null || moves != (rests || tired)) return;
        if (moves)
        {
            Stop();
            return;
        }
        light.StartAnimation("RotationAngle", travel);
        moves = true;
        if (light.TryGetAnimationController("RotationAngle") is not { } motion) return;
        motion.Pause();
        motion.Progress = reached;
        motion.Resume();
    }
}