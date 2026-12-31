using System.Text.Json.Nodes;

namespace StudyPal.Tests;

/// The real backend, on a folder of its own. It can only start once in a process.
[TestClass]
public sealed class BackendTests
{
    private static readonly Folder Data = new();
    [AssemblyInitialize]
    public static void Apart(TestContext _)
    {
        Environment.SetEnvironmentVariable("STUDYPAL_TEST_DATA_DIR", Data.Path);
        Environment.SetEnvironmentVariable("DEEPSEEK_API_KEY", null);
    }
    [AssemblyCleanup] public static void Leave() => Data.Dispose();

    [TestMethod]
    public void Conversations_and_projects_with_the_real_backend() => Pump.Run(async () =>
    {
        Language.Current = "zh-CN";
        var backend = new Backend(new NativeTransport());
        backend.Start("com.studypal.windows.test", Identity.Version);
        try
        {
            var library = new Library(backend, new Store(Identity.DataFolder));
            library.Load();
            await library.Work.Idle();
            Assert.IsNotNull(library.DefaultProject);
            var unknown = await Assert.ThrowsExactlyAsync<BackendException>(() => backend.Call("no_such_command"));
            StringAssert.Contains(unknown.Message, "no_such_command");

            Assert.IsNull(await library.CreateProject("高二数学"));
            Assert.AreEqual("已有同名项目。", await library.CreateProject("高二数学"));
            var math = library.Projects.Single(p => p.Name == "高二数学");
            library.Current.Add(
                new ChatMessage(new() { ["role"] = "user", ["text"] = "怎么解？", ["attachments"] = new JsonArray() }),
                new ChatMessage(new() { ["role"] = "assistant", ["text"] = "先看 $x^2=4$。", ["future"] = "kept", ["big"] = 9_007_199_254_740_993 }));
            library.Current.Title = "二次函数";
            library.Save();
            var id = library.Current.Id;
            await library.Work.Idle();
            await library.Move(id, math.Id);
            Assert.IsNull(await library.Rename(id, "顶点式"));
            library.NewChat();
            library.Open(id);
            await library.Work.Idle();
            Assert.AreEqual(id, library.Current.Id);
            Assert.AreEqual("kept", library.Current.Messages[1].Body["future"].Text());
            Assert.AreEqual(9_007_199_254_740_993, library.Current.Messages[1].Body["big"]!.GetValue<long>());

            library.Load();
            await library.Work.Idle();
            Assert.AreEqual((math.Id, "顶点式", true, true), (library.Chats[id].ProjectId, library.Chats[id].Title, library.Chats[id].Named, library.Chats[id].HasUser));
            library.Archive(math, true);
            await library.Work.Idle();
            Assert.IsTrue(library.Project(math.Id)!.Archived);
            await library.Delete(id);
            Assert.IsEmpty(await backend.Conversations());
            Assert.IsTrue(await backend.MemoryEnabled());
            await Talk(backend, library);
            await Import(backend, library);
        }
        finally { await backend.Stop(); }
    });

    /// Conversations that the web interface kept in its browser.
    private static async Task Import(Backend backend, Library library)
    {
        using var old = OldWebTests.Unpack("used");
        using var data = new Folder();
        for (var turn = 0; turn < 2; turn++)
        {
            // The second time as if StudyPal had ended before it could note that this is done.
            Store store = new(data.Path);
            store["upgrade.history"] = null;
            await new Upgrade(store, old.Path).History(backend);
            Assert.IsTrue(store["upgrade.history"].Flag());
            Assert.HasCount(1, (await backend.Conversations()).Where(chat => chat.Id == "old-1"));
        }
        library.Load();
        await library.Work.Idle();
        library.Open("old-1");
        await library.Work.Idle();
        CollectionAssert.AreEqual(new[] { "怎么做？", "先看判别式。" }, library.Current.Messages.Select(message => message.Body["text"].Text()).ToArray());
        Assert.IsTrue(library.Current.Messages[0].Body["attachments"].Items().Any(file => file.At("id").Text() == "f-text"));
    }

    /// A page with a blue square. Windows wants the table at the end too.
    private static string OnePage()
    {
        const string square = "0 0 1 rg 20 20 90 90 re f";
        string[] parts = ["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<<>>>>", $"<</Length {square.Length}>>stream\n{square}\nendstream"];
        var (pdf, table) = ("%PDF-1.4\n", "xref\n0 5\n0000000000 65535 f \n");
        for (var i = 0; i < parts.Length; i++)
        {
            table += $"{pdf.Length:D10} 00000 n \n";
            pdf += $"{i + 1} 0 obj{parts[i]}\nendobj\n";
        }
        return pdf + table + $"trailer<</Size 5/Root 1 0 R>>\nstartxref\n{pdf.Length}\n%%EOF";
    }

