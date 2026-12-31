#:property TargetFramework=net10.0-windows
#:property UseWPF=true
#:property AllowUnsafeBlocks=true
#:property PublishAot=false
#:property Nullable=enable
// Makes the two fonts of the interface: the icons named in icons.txt, and Bricolage Grotesque in the form
// that Windows can use, from the one of the released app. Run it with `dotnet run windows-app/fonts.cs`.
using System.Buffers.Binary;
using System.IO;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows;
using System.Windows.Media;

var here = Folder();
var assets = Path.Combine(here, "StudyPal", "Assets");
File.WriteAllBytes(Path.Combine(assets, "StudyPalIcons.ttf"), Icons.Font(File.ReadAllLines(Path.Combine(here, "icons.txt")), File.ReadAllLines(Path.Combine(here, "..", "icons", "interface-outlines.txt"))));
File.WriteAllBytes(Path.Combine(assets, "BricolageGrotesque.ttf"), Unpack.Run(File.ReadAllBytes(Path.Combine(here, "..", "frontend", "fonts", "BricolageGrotesque.woff2"))));
foreach (var name in new[] { "StudyPalIcons.ttf", "BricolageGrotesque.ttf" }) Console.WriteLine($"{name} {new FileInfo(Path.Combine(assets, name)).Length:N0} bytes");
static string Folder([CallerFilePath] string file = "") => Path.GetDirectoryName(file)!;

/// A TrueType font with nothing but outlines.
static class Icons
{
    private const int Em = 2048;
    /// The outlines keep some room on their field. In the font they fill it, and none reaches beyond the line.
    private const double Scale = Em / 24.0 * 1.08;

