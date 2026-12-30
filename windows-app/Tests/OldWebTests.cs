using System.IO.Compression;
using System.Text;
using System.Text.Json.Nodes;

namespace StudyPal.Tests;

/// Storage of the web interface. The two folders in OldWeb were written by a browser with invented
/// data: one right after writing, one after much more was written and deleted.
[TestClass]
public sealed class OldWebTests
{
    internal static Folder Unpack(string name)
    {
        var folder = new Folder();
        ZipFile.ExtractToDirectory(Path.Combine(AppContext.BaseDirectory, "OldWeb", name + ".zip"), folder.Path);
        return folder;
    }
    private static Dictionary<string, string> Snapshot(string folder) =>
        Directory.EnumerateFiles(folder, "*", SearchOption.AllDirectories).ToDictionary(file => file, file => Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(File.ReadAllBytes(file))) + File.GetLastWriteTimeUtc(file).Ticks);

    [TestMethod]
    [DataRow("written", 0.42)]
    [DataRow("used", 0.5)]
    public void Everything_in_the_browser_is_read_and_left_alone(string name, double split)
    {
        using var folder = Unpack(name);
        var before = Snapshot(folder.Path);
        var storage = new WebStorage(Path.Combine(folder.Path, "Default"));
        var items = storage.Items();
        CollectionAssert.AreEquivalent(new[] { "zh", "studypal.desktop.prefs", "studypal.desktop.studySplit", "studypal.desktop.foldedProjects", "studypal.desktop.updateCheckedAt", "studypal.desktop.broken", "studypal.desktop.history" }, items.Keys);
        Assert.AreEqual("小明", items["zh"]);
        var values = Upgrade.Values(items);
        Assert.AreEqual(split, values["studySplit"].Number());
        Assert.AreEqual("同学299", values["prefs"].At("nickname").Text());
        Assert.AreEqual("小明", values["prefs"].At("zh").Text());
        StringAssert.StartsWith(values["prefs"].At("preferences").Text(), "先举例 😀 再讲公式。");
        Assert.IsFalse(values.ContainsKey("broken") || values.ContainsKey("history"));

        Assert.AreEqual("判别式大于零。\n第二行 😀", storage.File("f-text").At("text").Text());
        Assert.AreEqual("plain text, newer", storage.File("f-ascii").At("text").Text());
        var big = storage.File("f-big");
        Assert.AreEqual("图.png", big.At("name").Text());
        Assert.IsTrue(big.At("camera").Flag());
        // Made by the same rule as the picture that was stored.
        var letters = "data:image/png;base64," + string.Concat(Enumerable.Range(0, 1_500_000).Select(i => "ABCDEFGHabcdefgh01234567"[(i * 7 + (i >> 5)) % 24]));
        CollectionAssert.AreEqual(new[] { letters, "data:image/png;base64,iVBORw0KGgo=" }, big.At("images").Items().Select(image => image.Text()).ToArray());
        Assert.AreEqual(7, storage.File("f-malformed").At("name").Number());
        foreach (var gone in new[] { "f-gone", "f-missing", "ext", "" }) Assert.IsNull(storage.File(gone), gone);
        CollectionAssert.AreEquivalent(before, Snapshot(folder.Path));
    }

    [TestMethod]
    public void Settings_are_taken_over_once()
    {
        using var old = Unpack("used");
        using var data = new Folder();
        Store store = new(data.Path) { ["foldedProjects"] = new JsonArray("mine") };
        var upgrade = new Upgrade(store, old.Path);
        Assert.IsFalse(upgrade.Failed);
        Assert.AreEqual("mine", store["foldedProjects"].Items().Single().Text(), "what was saved here already wins");
        Assert.AreEqual("dark", new Settings(store).Theme);
        store["prefs"] = new JsonObject { ["theme"] = "light" };
        _ = new Upgrade(new Store(data.Path), old.Path);
        Assert.AreEqual("light", new Settings(new Store(data.Path)).Theme, "done once");
    }

    [TestMethod]
    public void Without_an_earlier_version_nothing_happens() => Pump.Run(async () =>
    {
        using var data = new Folder();
        Store store = new(data.Path);
        var upgrade = new Upgrade(store, Path.Combine(data.Path, "none"));
        await upgrade.History(new Backend(new FakeBackend()));
        Assert.IsFalse(upgrade.Failed);
        Assert.IsNull(store["prefs"]);
        Assert.IsTrue(store["upgrade.history"].Flag());
    });

    [TestMethod]
    public void Damaged_or_locked_storage_is_tried_again()
    {
        using var old = Unpack("used");
        using var data = new Folder();
        var table = Directory.GetFiles(Path.Combine(old.Path, "Default", "Local Storage", "leveldb"), "*.ldb").Single();
        var whole = File.ReadAllBytes(table);
        var bent = whole.ToArray();
        bent[100] ^= 1;
        File.WriteAllBytes(table, bent);
        Store store = new(data.Path);
        Assert.IsTrue(new Upgrade(store, old.Path).Failed);
        Assert.IsNull(store["prefs"]);
        File.WriteAllBytes(table, whole[..^5]);
        Assert.IsTrue(new Upgrade(store, old.Path).Failed);
        File.WriteAllBytes(table, whole);
        using (new FileStream(table, FileMode.Open, FileAccess.Read, FileShare.None)) Assert.IsTrue(new Upgrade(store, old.Path).Failed);
        // Still open in the program that writes it.
        using (new FileStream(table, FileMode.Open, FileAccess.ReadWrite, FileShare.ReadWrite)) Assert.IsFalse(new Upgrade(store, old.Path).Failed);
        Assert.AreEqual("同学299", store["prefs"].At("nickname").Text());
    }

    [TestMethod]
    public void No_damage_does_more_than_fail()
    {
        using var old = Unpack("written");
        var random = new Random(5);
        foreach (var file in Directory.GetFiles(old.Path, "*", SearchOption.AllDirectories).Where(file => !file.Contains("blob")))
        {
            var whole = File.ReadAllBytes(file);
            for (var i = 0; i < 60; i++)
            {
                var bent = whole[..random.Next(whole.Length + 1)];
                if (bent.Length > 0) bent[random.Next(bent.Length)] ^= (byte)random.Next(1, 256);
                File.WriteAllBytes(file, bent);
                var storage = new WebStorage(Path.Combine(old.Path, "Default"));
                try
                {
                    storage.Items();
                    storage.File("f-text");
                    storage.File("f-big");
                }
                catch (Exception e) when (e is UnreadableException or IOException) { }
            }
            File.WriteAllBytes(file, whole);
        }
    }

    [TestMethod]
    public void Old_conversations_go_to_the_backend_with_their_files() => Pump.Run(async () =>
    {
        using var old = Unpack("used");
        using var data = new Folder();
        Store store = new(data.Path);
        var fake = new FakeBackend { Always = { ["diag_log"] = null } };
        var backend = new Backend(fake);
        backend.Start("test", "0");
        var failing = new Upgrade(store, old.Path).History(backend);
        await fake.Fail("stage_legacy_file", "对话存储失败，请重试。");
        await Assert.ThrowsExactlyAsync<BackendException>(() => failing);
        Assert.IsNull(store["upgrade.history"], "tried again at the next launch");

        var upgrade = new Upgrade(store, old.Path);
        var work = upgrade.History(backend);
        foreach (var name in new[] { "f-text", "f-ascii", "f-big" })
        {
            var staged = await fake.Answer("stage_legacy_file", new JsonObject { ["id"] = name, ["token"] = "t-" + name });
            Assert.AreEqual(("old-1", name), (staged.At("chat").Text(), staged.At("file").At("id").Text()));
        }
        var sent = await fake.Answer("import_legacy_history", new JsonObject { ["imported"] = 1 });
        await work;
        CollectionAssert.AreEqual(new[] { "t-f-text", "t-f-ascii", "t-f-big" }, sent.At("files").Items().Select(file => file.At("token").Text()).ToArray());
        Assert.AreEqual("旧对话", sent.At("chats").Items().Single().At("title").Text());
        var calls = fake.Commands.Count;
        await new Upgrade(store, old.Path).History(backend);
        Assert.HasCount(calls, fake.Commands, "done once");
    });

    [TestMethod]
    public void Compression_repeats_what_was_written()
    {
        // 10 letters: "ab", then 8 more from 2 back.
        Assert.AreEqual("ababababab", Encoding.ASCII.GetString(LevelDb.Snappy([10, 1 << 2, (byte)'a', (byte)'b', (8 - 4) << 2 | 1, 2])));
        Assert.ThrowsExactly<UnreadableException>(() => LevelDb.Snappy([10, 1 << 2, (byte)'a', (byte)'b', (8 - 4) << 2 | 1, 3]));
    }

    /// The expected settings come from the web interface's own code.
    [TestMethod]
    public void Old_settings_are_read_as_the_web_interface_read_them()
    {
        var file = JsonNode.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "OldWeb", "prefs.json")));
        List<TutorProfile> builtin = [.. file.At("builtin").Items().Select(p => new TutorProfile(p.At("name").Text()!, p.At("prompt").Text()!))];
        List<string> legacy = [.. file.At("legacy").Items().Select(text => text.Text()!)];
        var count = 0;
        foreach (var one in file.At("cases").Items())
        {
            var (read, expected) = (Preferences.Read(one.At("stored") as JsonObject ?? [], builtin, legacy), (JsonObject)one.At("read")!);
            foreach (var (key, value) in expected)
                Assert.AreEqual(Normal(value), Normal(read.At(key)), $"case {count}, {key}");
            count++;
        }
        Assert.AreEqual(9, count);

        static string Normal(JsonNode? node) => node switch
        {
            JsonObject o => "{" + string.Join(",", o.OrderBy(p => p.Key, StringComparer.Ordinal).Select(p => p.Key + ":" + Normal(p.Value))) + "}",
            JsonArray a => "[" + string.Join(",", a.Select(Normal)) + "]",
            _ => node.Number()?.ToString() ?? Json.Write(node),
        };
    }
}
