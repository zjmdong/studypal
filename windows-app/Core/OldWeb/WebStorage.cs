using System.Buffers.Binary;
using System.Text;
using System.Text.Json.Nodes;

namespace StudyPal;

/// What the web interface kept in its browser's storage, read from the files. No browser runs for
/// it, and the old data stays where it is.
public sealed class WebStorage(string profile)
{
    private const string Origin = "http://tauri.localhost";

    /// Everything in localStorage.
    public Dictionary<string, string> Items()
    {
        var folder = Path.Combine(profile, "Local Storage", "leveldb");
        if (!Directory.Exists(folder)) return [];
        var prefix = "_" + Origin + "\0";
        return LevelDb.Read(folder).Where(p => p.Key.StartsWith(prefix, StringComparison.Ordinal))
            .ToDictionary(p => Text(Encoding.Latin1.GetBytes(p.Key[prefix.Length..])), p => Text(p.Value));
    }
    /// The first byte says how the text is written.
    private static string Text(ReadOnlySpan<byte> bytes) => bytes.IsEmpty ? "" : bytes[0] switch
    {
        0 => Encoding.Unicode.GetString(bytes[1..]),
        1 => Encoding.Latin1.GetString(bytes[1..]),
        _ => throw new UnreadableException("unknown text"),
    };

    private string Files => Path.Combine(profile, "IndexedDB", Origin.Replace("://", "_") + "_0.indexeddb.");
    private Dictionary<string, byte[]>? records;

    /// An attachment by its id: a record of the only database there was. Null when it is not there
    /// or cannot be understood.
    public JsonNode? File(string id)
    {
        if (records is null)
        {
            var folder = Files + "leveldb";
            records = Directory.Exists(folder) ? LevelDb.Read(folder) : [];
        }
        // Text of n letters is written as 1, n and the letters. Before it stand the numbers of the
        // database, the object store and the index, where 1 is the data and 3 the outside files.
        List<byte> end = [1];
        for (var n = id.Length; ; n >>= 7)
        {
            end.Add((byte)(n < 128 ? n : n & 127 | 128));
            if (n < 128) break;
        }
        end.AddRange(Encoding.BigEndianUnicode.GetBytes(id));
        var key = Encoding.Latin1.GetString([.. end]);
        foreach (var (name, value) in records)
        {
            if (!name.EndsWith(key, StringComparison.Ordinal)) continue;
            var sizes = name[0];
            var (database, store, index) = ((sizes >> 5) + 1, (sizes >> 2 & 7) + 1, (sizes & 3) + 1);
            var head = 1 + database + store + index;
            if (name.Length != head + key.Length || index != 1 || name[head - 1] != 1) continue;
            try
            {
                var from = new Bytes(value);
                from.Number();
                return Record(from.Rest, () => Outside(name[1..(1 + database)], records.GetValueOrDefault(name[..(head - 1)] + '\u0003' + key)));
            }
            catch (Exception e) when (e is UnreadableException or ArgumentException or IndexOutOfRangeException or OverflowException or FileNotFoundException or DirectoryNotFoundException) { return null; }
        }
        return null;
    }
    /// A large record lies in a file of its own.
    private byte[] Outside(string database, byte[]? entry)
    {
        if (entry is null) throw new UnreadableException("no file");
        var from = new Bytes(entry);
        from.Byte();
        var number = from.Number();
        var folder = 0ul;
        for (var i = database.Length - 1; i >= 0; i--) folder = folder << 8 | database[i];
        return LevelDb.Load(Path.Combine(Files + "blob", folder.ToString("x"), (number >> 8 & 255).ToString("x2"), number.ToString("x")));
    }

    private const byte Version = 0xff;
    private static JsonNode? Record(ReadOnlySpan<byte> bytes, Func<byte[]> outside)
    {
        // Around the value there may be a note that it is elsewhere, or packed.
        for (var i = 0; bytes.Length > 3 && bytes[0] == Version && bytes[1] == 0x11 && bytes[2] is 1 or 2 && i < 3; i++)
            bytes = bytes[2] == 1 ? outside() : LevelDb.Snappy(bytes[3..]);
        var from = new Bytes(bytes);
        // The browser's own header, then the one of the script engine.
        while (from.Peek is Version or 0xfe)
            if (from.Byte() == Version) from.Number(); else from.Take(12);
        return Value(ref from, 0);
    }
    /// A value in the script engine's own notation, as far as an attachment needs it.
    private static JsonNode? Value(ref Bytes from, int depth)
    {
        if (depth > 8) throw new UnreadableException("too deep");
        while (from.Peek == 0) from.Byte();
        var kind = (char)from.Byte();
        switch (kind)
        {
            case '"': return Encoding.Latin1.GetString(from.Block());
            case 'c': return Encoding.Unicode.GetString(from.Block());
            case 'S': return Encoding.UTF8.GetString(from.Block());
            case 'T': return true;
            case 'F': return false;
            case '_' or '0' or '-': return null;
            case 'I':
                var turned = from.Number();
                return (double)((long)(turned >> 1) ^ -(long)(turned & 1));
            case 'U': return (double)from.Number();
            case 'N': return BinaryPrimitives.ReadDoubleLittleEndian(from.Take(8));
            case 'A':
                var count = from.Number();
                JsonArray list = [];
                for (var i = 0ul; i < count; i++) list.Add(Value(ref from, depth + 1));
                if (from.Byte() != '$') throw new UnreadableException("unexpected list");
                from.Number(); from.Number();
                return list;
            case 'o':
                JsonObject found = [];
                while (from.Peek != '{')
                {
                    var name = Value(ref from, depth + 1).Text() ?? throw new UnreadableException("unexpected name");
                    found[name] = Value(ref from, depth + 1);
                }
                from.Byte(); from.Number();
                return found;
            default: throw new UnreadableException("unknown value");
        }
    }
}
