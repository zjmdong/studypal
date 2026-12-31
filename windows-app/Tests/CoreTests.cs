using System.Runtime.CompilerServices;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace StudyPal.Tests;

[TestClass]
public sealed partial class CoreTests
{
    [TestInitialize] public void Chinese() => Language.Current = "zh-CN";
    [TestCleanup] public void Back() => Language.Current = "zh-CN";

    [TestMethod]
    public void Json_keeps_numbers_and_unknown_fields()
    {
        const string text = """{"big":9007199254740993,"half":0.5,"list":[1,null,true],"new":{"a":"中"}}""";
        var json = (JsonObject)JsonNode.Parse(text)!;
        Assert.AreEqual(text, Json.Write(json.Copy()));
        Assert.AreEqual(9_007_199_254_740_993, json["big"]!.GetValue<long>());
        Assert.IsNull(json["big"].Text());
        json["small"] = 3;
        json["long"] = 4L;
        json["real"] = 0.5;
        Assert.AreEqual((3.0, 4.0, 0.5, 9_007_199_254_740_992.0), (json["small"].Number(), json["long"].Number(), json["real"].Number(), json["big"].Number()));
        Assert.IsNull(json.At("list").At("nothing"));
    }

    [TestMethod]
    public void Everything_arrives_in_the_order_it_was_sent() => Pump.Run(async () =>
    {
        var fake = new FakeBackend();
        var backend = new Backend(fake);
        backend.Start("test", "0");
        List<string> got = [];
        backend.Listen(BackendEvent.Tutor, value => got.Add("event " + value.At("n").Number()));
        var channel = backend.OpenChannel(packet => got.Add(packet.Bytes is { } bytes ? "bytes " + bytes[0] : "json " + packet.Json.Text()));
        var call = backend.CancelAsk(7);
        var request = await fake.Next("cancel_text");
        Assert.AreEqual("""{"id":7}""", Json.Write(request.Arguments));
        // From other threads, as the backend does.
        await Task.Run(() =>
        {
            fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "tutor", ["payload"] = new JsonObject { ["n"] = 1 } });
            fake.Send(PacketKind.Channel, channel, "a");
            fake.Bytes(channel, 2);
            fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "something-new", ["payload"] = null });
            fake.Send(PacketKind.Reply, request.Id, null);
            fake.Send(PacketKind.Reply, request.Id, null);
        });
        await call;
        CollectionAssert.AreEqual(new[] { "event 1", "json a", "bytes 2" }, got);
        backend.CloseChannel(channel);
        fake.Bytes(channel, 3);
        var failing = backend.OpenLink("x");
        await fake.Fail("open_chat_link", new JsonObject { ["code"] = "bad", ["message"] = "打不开" });
        var error = await Assert.ThrowsExactlyAsync<BackendException>(() => failing);
        Assert.AreEqual(("bad", "打不开"), (error.Code, error.Message));
        Assert.HasCount(3, got);
    });

    [TestMethod]
    public void Work_runs_in_order_also_after_a_failure() => Pump.Run(async () =>
    {
        var work = new WorkQueue();
        List<int> done = [];
        var first = work.Add(async () =>
        {
            await Task.Delay(20);
            done.Add(1);
            throw new InvalidOperationException();
        });
        var second = work.Add(() =>
        {
            done.Add(2);
            _ = work.Add(() =>
            {
                done.Add(3);
                return Task.CompletedTask;
            });
            return Task.FromResult("x");
        });
        Assert.IsEmpty(done);
        await work.Idle();
        CollectionAssert.AreEqual(new[] { 1, 2, 3 }, done);
        Assert.AreEqual("x", await second);
        await Assert.ThrowsExactlyAsync<InvalidOperationException>(() => first);
    });

    [TestMethod]
    public void Settings_survive_a_restart_and_a_broken_file()
    {
        using var folder = new Folder();
        var store = new Store(folder.Path) { ["prefs"] = JsonNode.Parse("""{"theme":"dark","voice":"later","nickname":"小明"}""") };
        var settings = new Settings(store);
        List<string> changes = [];
        settings.Changed += changes.Add;
        settings.Language = "en";
        settings.Language = "en";
        Assert.AreEqual("dark", settings.Theme);
        settings = new Settings(new Store(folder.Path));
        Assert.AreEqual(("en", "小明", "system"), (settings.Language, settings.Nickname, settings.Motion));
        Assert.IsTrue(Language.IsEnglish);
        CollectionAssert.AreEqual(new[] { "language" }, changes);
        Assert.AreEqual("later", new Store(folder.Path)["prefs"].At("voice").Text());
        File.WriteAllText(Path.Combine(folder.Path, "interface.json"), "{\"prefs\":");
        Assert.AreEqual("system", new Settings(new Store(folder.Path)).Theme);
        Assert.IsTrue(File.Exists(Path.Combine(folder.Path, "interface.broken.json")));
    }
    [TestMethod]
    public void Settings_that_cannot_be_saved_are_kept_and_saved_later()
    {
        using var folder = new Folder();
        var store = new Store(folder.Path) { ["theme"] = "dark" };
        var failures = 0;
        store.Failed += () => failures++;
        // Nothing can be written there now.
        var blocked = Path.Combine(folder.Path, "interface.json.new");
        Directory.CreateDirectory(blocked);
        store["theme"] = "light";
        store["voice"] = "later";
        Assert.AreEqual((true, 1, "light"), (store.Unsaved, failures, store["theme"].Text()));
        Assert.AreEqual("dark", new Store(folder.Path)["theme"].Text());
        Directory.Delete(blocked);
        store["voice"] = "later";
        Assert.IsFalse(store.Unsaved);
        store = new Store(folder.Path);
        Assert.AreEqual(("light", "later"), (store["theme"].Text(), store["voice"].Text()));
    }
    [TestMethod]
    public void Settings_that_cannot_be_read_are_never_written_over()
    {
        using var folder = new Folder();
        _ = new Store(folder.Path) { ["theme"] = "dark" };
        Store store;
        using (File.Open(Path.Combine(folder.Path, "interface.json"), FileMode.Open, FileAccess.ReadWrite, FileShare.None)) store = new Store(folder.Path);
        Assert.IsTrue(store.Unsaved);
        store["theme"] = "light";
        Assert.IsTrue(store.Unsaved);
        Assert.AreEqual("dark", new Store(folder.Path)["theme"].Text());
    }

    // Icons

    /// On screen a missing icon is only an empty place.
    [TestMethod]
    public void Every_icon_is_in_the_font()
    {
        static IEnumerable<string[]> Lines(string file) => File.ReadLines(file).Where(line => line.Length > 0 && line[0] != '#').Select(line => line.Split(' ', 2));
        var drawn = Lines(Path.Combine(Here(), "..", "icons", "interface-outlines.txt")).Select(parts => parts[0]).ToHashSet();
        var named = Lines(Path.Combine(Here(), "icons.txt")).ToDictionary(parts => Convert.ToInt32(parts[0], 16), parts => parts[1]);
        Assert.AreEqual("", string.Join(" ", named.Values.Where(name => !drawn.Contains(name))));
        var font = IconsIn(Path.Combine(Here(), "StudyPal", "Assets", "StudyPalIcons.ttf"));
        Assert.IsTrue(font.SetEquals(named.Keys), "The font is not made from this list. Run fonts.cs.");
        var used = new[] { "*.cs", "*.xaml" }.SelectMany(kind => Directory.EnumerateFiles(Path.Combine(Here(), "StudyPal"), kind, SearchOption.AllDirectories))
            .Where(file => !file.Contains(@"\obj\") && !file.Contains(@"\bin\"))
            .SelectMany(file => Regex.Matches(File.ReadAllText(file), @"(?:\\u|&#x)([Ee][0-9A-Fa-f]{3}|[Ff][0-8][0-9A-Fa-f]{2})").Select(match => Convert.ToInt32(match.Groups[1].Value, 16))).ToHashSet();
        Assert.IsGreaterThan(40, used.Count);
        Assert.AreEqual("", string.Join(" ", used.Except(font).Select(code => code.ToString("X4"))));
    }
    /// The codes of a font that lead to an outline.
    private static HashSet<int> IconsIn(string file)
    {
        var bytes = File.ReadAllBytes(file);
        int U16(int at) => bytes[at] << 8 | bytes[at + 1];
        int U32(int at) => U16(at) << 16 | U16(at + 2);
        var tables = Enumerable.Range(0, U16(4)).Select(i => 12 + 16 * i).ToDictionary(at => System.Text.Encoding.ASCII.GetString(bytes, at, 4), at => U32(at + 8));
        var map = tables["cmap"] + U32(tables["cmap"] + 8);
        var (twice, codes) = (U16(map + 6), new HashSet<int>());
        for (var at = map + 14; at < map + 14 + twice; at += 2)
            for (var code = U16(at + twice + 2); code <= U16(at) && code != 0xFFFF; code++)
            {
                var place = tables["loca"] + 4 * (code + U16(at + 2 * twice + 2) & 0xFFFF);
                if (U32(place + 4) > U32(place)) codes.Add(code);
            }
        return codes;
    }

    // Language

    [TestMethod]
    public void Values_are_put_in_once()
    {
        Assert.AreEqual("已移到「{name}」", Language.Tr("已移到「{name}」", ("name", "{name}")));
        Assert.AreEqual("没有 {other} 值", Language.Tr("没有 {other} 值", ("name", 1)));
        Language.Current = "en";
        Assert.AreEqual("New chat", Language.Tr("新对话"));
        Assert.AreEqual("没有译文", Language.Tr("没有译文"));
    }

    [TestMethod]
    public void Backend_errors_are_translated_with_their_details()
    {
        Assert.AreEqual("语音识别连接失败", Language.UiError("语音识别连接失败"));
        Language.Current = "en";
        Assert.AreEqual("Doubao recognition failed (401).", Language.UiError("豆包语音识别失败（401）"));
        StringAssert.EndsWith(Language.UiError("语音识别返回 HTTP 500"), " returned HTTP 500");
        StringAssert.EndsWith(Language.UiError("对话模型连接失败"), " connection failed");
    }

    private static string Here([CallerFilePath] string file = "") => Path.GetDirectoryName(Path.GetDirectoryName(file))!;
    [GeneratedRegex("\"([^\"\n]*[\u4e00-\u9fff][^\"\n]*)\"")] private static partial Regex ChineseTexts();
    [GeneratedRegex("Tr\\(\\s*\"((?:[^\"\\\\]|\\\\.)*)\"")] private static partial Regex Said();

    /// The English of the Mac app is taken over by `build.ps1 strings`.
    [TestMethod]
    public void The_english_texts_are_complete()
    {
        var catalogue = JsonDocument.Parse(File.ReadAllText(Path.Combine(Here(), "..", "macos-app", "StudyPal", "Localizable.xcstrings"))).RootElement.GetProperty("strings");
        var shared = Language.Read("en.json");
        foreach (var entry in catalogue.EnumerateObject())
            Assert.AreEqual(entry.Value.GetProperty("localizations").GetProperty("en").GetProperty("stringUnit").GetProperty("value").GetString(), shared.GetValueOrDefault(entry.Name), "run build.ps1 strings: " + entry.Name);
        Assert.HasCount(catalogue.EnumerateObject().Count(), shared);
        var own = Language.Read("en.windows.json");
        CollectionAssert.AreEqual(Array.Empty<string>(), own.Keys.Where(shared.ContainsKey).ToArray(), "already in en.json");

        var said = 0;
        List<string> missing = [];
        foreach (var file in new[] { "Core", "StudyPal" }.SelectMany(part => Directory.EnumerateFiles(Path.Combine(Here(), part), "*.cs", SearchOption.AllDirectories)).Where(file => !file.Contains(@"\obj\")))
            foreach (Match match in Said().Matches(File.ReadAllText(file)))
            {
                said++;
                var key = Regex.Unescape(match.Groups[1].Value);
                if (Language.English(key) is null) missing.Add($"{Path.GetFileName(file)}: {key}");
            }
        Assert.IsGreaterThan(30, said);
        // Names that go through a variable first, such as those of the menu.
        foreach (var file in Directory.EnumerateFiles(Path.Combine(Here(), "StudyPal"), "*.cs", SearchOption.AllDirectories).Where(file => !file.Contains(@"\obj\") && Path.GetFileName(file) is not ("Samples.cs" or "Tour.cs" or "TourBoards.cs" or "TourSizes.cs")))
            foreach (Match match in ChineseTexts().Matches(string.Join("\n", File.ReadLines(file).Where(line => !line.TrimStart().StartsWith("//")))))
                if (match.Groups[1].Value is var key and not ("简体中文" or "实时学习已结束 · ") && Language.English(key) is null) missing.Add($"{Path.GetFileName(file)}: {key}");
        Assert.AreEqual("", string.Join("\n", missing.Distinct()));
        foreach (var (key, text) in shared.Concat(own))
            CollectionAssert.AreEquivalent(Regex.Matches(key, "\\{\\w+\\}").Select(m => m.Value).Distinct().ToArray(), Regex.Matches(text, "\\{\\w+\\}").Select(m => m.Value).Distinct().ToArray(), key);
    }

    // Formulas and Markdown, with the real library

    [TestMethod]
    public void Answers_become_blocks_with_drawn_formulas()
    {
        const string source = "一 $x^2$\n\n- 甲\n- 乙\n\n```\na\nb\n```\n\n> 引用\n\n| a | b |\n|--|:-:|\n| 1 | $y$ |\n\n$$\\frac12$$\n\n### 完";
        var blocks = RichText.Parse(source);
        CollectionAssert.AreEqual(new[] { "p", "list", "code", "quote", "table", "math", "h" }, blocks.Select(b => b.K).ToArray());
        Assert.AreSame(blocks, RichText.Blocks(source));
        var half = RichText.Formula("D\\frac12");
        Assert.IsNull(half.Error);
        Assert.IsTrue(half is { H: > 1, D: > 0.5, Rects: [{ Line: true, C: null }], Paths: [{ Stroke: false }] });
        Assert.IsNotNull(RichText.Formula("I\\frac{1}{").Error);
        Assert.AreEqual("一 $x^2$\n• 甲\n• 乙\na\nb\n引用\na\tb\n1\t$y$\n$$\\frac12$$\n完", RichText.Plain(blocks));
    }

    [TestMethod]
    public void Many_texts_can_be_prepared_at_once() => Pump.Run(async () =>
    {
        var texts = Enumerable.Range(0, 60).Select(i => $"第 {i} 题 $x_{{{i}}}^2+\\frac{{{i}}}{{2}}$").ToList();
        await Task.WhenAll(RichText.Prepare(texts), RichText.Prepare(texts), RichText.Prepare(texts.Take(5)));
        foreach (var (text, i) in texts.Select((t, i) => (t, i)))
            Assert.AreEqual($"Ix_{{{i}}}^2+\\frac{{{i}}}{{2}}", RichText.Blocks(text)!.Single().R!.Single(run => run.F is not null).F);
    });

    [TestMethod]
    public void Tests_never_open_the_real_data()
    {
        Assert.AreEqual(Environment.GetEnvironmentVariable("STUDYPAL_TEST_DATA_DIR"), Identity.DataFolder);
        var version = System.Xml.Linq.XDocument.Load(Path.Combine(Here(), "Directory.Build.props")).Descendants("Version").Single().Value;
        Assert.AreEqual(version, Identity.Version);
    }
}
