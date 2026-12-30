using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace StudyPal;

/// What a callback carries.
public enum PacketKind : uint { Reply = 0, Failed = 1, Event = 2, Channel = 3, Bytes = 4 }

/// The way to a backend. Tests have one of their own.
public interface ITransport
{
    /// `receive` may be called from any thread.
    void Start(string identifier, string version, Action<PacketKind, ulong, byte[]> receive);
    void Invoke(ulong id, string command, string arguments);
    /// Closes the capture process and finishes memory work. Takes a moment, so not on the interface thread.
    void Stop();
}

/// The Rust backend inside this process: src/native_host.rs, built as a library.
public sealed unsafe partial class NativeTransport : ITransport
{
    private const string Library = "studypal_mac";
    private static Action<PacketKind, ulong, byte[]>? receiver;

    public void Start(string identifier, string version, Action<PacketKind, ulong, byte[]> receive)
    {
        receiver = receive;
        studypal_start(identifier, version, &Receive);
    }
    public void Invoke(ulong id, string command, string arguments) => studypal_invoke(id, command, arguments);
    public void Stop() => studypal_stop();

    /// The capture process: the app runs its own executable with `--sensors`. The capture code
    /// expects a thread without a single-threaded apartment.
    public static int Sensors()
    {
        int code = 1;
        var thread = new Thread(() => code = studypal_sensors(), 8 << 20);
        thread.Start();
        thread.Join();
        return code;
    }

    // A static function: there is no delegate that could be collected. The data is only valid during the call.
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    private static void Receive(uint kind, ulong id, byte* data, nuint length) =>
        receiver?.Invoke((PacketKind)kind, id, new ReadOnlySpan<byte>(data, checked((int)length)).ToArray());

    [LibraryImport(Library, StringMarshalling = StringMarshalling.Utf8)]
    private static partial void studypal_start(string identifier, string version, delegate* unmanaged[Cdecl]<uint, ulong, byte*, nuint, void> callback);
    [LibraryImport(Library, StringMarshalling = StringMarshalling.Utf8)]
    private static partial void studypal_invoke(ulong id, string name, string arguments);
    [LibraryImport(Library)] private static partial int studypal_sensors();
    [LibraryImport(Library)] private static partial void studypal_stop();
}
