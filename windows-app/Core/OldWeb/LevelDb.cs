using System.Buffers.Binary;
using System.Numerics;
using System.Runtime.InteropServices;

namespace StudyPal;

/// Files that are not what they should be.
public sealed class UnreadableException(string message, Exception? inner = null) : Exception(message, inner);

/// Reads the present values of a LevelDB folder, the format in which a browser keeps its storage.
/// Every file is copied into memory first; the folder itself is never changed or locked.
public static class LevelDb
{
    /// Keys are bytes, held as Latin-1 text so that they can be looked up.
    public static Dictionary<string, byte[]> Read(string folder)
    {
        try
        {
            var current = System.Text.Encoding.ASCII.GetString(Load(Path.Combine(folder, "CURRENT"))).Trim();
            if (!current.StartsWith("MANIFEST-", StringComparison.Ordinal)) throw new UnreadableException("no manifest");
            var (tables, firstLog, earlierLog) = Manifest(Load(Path.Combine(folder, Path.GetFileName(current))));
            Dictionary<string, (ulong Order, byte[]? Value)> latest = [];
            void Take(ReadOnlySpan<byte> key, ulong order, byte[]? value)
            {
                var name = System.Text.Encoding.Latin1.GetString(key);
                ref var held = ref CollectionsMarshal.GetValueRefOrAddDefault(latest, name, out var known);
                if (!known || order >= held.Order) held = (order, value);
            }
            foreach (var table in tables)
            {
                var file = Path.Combine(folder, $"{table:D6}.ldb");
                Table(Load(File.Exists(file) ? file : Path.ChangeExtension(file, ".sst")), Take);
            }
            // What was written last is only in the logs.
            foreach (var file in Directory.GetFiles(folder, "*.log").Order(StringComparer.Ordinal))
                if (ulong.TryParse(Path.GetFileNameWithoutExtension(file), out var number) && (number >= firstLog || number == earlierLog && number != 0))
                    foreach (var batch in Records(Load(file))) Batch(batch, Take);
            return latest.Where(p => p.Value.Value is not null).ToDictionary(p => p.Key, p => p.Value.Value!);
        }
        catch (Exception e) when (e is ArgumentException or IndexOutOfRangeException or OverflowException) { throw new UnreadableException("damaged storage", e); }
    }
    internal static byte[] Load(string file)
    {
        using var from = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
        var bytes = new byte[from.Length];
        return bytes[..from.ReadAtLeast(bytes, bytes.Length, throwOnEndOfStream: false)];
    }

    /// The tables in use, and the logs that are not part of a table yet.
    private static (SortedSet<ulong> Tables, ulong FirstLog, ulong EarlierLog) Manifest(byte[] file)
    {
        SortedSet<ulong> tables = [];
        ulong first = 0, earlier = 0;
        foreach (var record in Records(file))
        {
            var from = new Bytes(record);
            while (!from.Ended)
                switch (from.Number())
                {
                    case 1: from.Block(); break;
                    case 2: first = from.Number(); break;
                    case 3 or 4: from.Number(); break;
                    case 5: from.Number(); from.Block(); break;
                    case 6: from.Number(); tables.Remove(from.Number()); break;
                    case 7:
                        from.Number();
                        tables.Add(from.Number());
                        from.Number(); from.Block(); from.Block();
                        break;
                    case 9: earlier = from.Number(); break;
                    default: throw new UnreadableException("unknown entry in the manifest");
                }
        }
        return (tables, first, earlier);
    }

