using System.Text;
using static StudyPal.Language;

namespace StudyPal;

/// What a file, a pasted picture or an example is before it is prepared.
public sealed record DraftSource(string Name, long Size, Func<Task<byte[]>> Read)
{
    public DraftSource(string path) : this(Path.GetFileName(path), Measure(path), () => File.ReadAllBytesAsync(path)) { }
    public DraftSource(byte[] data, string name) : this(name, data.Length, () => Task.FromResult(data)) { }
    private static long Measure(string path)
    {
        try { return new FileInfo(path).Length; } catch (IOException) { return 0; }
    }
}
/// Something the person can change, in their language.
public sealed class Problem(string text) : Exception(text);

/// The question being written, with its files.
public sealed class Draft(Library library, Backend backend, DiskSpace space, Func<bool> pending)
{
    /// As many letters as a question can have.
    public const int Limit = 5000;
    private static readonly string[] Pictures = ["png", "jpg", "jpeg", "jfif", "webp"];
    private string text = "";
    private List<(FileData File, long Size)> files = [];
    private int generation;
    public event Action? Changed;

    /// Makes a data address of a picture, smaller and on white if it is large. Null when it is none.
    public static Func<byte[], Task<string?>> Picture { get; set; } = _ => Task.FromResult<string?>(null);

    public string Text
    {
        get => text;
        set
        {
            if (text == value) return;
            text = value;
            Changed?.Invoke();
        }
    }
    public IEnumerable<FileData> Files => files.Select(f => f.File);
    /// Files are being read right now.
    public bool Importing { get; private set; }
    public string Trimmed => text.Trim();
    public bool IsEmpty => Trimmed.Length == 0 && files.Count == 0;
    public bool AcceptsFiles => !pending() && !Importing;
    public bool HasRoom
    {
        get
        {
            if (!space.Full) return true;
            space.AskToClean();
            return false;
        }
    }

    public void Clear()
    {
        (text, files, Importing) = ("", [], false);
        generation++;
        Changed?.Invoke();
    }
    public void Remove(string id)
    {
        files.RemoveAll(f => f.File.Id == id);
        Changed?.Invoke();
    }
    public async Task<bool> Add(IReadOnlyList<DraftSource> sources)
    {
        if (!AcceptsFiles || sources.Count == 0) return false;
        var (mine, chat) = (generation, library.Current.Id);
        Importing = true;
        Changed?.Invoke();
        try
        {
            if (!await space.Room(files.Sum(f => f.Size) + sources.Sum(s => s.Size))) return false;
            foreach (var source in sources)
            {
                if (mine != generation) return false;
                if (files.Count >= 6) throw new Problem("每条消息最多 6 个附件");
                var file = await Prepare(source, chat);
                if (mine != generation) return false;
                var pages = Files.Append(file).SelectMany(f => f.Images).ToList();
                if (pages.Count > 12 || pages.Sum(page => (long)page.Length) > 20 << 20) throw new Problem("请减少本轮图片或 PDF 页数");
                files.Add((file, source.Size));
                Changed?.Invoke();
            }
            return mine == generation;
        }
        catch (Exception error)
        {
            if (mine == generation) library.Say(error);
            return false;
        }
        finally
        {
            if (mine == generation)
            {
                Importing = false;
                Changed?.Invoke();
            }
        }
    }
    public async Task<FileData> Prepare(DraftSource source, string chat)
    {
        var kind = Path.GetExtension(source.Name).TrimStart('.').ToLowerInvariant();
        if (kind == "pdf")
        {
            if (source.Size > 20 << 20) throw new Problem("PDF 最大为 20 MB");
            return await backend.PreparePdf(chat, source.Name, await Load(source));
        }
        if (source.Size > 10 << 20) throw new Problem("单个附件最大为 10 MB");
        var file = new FileData { Id = Ids.New(), Name = source.Name };
        if (Pictures.Contains(kind) && await Picture(await Load(source)) is { } picture) return file with { Images = [picture] };
        if (kind is not ("md" or "txt" or "csv")) throw new Problem("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件");
        string words;
        try { words = new UTF8Encoding(false, true).GetString(await Load(source)); }
        catch (DecoderFallbackException) { throw new Problem("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件"); }
        words = words.TrimStart('\uFEFF');
        if (words.Length > 40_000 || string.IsNullOrWhiteSpace(words)) throw new Problem("文本附件需要 1–40000 字");
        return file with { Text = words };
    }
    private static async Task<byte[]> Load(DraftSource source)
    {
        try { return await source.Read(); }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { throw new Problem("无法读取文件"); }
    }
}

/// Worksheets that go through the same steps as a student's own.
public sealed record StudyExample(string Id, string ChineseName, string EnglishName, string ChineseQuestion, string EnglishQuestion)
{
    public string Name => (IsEnglish ? EnglishName : ChineseName) + ".png";
    public string Question => IsEnglish ? EnglishQuestion : ChineseQuestion;
    public static readonly StudyExample Algebra = new("algebra", "展开草稿", "Algebra working",
        "我把第一行展开成了第二行。圈出的这一项写对了吗？", "I expanded the first line into the second. Is the circled term correct?");
    public static readonly StudyExample Motion = new("motion", "速度时间图", "Velocity–time graph",
        "想求前 5 秒运动的路程。图中涂色的部分可以拆成哪两个图形？先帮我理清思路。", "I want the distance travelled in the first 5 seconds. Which two shapes make up the shaded region? Help me get started.");
    public static readonly StudyExample Triangle = new("triangle", "直角三角形练习", "Right triangle practice",
        "我想自己求图中的高 h。先提示我应该比较哪两个三角形，留给我来列比例式。", "I want to find the height h myself. Which two triangles should I compare? Let me set up the proportion.");
    public static readonly StudyExample Slope = new("slope", "直线斜率练习", "Slope practice",
        "我想用图上的 A、B 两点求斜率。图中的两段虚线，哪一段表示横坐标的变化？先别算结果。", "I want to find the slope using A and B. Which dashed segment shows the change in x? Leave the calculation to me.");
    public string Picture => Path.Combine(AppContext.BaseDirectory, "Assets", "examples", Id + ".png");
}