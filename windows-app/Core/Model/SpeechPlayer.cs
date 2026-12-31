using System.Buffers.Binary;

namespace StudyPal;

/// Something that makes samples audible: 16 bits, one channel. Pieces are played in their order.
public interface ISpeaker
{
    /// Milliseconds from handing over a piece to hearing it, when nothing waits before it.
    double Latency { get; }
    /// `ended` runs on the thread that called, with false when the piece could not be played.
    void Play(int rate, byte[] samples, Action<bool> ended);
    /// Silent at once, and the device is free. Pieces that were cut off do not end.
    void Stop();
}

/// Plays speech as it arrives: 16-bit mono samples at 24 kHz, in packets of any length.
public sealed class SpeechPlayer(ISpeaker speaker)
{
    private const int Rate = 24_000, Piece = 12_000;
    private readonly List<byte> waiting = [];
    private readonly Queue<int> scheduled = [];
    private byte? carry;
    private Action? drained;
    /// Pieces of an earlier voice still report that they ended.
    private int run;
    private double pace = 1, volume = 1;

    public bool Active { get; private set; }
    /// The voice starts, or falls silent.
    public event Action? Changed;
    private void SetActive(bool active)
    {
        if (Active == active) return;
        Active = active;
        Changed?.Invoke();
    }

    /// Returns the milliseconds until these samples are heard.
    public double Play(string encoded, string emotion, double rate, double volume)
    {
        byte[] bytes = [.. carry is { } half ? new[] { half } : [], .. Convert.FromBase64String(encoded)];
        carry = bytes.Length % 2 == 1 ? bytes[^1] : null;
        var whole = bytes.Length / 2 * 2;
        if (whole == 0) return 0;
        var ahead = waiting.Count / 2 + scheduled.Sum();
        waiting.AddRange(bytes.AsSpan(0, whole));
        // Speed and pitch change together, like a tape.
        pace = rate * (emotion == "轻快" ? 1.07 : emotion == "沉稳" ? 0.94 : 1);
        this.volume = volume / 100;
        SetActive(true);
        Feed();
        return ahead * 1000.0 / Rate / pace + speaker.Latency;
    }
    /// Only a few seconds are handed to the audio system at a time.
    private void Feed()
    {
        while (waiting.Count > 0 && scheduled.Count < 7)
        {
            var count = Math.Min(waiting.Count / 2, Piece);
            var samples = new byte[count * 2];
            waiting.CopyTo(0, samples, 0, samples.Length);
            waiting.RemoveRange(0, samples.Length);
            for (var i = 0; i < samples.Length; i += 2)
                BinaryPrimitives.WriteInt16LittleEndian(samples.AsSpan(i), (short)Math.Round(BinaryPrimitives.ReadInt16LittleEndian(samples.AsSpan(i)) * volume));
            scheduled.Enqueue(count);
            var mine = run;
            speaker.Play((int)Math.Round(Rate * pace), samples, ok =>
            {
                if (mine != run) return;
                if (!ok)
                {
                    // Nothing can be heard. The answer goes on without its voice.
                    Stop(notify: true);
                    return;
                }
                scheduled.Dequeue();
                Feed();
                Drain();
            });
        }
    }
    /// Two rising notes: StudyPal heard its name.
    public void Chime(double volume)
    {
        if (volume <= 0) return;
        var samples = new byte[Rate * 12 / 100 * 2];
        var (phase, loud) = (0.0, 0.09 * volume / 100);
        for (var i = 0; i < samples.Length / 2; i++)
        {
            var t = (double)i / Rate;
            phase += 2 * Math.PI * 680 * Math.Pow(925.0 / 680, Math.Min(1, t / 0.08)) / Rate;
            var gain = t < 0.012 ? 0.0001 * Math.Pow(loud / 0.0001, t / 0.012) : loud * Math.Pow(0.0001 / loud, Math.Min(1, (t - 0.012) / 0.103));
            BinaryPrimitives.WriteInt16LittleEndian(samples.AsSpan(i * 2), (short)(Math.Sin(phase) * gain * short.MaxValue));
        }
        speaker.Play(Rate, samples, _ => { });
    }
    /// Runs `work` once everything received so far has been heard.
    public void Finished(Action work)
    {
        drained = work;
        Drain();
    }
    private void Drain()
    {
        if (scheduled.Count > 0 || waiting.Count > 0) return;
        Stop(notify: true);
    }
    public void Stop(bool notify = false)
    {
        var (done, playing) = (drained, Active);
        drained = null;
        run++;
        scheduled.Clear();
        waiting.Clear();
        carry = null;
        if (playing) speaker.Stop();
        SetActive(false);
        if (notify) done?.Invoke();
    }
}