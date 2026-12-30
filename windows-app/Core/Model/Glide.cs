namespace StudyPal;

/// Where the knob of a slider with a few levels is. It rests only on a level, and glides to the next
/// one once the pointer is past the middle between them.
public sealed class Glide(int level)
{
    public int Level { get; private set; } = level;
    public double Shown { get; private set; } = level;
    private double speed;
    public bool Rests => Shown == Level && speed == 0;

    /// The pointer is at `wanted`. A little past the middle, so that a trembling hand does not send it
    /// to and fro. True when that is another level.
    public bool Point(double wanted, int last)
    {
        if (Math.Abs(wanted - Level) <= 0.55) return false;
        Level = Math.Clamp((int)Math.Round(wanted, MidpointRounding.AwayFromZero), 0, last);
        return true;
    }
    public void Set(int level) => Level = level;
    public void Settle() => (Shown, speed) = (Level, 0);
    /// A spring: quick away from the old level, then drawn onto the new one.
    public void Move(double seconds)
    {
        for (var left = Math.Min(seconds, 0.05); left > 0; left -= 0.004)
        {
            var step = Math.Min(left, 0.004);
            speed += ((Level - Shown) * 420 - speed * 33) * step;
            Shown += speed * step;
        }
        if (Math.Abs(Level - Shown) < 0.002 && Math.Abs(speed) < 0.02) Settle();
    }
}