    /// `lines` has a code and a name in each line, `drawings` a name and an outline to fill.
    public static byte[] Font(string[] lines, string[] drawings)
    {
        static IEnumerable<string[]> Read(string[] lines) => lines.Where(line => line.Length > 0 && line[0] != '#').Select(line => line.Split(' ', 2));
        var outlines = Read(drawings).ToDictionary(parts => parts[0], parts => parts[1]);
        List<(int Code, byte[] Outline, int Points, int Contours, short[] Box)> glyphs = [(0, [], 0, 0, new short[4])];
        foreach (var parts in Read(lines).OrderBy(parts => parts[0], StringComparer.Ordinal))
        {
            // On screen a missing icon is only an empty place.
            if (!outlines.TryGetValue(parts[1], out var outline)) throw new InvalidDataException($"{parts[0]}: there is no icon named {parts[1]}");
            glyphs.Add(Glyph(Convert.ToInt32(parts[0], 16), outline));
        }
        var (glyf, loca) = (new Data(), new Data());
        foreach (var glyph in glyphs)
        {
            loca.U32((uint)glyf.Length);
            glyf.Add(glyph.Outline);
            while (glyf.Length % 4 != 0) glyf.U8(0);
        }
        loca.U32((uint)glyf.Length);
        short Most(int i) => glyphs.Max(glyph => glyph.Box[i]);
        short Least(int i) => glyphs.Min(glyph => glyph.Box[i]);
        // As high as the text around it: the field is the whole line.
        const int up = Em * 7 / 8, down = Em / 8;
        var head = new Data().U32(0x10000).U32(0x10000).U32(0).U32(0x5F0F3CF5).U16(0x000B).U16(Em).U64(0).U64(0).U16(Least(0)).U16(Least(1)).U16(Most(2)).U16(Most(3)).U16(0).U16(8).U16(2).U16(1).U16(0);
        var hhea = new Data().U32(0x10000).U16(up).U16(-down).U16(0).U16(Em).U16(Least(0)).U16(0).U16(Most(2)).U16(1).U16(0).U16(0).U64(0).U16(0).U16(glyphs.Count);
        var maxp = new Data().U32(0x10000).U16(glyphs.Count).U16(glyphs.Max(glyph => glyph.Points)).U16(glyphs.Max(glyph => glyph.Contours)).U16(0).U16(0).U16(1);
        for (var i = 0; i < 8; i++) maxp.U16(0);
        var hmtx = new Data();
        foreach (var glyph in glyphs) hmtx.U16(Em).U16(glyph.Box[0]);
        // One segment for each code.
        var codes = glyphs.Skip(1).Select((glyph, i) => (glyph.Code, Index: i + 1)).ToList();
        var count = codes.Count + 1;
        var search = 2 * (int)Math.Pow(2, Math.Floor(Math.Log2(count)));
        var map = new Data().U16(4).U16(16 + count * 8).U16(0).U16(count * 2).U16(search).U16((int)Math.Log2(search / 2)).U16(count * 2 - search);
        foreach (var (code, _) in codes) map.U16(code);
        map.U16(0xFFFF).U16(0);
        foreach (var (code, _) in codes) map.U16(code);
        map.U16(0xFFFF);
        foreach (var (code, index) in codes) map.U16(index - code);
        map.U16(1);
        for (var i = 0; i < count; i++) map.U16(0);
        var cmap = new Data().U16(0).U16(1).U16(3).U16(1).U32(12).Add(map.Bytes);
        var os2 = new Data().U16(4).U16(Em).U16(400).U16(5).U16(0).U16(1000).U16(1000).U16(0).U16(140).U16(1000).U16(1000).U16(0).U16(480).U16(100).U16(500).U16(0);
        for (var i = 0; i < 10; i++) os2.U8(0);
        os2.U32(0).U32(1u << 28).U32(0).U32(0).Add("SPAL"u8.ToArray()).U16(0x40).U16(codes[0].Code).U16(codes[^1].Code).U16(up).U16(-down).U16(0).U16(up).U16(down).U32(1).U32(0).U16(1000).U16(1400).U16(0).U16(32).U16(1);
        string[] words = ["", "StudyPal Icons", "Regular", "StudyPal Icons 1", "StudyPal Icons", "Version 1.0", "StudyPalIcons-Regular"];
        var (name, text) = (new Data().U16(0).U16(words.Length - 1).U16(6 + 12 * (words.Length - 1)), new Data());
        for (var i = 1; i < words.Length; i++)
        {
            var bytes = Encoding.BigEndianUnicode.GetBytes(words[i]);
            name.U16(3).U16(1).U16(0x409).U16(i).U16(bytes.Length).U16(text.Length);
            text.Add(bytes);
        }
        name.Add(text.Bytes);
        var post = new Data().U32(0x30000).U32(0).U16(-200).U16(100).U32(0).U64(0).U64(0);
        return Bind(new() { ["OS/2"] = os2, ["cmap"] = cmap, ["glyf"] = glyf, ["head"] = head, ["hhea"] = hhea, ["hmtx"] = hmtx, ["loca"] = loca, ["maxp"] = maxp, ["name"] = name, ["post"] = post });
    }

    private static (int, byte[], int, int, short[]) Glyph(int code, string outline)
    {
        var flat = Geometry.Parse("F1 " + outline).GetOutlinedPathGeometry(0.002, ToleranceType.Absolute).GetFlattenedPathGeometry(0.012, ToleranceType.Absolute);
        List<List<(int X, int Y)>> contours = [];
        foreach (var figure in flat.Figures)
        {
            List<(int X, int Y)> points = [];
            void Put(Point at)
            {
                var point = ((int)Math.Round(Em / 2 + (at.X - 12) * Scale), (int)Math.Round(Em * 3 / 8.0 - (at.Y - 12) * Scale));
                if (points.Count == 0 || points[^1] != point) points.Add(point);
            }
            Put(figure.StartPoint);
            foreach (var segment in figure.Segments)
                if (segment is PolyLineSegment many) foreach (var at in many.Points) Put(at); else Put(((LineSegment)segment).Point);
            if (points.Count > 1 && points[0] == points[^1]) points.RemoveAt(points.Count - 1);
            if (points.Count > 2) contours.Add(points);
        }
        var all = contours.SelectMany(points => points).ToList();
        short[] box = [(short)all.Min(p => p.X), (short)all.Min(p => p.Y), (short)all.Max(p => p.X), (short)all.Max(p => p.Y)];
        var data = new Data().U16(contours.Count).U16(box[0]).U16(box[1]).U16(box[2]).U16(box[3]);
        var end = -1;
        foreach (var points in contours) data.U16(end += points.Count);
        data.U16(0);
        foreach (var _ in all) data.U8(1);
        var last = 0;
        foreach (var (x, _) in all) { data.U16(x - last); last = x; }
        last = 0;
        foreach (var (_, y) in all) { data.U16(y - last); last = y; }
        return (code, data.Bytes, all.Count, contours.Count, box);
    }