    /// The records of a log. It may end in the middle of one, when the program was cut off.
    private static List<byte[]> Records(byte[] file)
    {
        const int block = 32768;
        List<byte[]> records = [];
        List<byte> open = [];
        for (var at = 0; at + 7 <= file.Length;)
        {
            var room = block - at % block;
            if (room < 7)
            {
                at += room;
                continue;
            }
            var (length, kind) = (BinaryPrimitives.ReadUInt16LittleEndian(file.AsSpan(at + 4)), file[at + 6]);
            // Space that was reserved and never used.
            if (kind == 0 && length == 0)
            {
                at += room;
                continue;
            }
            if (length + 7 > room || at + 7 + length > file.Length || !Whole(file.AsSpan(at + 6, length + 1), file.AsSpan(at))) break;
            var part = file.AsSpan(at + 7, length);
            if (kind is 1 or 2) open.Clear();
            open.AddRange(part);
            if (kind is 1 or 4)
            {
                records.Add([.. open]);
                open.Clear();
            }
            at += 7 + length;
        }
        return records;
    }
    private delegate void Taker(ReadOnlySpan<byte> key, ulong order, byte[]? value);
    private static void Batch(byte[] record, Taker take)
    {
        var from = new Bytes(record);
        var order = BinaryPrimitives.ReadUInt64LittleEndian(from.Take(8));
        var count = BinaryPrimitives.ReadUInt32LittleEndian(from.Take(4));
        for (var i = 0u; i < count; i++)
        {
            var written = from.Byte() == 1;
            var key = from.Block();
            take(key, order + i, written ? from.Block().ToArray() : null);
        }
    }
    private static void Table(byte[] file, Taker take)
    {
        var foot = new Bytes(file.AsSpan(file.Length - 48));
        if (BinaryPrimitives.ReadUInt64LittleEndian(file.AsSpan(file.Length - 8)) != 0xdb4775248b80fb57) throw new UnreadableException("not a table");
        foot.Number(); foot.Number();
        foreach (var (_, handle) in Entries(Part(file, foot.Number(), foot.Number())))
        {
            var place = new Bytes(handle);
            foreach (var (key, value) in Entries(Part(file, place.Number(), place.Number())))
            {
                var mark = BinaryPrimitives.ReadUInt64LittleEndian(key.AsSpan(key.Length - 8));
                take(key.AsSpan(0, key.Length - 8), mark >> 8, (mark & 255) == 1 ? value : null);
            }
        }
    }
    private static byte[] Part(byte[] file, ulong start, ulong size)
    {
        var (at, length) = (checked((int)start), checked((int)size));
        if (!Whole(file.AsSpan(at, length + 1), file.AsSpan(at + length + 1))) throw new UnreadableException("damaged table");
        return file[at + length] switch
        {
            0 => file[at..(at + length)],
            1 => Snappy(file.AsSpan(at, length)),
            _ => throw new UnreadableException("unknown compression"),
        };
    }
    private static List<(byte[] Key, byte[] Value)> Entries(byte[] block)
    {
        var restarts = BinaryPrimitives.ReadInt32LittleEndian(block.AsSpan(block.Length - 4));
        var from = new Bytes(block.AsSpan(0, checked(block.Length - 4 - restarts * 4)));
        List<(byte[], byte[])> entries = [];
        byte[] key = [];
        while (!from.Ended)
        {
            var (shared, own, size) = ((int)from.Number(), (int)from.Number(), (int)from.Number());
            key = [.. key.AsSpan(0, shared), .. from.Take(own)];
            entries.Add((key, from.Take(size).ToArray()));
        }
        return entries;
    }

    /// Compares a CRC-32C, stored turned around as LevelDB does.
    private static bool Whole(ReadOnlySpan<byte> bytes, ReadOnlySpan<byte> stored)
    {
        var crc = uint.MaxValue;
        for (; bytes.Length >= 8; bytes = bytes[8..]) crc = BitOperations.Crc32C(crc, BinaryPrimitives.ReadUInt64LittleEndian(bytes));
        foreach (var one in bytes) crc = BitOperations.Crc32C(crc, one);
        return BitOperations.RotateRight(~crc, 15) + 0xa282ead8 == BinaryPrimitives.ReadUInt32LittleEndian(stored);
    }

    /// The compression of these files.
    internal static byte[] Snappy(ReadOnlySpan<byte> packed)
    {
        var from = new Bytes(packed);
        var size = from.Number();
        // At most 64 bytes come out of three.
        if (size > (ulong)packed.Length * 32) throw new UnreadableException("damaged compression");
        var result = new byte[size];
        var at = 0;
        while (!from.Ended)
        {
            int tag = from.Byte(), length = (tag >> 2) + 1, back;
            switch (tag & 3)
            {
                case 0:
                    if (length > 60)
                    {
                        var more = from.Take(length - 60);
                        length = 0;
                        for (var i = more.Length - 1; i >= 0; i--) length = length << 8 | more[i];
                        length++;
                    }
                    from.Take(length).CopyTo(result.AsSpan(at));
                    at += length;
                    continue;
                case 1:
                    length = (tag >> 2 & 7) + 4;
                    back = tag >> 5 << 8 | from.Byte();
                    break;
                case 2: back = BinaryPrimitives.ReadUInt16LittleEndian(from.Take(2)); break;
                default: back = BinaryPrimitives.ReadInt32LittleEndian(from.Take(4)); break;
            }
            if (back <= 0 || back > at) throw new UnreadableException("damaged compression");
            // Byte by byte: a copy may repeat what it has just written.
            for (var end = at + length; at < end; at++) result[at] = result[at - back];
        }
        return at == result.Length ? result : throw new UnreadableException("damaged compression");
    }
}

/// Reads along some bytes. Going past the end throws.
internal ref struct Bytes(ReadOnlySpan<byte> all)
{
    private readonly ReadOnlySpan<byte> all = all;
    public int At { get; private set; }
    public readonly bool Ended => At >= all.Length;
    public readonly ReadOnlySpan<byte> Rest => all[At..];
    public readonly byte Peek => all[At];
    public byte Byte() => all[At++];
    public ReadOnlySpan<byte> Take(int count)
    {
        var part = all.Slice(At, count);
        At += count;
        return part;
    }
    /// Seven bits a byte, the lowest first.
    public ulong Number()
    {
        ulong value = 0;
        for (var shift = 0; shift < 64; shift += 7)
        {
            var next = Byte();
            value |= (ulong)(next & 127) << shift;
            if (next < 128) return value;
        }
        throw new UnreadableException("damaged number");
    }
    public ReadOnlySpan<byte> Block() => Take(checked((int)Number()));
}