    /// Questions to a service on this computer, from the first word to the usage.
    private static async Task Talk(Backend backend, Library library)
    {
        static async Task Until(Func<bool> done, string what)
        {
            for (var i = 0; i < 500 && !done(); i++) await Task.Delay(20);
            Assert.IsTrue(done(), what);
        }
        using var service = new FakeService();
        var (settings, speaker) = (new Settings(new Store(Identity.DataFolder)), new FakeSpeaker());
        settings.Load(backend);
        await settings.Ready;
        settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        settings.SetApi("tts", new(service.Origin + "/v1", "voice", "compatible"));
        settings.Speak = true;
        var tutor = new Tutor(library, backend, settings, speaker);
        library.NewChat();
        tutor.Opened();
        await Until(() => tutor.Models.Models.Count == 3, "the models are listed");
        Assert.AreEqual((true, false, true), (tutor.Models.Models[0].Image, tutor.Models.Models[2].Image, tutor.Models.Models[1].Thinks));
        CollectionAssert.AreEqual(ModelChoice.Levels, tutor.Models.Shown.ToArray());
        await tutor.Models.Save(effort: "high");

        Assert.IsTrue(await tutor.Draft.Add([new(System.Text.Encoding.ASCII.GetBytes(OnePage()), "一页.pdf"), new("判别式"u8.ToArray(), "笔记.txt")]), library.Toast?.Text);
        tutor.Draft.Text = "认真想一想，这题怎么解？";
        tutor.Send();
        await Until(() => !tutor.Pending, "the answer is complete");
        Assert.AreEqual((false, false), (tutor.Failed, speaker.Pieces.Count == 0), tutor.Status);
        var (question, reply) = (library.Current.Messages[0], library.Current.Messages[1]);
        StringAssert.Contains(reply.Text, "两边**开方**");
        StringAssert.Contains(reply.Text, "| $-2$ | $(-2)^2=4$ |");
        var thought = reply.Steps.Single(s => s.IsThought);
        await Until(() => thought.Text.Length > 60, "the thinking arrives");
        StringAssert.Contains(string.Join('\n', service.Requests), "deepseek-v4.1-flash high");
        await Until(() => tutor.Usage is { All: not null, Context: not null }, "the usage is known");
        Assert.IsGreaterThanOrEqualTo(5210, tutor.Usage.All!.Input);
        tutor.Stop();
        await library.Work.Idle();

        // What went wrong is told, also in place of the answer.
        tutor.Draft.Text = "出错";
        tutor.Send();
        await Until(() => !tutor.Pending, "a failure ends the turn");
        Assert.AreEqual((true, "API Key 无效或已过期，请在设置中检查。", tutor.Status), (tutor.Failed, tutor.Status, library.Current.Messages[^1].Text));

        tutor.Draft.Text = "慢慢说";
        tutor.Send();
        await Until(() => tutor.Reply is { Text.Length: > 0 }, "an answer begins");
        tutor.Stop();
        var cut = library.Current.Messages[^1].Text;
        await Task.Delay(500);
        Assert.AreEqual(cut, library.Current.Messages[^1].Text);
        await library.Work.Idle();

        // Everything is there again after the chat was closed.
        var id = library.Current.Id;
        library.NewChat();
        library.Open(id);
        await library.Work.Idle();
        Assert.HasCount(6, library.Current.Messages);
        Assert.AreEqual((question.Text, reply.Text, cut), (library.Current.Messages[0].Text, library.Current.Messages[1].Text, library.Current.Messages[^1].Text));
        await tutor.LoadSteps(library.Current.Messages[1]);
        Assert.AreEqual(thought.Text, library.Current.Messages[1].Steps.Single(s => s.IsThought).Text);
        var files = library.Current.Messages[0].Body.At("attachments").Items().Select(f => f.At("id").Text()!).ToList();
        var page = await backend.Attachment(id, files[0], thumbnail: false);
        Assert.AreEqual((1, 1), (page!.Images.Count, page.Preview?.Total));
        Assert.AreEqual("判别式", (await backend.Attachment(id, files[1], thumbnail: false))!.Text);
        tutor.Models.Load();
        await Until(() => tutor.Models.Effort == "high", "the chat remembers its level");
    }
}