    private static byte[] Bind(SortedDictionary<string, Data> tables)
    {
        var sorted = tables.OrderBy(table => table.Key, StringComparer.Ordinal).ToList();
        var search = 16 * (int)Math.Pow(2, Math.Floor(Math.Log2(sorted.Count)));
        var (file, body) = (new Data().U32(0x10000).U16(sorted.Count).U16(search).U16((int)Math.Log2(search / 16)).U16(sorted.Count * 16 - search), new Data());
        var start = 12 + 16 * sorted.Count;
        var head = 0;
        foreach (var (name, table) in sorted)
        {
            if (name == "head") head = start + body.Length;
            var length = table.Length;
            while (table.Length % 4 != 0) table.U8(0);
            file.Add(Encoding.ASCII.GetBytes(name)).U32(Sum(table.Bytes)).U32((uint)(start + body.Length)).U32((uint)length);
            body.Add(table.Bytes);
        }
        var bytes = file.Add(body.Bytes).Bytes;
        BinaryPrimitives.WriteUInt32BigEndian(bytes.AsSpan(head + 8), unchecked(0xB1B0AFBA - Sum(bytes)));
        return bytes;
    }
    private static uint Sum(byte[] bytes)
    {
        var sum = 0u;
        for (var i = 0; i < bytes.Length; i += 4) unchecked { sum += BinaryPrimitives.ReadUInt32BigEndian(bytes.AsSpan(i)); }
        return sum;
    }
}

/// Bytes with the highest first.
sealed class Data
{
    private readonly List<byte> bytes = [];
    public int Length => bytes.Count;
    public byte[] Bytes => [.. bytes];
    public Data U8(int value) { bytes.Add((byte)value); return this; }
    public Data U16(int value) => U8(value >> 8).U8(value);
    public Data U32(uint value) => U16((int)(value >> 16)).U16((int)value);
    public Data U64(ulong value) => U32((uint)(value >> 32)).U32((uint)value);
    public Data Add(byte[] more) { bytes.AddRange(more); return this; }
}

/// DirectWrite takes a web font apart.
static unsafe class Unpack
{
    [DllImport("dwrite.dll", PreserveSig = false)] private static extern void DWriteCreateFactory(int type, in Guid id, out nint factory);
    private static void Ok(int result) => Marshal.ThrowExceptionForHR(result);
    public static byte[] Run(byte[] web)
    {
        DWriteCreateFactory(0, new Guid("958DB99A-BE2A-4F09-AF7D-65189803D1D3"), out var factory);
        nint stream;
        // IDWriteFactory5::UnpackFontFile, and then the three calls of IDWriteFontFileStream.
        fixed (byte* bytes = web) Ok(((delegate* unmanaged<nint, int, void*, uint, nint*, int>)(*(void***)factory)[47])(factory, 2, bytes, (uint)web.Length, &stream));
        var calls = *(void***)stream;
        ulong size;
        Ok(((delegate* unmanaged<nint, ulong*, int>)calls[5])(stream, &size));
        void* start;
        void* context;
        Ok(((delegate* unmanaged<nint, void**, ulong, ulong, void**, int>)calls[3])(stream, &start, 0, size, &context));
        var font = new ReadOnlySpan<byte>(start, (int)size).ToArray();
        ((delegate* unmanaged<nint, void*, void>)calls[4])(stream, context);
        return font;
    }
}
