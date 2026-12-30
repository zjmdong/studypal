using System.Collections.Concurrent;
using System.Runtime.InteropServices;

namespace StudyPal;

/// The default output device, through the oldest and smallest sound interface of Windows. It takes any
/// sample rate and moves to another default device by itself. Opening a device can take a moment, so
/// everything happens on a thread of its own, which ends when nothing is played for a while.
public sealed unsafe partial class WaveSpeaker : ISpeaker
{
    private sealed record Piece(int Rate, byte[] Samples, Action<bool> Ended, int Run);
    private sealed record Sent(Piece Piece, nint Header, nint Data);
    private readonly ConcurrentQueue<Piece> wanted = [];
    private readonly AutoResetEvent wake = new(false);
    private readonly SynchronizationContext queue = SynchronizationContext.Current ?? throw new InvalidOperationException("The speaker needs a thread with a queue.");
    private readonly Lock gate = new();
    private Thread? thread;
    private volatile int run;

    public double Latency => 40;

    public void Play(int rate, byte[] samples, Action<bool> ended)
    {
        wanted.Enqueue(new(rate, samples, ended, run));
        lock (gate)
        {
            if (thread is null)
            {
                thread = new(Work) { IsBackground = true, Name = "speech" };
                thread.Start();
            }
        }
        wake.Set();
    }
    public void Stop()
    {
        run++;
        wake.Set();
    }

    private void Work()
    {
        nint device = 0;
        int rate = 0, mine = run;
        Queue<Sent> sent = [];
        while (true)
        {
            var idle = !wake.WaitOne(device == 0 ? 2000 : 200);
            if (mine != run)
            {
                mine = run;
                Close();
            }
            // The device sets the same event when a piece has ended.
            while (sent.TryPeek(out var first) && ((WaveHeader*)first.Header)->Flags.HasFlag(HeaderFlags.Done))
            {
                Release(sent.Dequeue());
                Tell(first.Piece, true);
            }
            while (wanted.TryPeek(out var next))
            {
                if (next.Run != run)
                {
                    wanted.TryDequeue(out _);
                    continue;
                }
                if (device != 0 && rate != next.Rate)
                {
                    // Another speed begins after what is still playing.
                    if (sent.Count > 0) break;
                    Close();
                }
                wanted.TryDequeue(out _);
                if (device == 0)
                {
                    rate = next.Rate;
                    var format = new WaveFormat { Tag = 1, Channels = 1, Rate = rate, BytesPerSecond = rate * 2, BlockAlign = 2, Bits = 16 };
                    if (waveOutOpen(out device, uint.MaxValue, format, wake.SafeWaitHandle.DangerousGetHandle(), 0, 0x50000) != 0) device = 0;
                }
                if (device == 0 || !Write(next)) Tell(next, false);
            }
            if (!idle || device != 0) continue;
            lock (gate)
            {
                if (!wanted.IsEmpty) continue;
                thread = null;
                return;
            }
        }

        bool Write(Piece piece)
        {
            var data = Marshal.AllocHGlobal(piece.Samples.Length);
            Marshal.Copy(piece.Samples, 0, data, piece.Samples.Length);
            var header = Marshal.AllocHGlobal(sizeof(WaveHeader));
            *(WaveHeader*)header = new() { Data = data, Length = piece.Samples.Length };
            var one = new Sent(piece, header, data);
            if (waveOutPrepareHeader(device, header, sizeof(WaveHeader)) == 0 && waveOutWrite(device, header, sizeof(WaveHeader)) == 0)
            {
                sent.Enqueue(one);
                return true;
            }
            Release(one);
            return false;
        }
        void Release(Sent one)
        {
            _ = waveOutUnprepareHeader(device, one.Header, sizeof(WaveHeader));
            Marshal.FreeHGlobal(one.Header);
            Marshal.FreeHGlobal(one.Data);
        }
        void Close()
        {
            if (device == 0) return;
            _ = waveOutReset(device);
            while (sent.TryDequeue(out var one)) Release(one);
            _ = waveOutClose(device);
            device = 0;
        }
        void Tell(Piece piece, bool ok) => queue.Post(_ => piece.Ended(ok), null);
    }

    [Flags] private enum HeaderFlags { Done = 1 }
    [StructLayout(LayoutKind.Sequential, Pack = 1)] private struct WaveFormat { public short Tag, Channels; public int Rate, BytesPerSecond; public short BlockAlign, Bits, Extra; }
#pragma warning disable CS0649 // Windows fills some of these in.
    private struct WaveHeader { public nint Data; public int Length, Recorded; public nint User; public HeaderFlags Flags; public int Loops; public nint Next, Reserved; }
#pragma warning restore CS0649
    [LibraryImport("winmm.dll")] private static partial int waveOutOpen(out nint device, uint id, in WaveFormat format, nint wake, nint instance, uint flags);
    [LibraryImport("winmm.dll")] private static partial int waveOutPrepareHeader(nint device, nint header, int size);
    [LibraryImport("winmm.dll")] private static partial int waveOutUnprepareHeader(nint device, nint header, int size);
    [LibraryImport("winmm.dll")] private static partial int waveOutWrite(nint device, nint header, int size);
    [LibraryImport("winmm.dll")] private static partial int waveOutReset(nint device);
    [LibraryImport("winmm.dll")] private static partial int waveOutClose(nint device);
}