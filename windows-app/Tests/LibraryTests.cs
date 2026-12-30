using System.Text.Json.Nodes;

namespace StudyPal.Tests;

[TestClass]
public sealed class LibraryTests
{
    private sealed class Setup : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public Library Library { get; }
        public Store Store { get; }
        public Setup()
        {
            var backend = new Backend(Fake);
            backend.Start("test", "0");
            Store = new(folder.Path);
            Library = new(backend, Store);
        }
        public static JsonObject Project(string id, string name, bool standard = false, bool archived = false) =>
            new() { ["id"] = id, ["name"] = name, ["is_default"] = standard, ["archived"] = archived, ["count"] = 0 };
        public static JsonObject Chat(string id, string title, string? project = null, long updated = 1) =>
            new() { ["id"] = id, ["title"] = title, ["project_id"] = project, ["updated"] = updated, ["named"] = true, ["hasUser"] = true };
        public static JsonObject Row(string id, string role, string text) =>
            new() { ["id"] = id, ["anchor"] = id, ["message"] = new JsonObject { ["role"] = role, ["text"] = text } };
        public JsonArray Projects { get; set; } = [Project("home", "默认", standard: true), Project("math", "高二数学"), Project("old", "高一", archived: true)];
        public JsonArray Chats { get; set; } = [Chat("a", "二次函数", "math", 3), Chat("b", "受力分析", "home", 2), Chat("c", "Café 作文", null, 1)];
        public async Task Load()
        {
            Library.Load();
            await Refresh();
            await Library.Work.Idle();
        }
        public async Task Refresh()
        {
            await Fake.Answer("list_conversations", Chats.DeepClone());
            await Fake.Answer("projects_list", Projects.DeepClone());
        }
        public void Dispose() => folder.Dispose();
    }
    private static void Test(Func<Setup, Task> test) => Pump.Run(async () =>
    {
        Language.Current = "zh-CN";
        using var setup = new Setup();
        await setup.Load();
        await test(setup);
    });
    private static string[] Keys(Setup s, string query = "", bool archive = false) => [.. Sidebar.Rows(s.Library, query, archive).Select(row => row.Key)];

    [TestMethod]
    public void The_sidebar_groups_chats_by_project() => Test(async s =>
    {
        CollectionAssert.AreEqual(new[] { "memory", "files", "projects", "project home", "chat b", "chat c", "project math", "chat a", "archive" }, Keys(s));
        s.Library.SetFolded("math", true);
        CollectionAssert.DoesNotContain(Keys(s), "chat a");
        Assert.AreEqual("""["math"]""", Json.Write(s.Store["foldedProjects"]));
        CollectionAssert.Contains(Keys(s, archive: true), "archived old");
        await Task.CompletedTask;
    });

    [TestMethod]
    public void Search_finds_every_word_and_ignores_accents() => Test(async s =>
    {
        CollectionAssert.AreEqual(new[] { "found", "chat a" }, Keys(s, "函数 二次"));
        CollectionAssert.AreEqual(new[] { "found", "chat c" }, Keys(s, "cafe"));
        CollectionAssert.AreEqual(new[] { "found", "nothing" }, Keys(s, "化学"));
        await Task.CompletedTask;
    });

    [TestMethod]
    public void Only_the_last_chat_asked_for_opens() => Test(async s =>
    {
        s.Library.Open("a");
        s.Library.Open("b");
        await s.Fake.Answer("read_conversation", new JsonArray(Setup.Row("1", "user", "甲")));
        var second = await s.Fake.Answer("read_conversation", new JsonArray(Setup.Row("2", "user", "乙")));
        await s.Library.Work.Idle();
        Assert.AreEqual("b", second["id"].Text());
        Assert.AreEqual("b", s.Library.Current.Id);
        Assert.AreEqual("乙", s.Library.Current.Messages.Single().Text);
        CollectionAssert.DoesNotContain(s.Fake.Commands, "memory_finish", "the chat in between never opened");
    });

    [TestMethod]
    public void A_new_chat_wins_over_one_that_still_loads() => Test(async s =>
    {
        s.Library.Open("a");
        s.Library.NewChat("math");
        var fresh = s.Library.Current.Id;
        await s.Fake.Answer("read_conversation", new JsonArray());
        await s.Library.Work.Idle();
        Assert.AreEqual(fresh, s.Library.Current.Id);
        Assert.AreEqual("math", s.Library.Current.ProjectId);
        s.Library.NewChat("old");
        Assert.IsNull(s.Library.Current.ProjectId, "a chat cannot start in an archived project");
    });

    [TestMethod]
    public void Saves_send_only_what_changed() => Test(async s =>
    {
        s.Library.NewChat("math");
        var chat = s.Library.Current;
        var answer = new ChatMessage(new() { ["role"] = "assistant", ["text"] = "先", ["future"] = "kept" });
        chat.Add(new ChatMessage(new() { ["role"] = "user", ["text"] = "怎么解？" }), answer);
        s.Library.Save();
        Assert.AreEqual(chat.Id, s.Library.ShownChat, "the sidebar has it at once");
        answer.Text = "先看";
        s.Library.Save();
        var first = (await s.Fake.Answer("save_conversation", null))["data"];
        Assert.IsTrue(first.At("create").Flag());
        Assert.AreEqual("math", first.At("project_id").Text());
        Assert.AreEqual(2, first.At("changes").Items().Count());
        Assert.AreEqual("先看", first!["changes"]![1]!["message"]!["text"].Text(), "a save takes the newest text");
        Assert.AreEqual("kept", first["changes"]![1]!["message"]!["future"].Text());
        Assert.AreEqual(first["changes"]![0]!["id"].Text(), first["changes"]![1]!["anchor"].Text());
        var second = (await s.Fake.Answer("save_conversation", null))["data"];
        Assert.IsFalse(second.At("create").Flag());
        Assert.AreEqual(0, second.At("changes").Items().Count());
        answer.Text = "先看条件";
        s.Library.Save();
        var third = (await s.Fake.Answer("save_conversation", null))["data"];
        Assert.AreEqual("先看条件", third.At("changes").Items().Single().At("message").At("text").Text());
    });

    [TestMethod]
    public void A_full_disk_drops_only_the_files_that_were_refused() => Test(async s =>
    {
        var told = 0;
        s.Library.StorageFull += () => told++;
        s.Library.NewChat();
        JsonArray files = [new JsonObject { ["id"] = "kept" }, new JsonObject { ["id"] = "lost" }];
        s.Library.Files["kept"] = new() { Id = "kept" };
        s.Library.Files["lost"] = new() { Id = "lost" };
        s.Library.Current.Add(new ChatMessage(new() { ["role"] = "user", ["text"] = "看图", ["attachments"] = files }));
        s.Library.Save();
        await s.Fake.Fail("save_conversation", new JsonObject { ["code"] = "storage_full", ["message"] = "空间不够" });
        var stored = Setup.Row("1", "user", "看图");
        stored["message"]!["attachments"] = new JsonArray(new JsonObject { ["id"] = "kept" });
        await s.Fake.Answer("read_conversation", new JsonArray(stored));
        await s.Library.Work.Idle();
        Assert.AreEqual(1, told);
        Assert.AreEqual("kept", s.Library.Current.Messages[0].Body["attachments"].Items().Single().At("id").Text());
        Assert.IsEmpty(s.Library.Files);
        s.Library.Save();
        var next = (await s.Fake.Answer("save_conversation", null))["data"];
        Assert.IsFalse(next.At("changes").Items().Any(row => row!.ToJsonString().Contains("lost")));
    });

    [TestMethod]
    public void A_move_can_be_undone() => Test(async s =>
    {
        s.Library.SetFolded("home", true);
        var moving = s.Library.Move("a", "home");
        await s.Fake.Answer("conversation_move", null);
        await moving;
        Assert.AreEqual("home", s.Library.Chats["a"].ProjectId);
        Assert.IsFalse(s.Library.IsFolded("home"), "the project opens to show it");
        Assert.AreEqual("已移出「高二数学」", s.Library.Toast!.Text);
        var before = s.Library.Toast;
        before.Action!();
        var back = await s.Fake.Answer("conversation_move", null);
        await s.Library.Work.Idle();
        Assert.AreEqual("math", back["project_id"].Text());
        Assert.AreEqual("math", s.Library.Chats["a"].ProjectId);
        Assert.AreSame(before, s.Library.Toast, "undoing says nothing new");
    });

    [TestMethod]
    public void Projects_have_different_names_and_can_be_archived() => Test(async s =>
    {
        Assert.AreEqual("已有同名项目。", await s.Library.CreateProject("高二数学"));
        Assert.AreEqual("已有同名项目。", await s.Library.CreateProject("默认项目"));
        Assert.AreEqual("已有同名项目。", await s.Library.RenameProject("math", "高一"));
        s.Library.Archive(s.Library.Project("math")!, true);
        await s.Fake.Answer("project_archive", null);
        s.Projects = [Setup.Project("home", "默认", standard: true), Setup.Project("math", "高二数学", archived: true)];
        await s.Refresh();
        await s.Library.Work.Idle();
        CollectionAssert.DoesNotContain(Keys(s), "chat a");
        Assert.AreEqual("「高二数学」已归档，里面的对话还在", s.Library.Toast!.Text);
        s.Library.Visit("a", _ => true);
        Assert.AreEqual("恢复并打开", s.Library.Toast!.Label);
    });

    [TestMethod]
    public void A_deleted_chat_is_never_saved_again() => Test(async s =>
    {
        s.Library.Open("a");
        await s.Fake.Answer("read_conversation", new JsonArray(Setup.Row("1", "user", "甲")));
        await s.Library.Work.Idle();
        var gone = s.Library.Current;
        var deleting = s.Library.Delete("a");
        await s.Fake.Answer("delete_conversation", null);
        await deleting;
        Assert.IsTrue(gone.IsGone);
        Assert.AreNotEqual("a", s.Library.Current.Id);
        Assert.AreEqual("math", s.Library.Current.ProjectId);
        var failing = s.Library.Delete("b");
        await s.Fake.Fail("delete_conversation", "坏了");
        await failing;
        Assert.AreEqual("删除失败，请重试。", s.Library.Toast!.Text);
        Assert.IsTrue(s.Library.Chats.ContainsKey("b"));
    });

    [TestMethod]
    public void Names_and_failures_of_the_open_chat() => Test(async s =>
    {
        var renaming = s.Library.Rename("a", "顶点式");
        await s.Fake.Answer("rename_conversation", null);
        Assert.IsNull(await renaming);
        Assert.AreEqual("顶点式", s.Library.Title(s.Library.Chats["a"]));
        renaming = s.Library.Rename("a", "又一个");
        await s.Fake.Fail("rename_conversation", "坏了");
        Assert.AreEqual("保存失败，请重试。", await renaming);
        Assert.AreEqual("顶点式", s.Library.Chats["a"].Title);
    });

    [TestMethod]
    public void Files_deleted_elsewhere_leave_the_open_chat() => Test(async s =>
    {
        var chat = new Chat(new() { Id = "x", Title = "x" }, [new() { Id = "1", Anchor = "1", Message = new() { ["text"] = "旧" } }, new() { Id = "2", Anchor = "1", Message = new() { ["text"] = "答" } }]);
        var (first, reply) = (chat.Messages[0], chat.Messages[1]);
        reply.Text = "答案还在长";
        chat.Merge([new() { Id = "1", Anchor = "1", Message = new() { ["text"] = "旧", ["attachment_deleted"] = true } }, new() { Id = "2", Anchor = "1", Message = new() { ["text"] = "答" } }], reply);
        Assert.AreNotSame(first, chat.Messages[0]);
        Assert.AreEqual("旧\n附件已删除", chat.Messages[0].ShownText);
        Assert.AreSame(reply, chat.Messages[1]);
        await Task.CompletedTask;
    });

    // Dragging a chat

    [TestMethod]
    public void A_whole_project_takes_a_dragged_chat() => Test(async s =>
    {
        var rows = Sidebar.Rows(s.Library, "", false);
        int At(string key) => rows.FindIndex(row => row.Key == key);
        var drag = new ChatDrag(s.Library, "a");
        foreach (var key in new[] { "project home", "chat b", "chat c" })
        {
            Assert.IsTrue(drag.Aim(rows, At(key)), key);
            Assert.AreEqual((At("project home"), At("chat c")), drag.Area(rows), "every line lights up the same area");
        }
        foreach (var key in new[] { "project math", "chat a", "memory", "projects", "archive" })
        {
            Assert.IsFalse(drag.Aim(rows, At(key)), key);
            Assert.IsNull(drag.Area(rows), key);
        }
        Assert.IsFalse(drag.Aim(rows, -1));
        // A chat without a project belongs to the standard one.
        drag = new ChatDrag(s.Library, "c");
        Assert.IsFalse(drag.Aim(rows, At("project home")));
        Assert.IsTrue(drag.Aim(rows, At("chat a")));
        await Task.CompletedTask;
    });

    [TestMethod]
    public void Days_in_the_sidebar()
    {
        Language.Current = "zh-CN";
        var now = new DateTime(2026, 12, 30, 0, 30, 0, DateTimeKind.Local);
        long Ago(int days) => new DateTimeOffset(now.AddDays(-days)).ToUnixTimeMilliseconds();
        Assert.AreEqual("今天", Sidebar.DayText(Ago(0), now));
        Assert.AreEqual("昨天", Sidebar.DayText(new DateTimeOffset(now.AddHours(-1)).ToUnixTimeMilliseconds(), now));
        Assert.AreEqual("12月25日", Sidebar.DayText(Ago(5), now));
        Assert.AreEqual("2025年11月25日", Sidebar.DayText(Ago(400), now));
        Language.Current = "en";
        Assert.AreEqual("25 Dec", Sidebar.DayText(Ago(5), now));
        Language.Current = "zh-CN";
    }
}
