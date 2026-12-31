using System.Text.Json.Nodes;

namespace StudyPal.Tests;

/// Memories, files and the developer panel.
[TestClass]
public sealed class BoardTests
{
    private sealed class Setup : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public Backend Backend { get; }
        public Library Library { get; }
        public DiskSpace Space { get; }
        public Memories Memories { get; }
        public FileShelf Shelf { get; }
        public List<Choice> Asked { get; } = [];
        public bool Agrees { get; set; } = true;
        public Setup()
        {
            Backend = new(Fake);
            Backend.Start("test", "0");
            Library = new(Backend, new(folder.Path));
            Space = new(Library, Backend);
            Task<bool> Ask(Choice choice)
            {
                Asked.Add(choice);
                return Task.FromResult(Agrees);
            }
            Memories = new(Library, Backend) { Ask = Ask };
            Shelf = new(Library, Backend, Space) { Ask = Ask };
            foreach (var (name, answer) in new (string, JsonNode?)[]
            {
                ("list_conversations", new JsonArray(Chat("a", "二次函数", "math"), Chat("b", "讲义", "home"))), ("projects_list", new JsonArray(Project("home", true), Project("math", false))),
                ("memory_enabled", true), ("memory_stats", null), ("memory_points", null), ("storage_stats", null),
                ("memory_model_state", new JsonObject { ["state"] = "ready", ["received"] = 1, ["total"] = 1 }),
            }) Fake.Always[name] = answer;
        }
        private static JsonObject Chat(string id, string title, string project) => new() { ["id"] = id, ["title"] = title, ["project_id"] = project, ["updated"] = 1, ["named"] = true, ["hasUser"] = true };
        private static JsonObject Project(string id, bool standard) => new() { ["id"] = id, ["name"] = id, ["is_default"] = standard, ["archived"] = false, ["count"] = 0 };
        public void Dispose() => folder.Dispose();
    }
    private static void Test(Func<Setup, Task> test) => Pump.Run(async () =>
    {
        Language.Current = "zh-CN";
        using var setup = new Setup();
        setup.Library.Load();
        await setup.Library.Work.Idle();
        await test(setup);
    });
    private static async Task Until(Func<bool> done)
    {
        for (var i = 0; i < 400 && !done(); i++) await Task.Delay(5);
        Assert.IsTrue(done());
    }

    private static JsonObject Note(string id, string? type, bool pinned = false, string scope = "global", long daysAgo = 0) =>
        new() { ["id"] = id, ["text"] = "记忆 " + id, ["type"] = type, ["pinned"] = pinned, ["scope"] = scope, ["created_at"] = Ids.Now() - daysAgo * 86_400_000 };
    private static async Task Open(Setup s, params JsonObject[] notes)
    {
        var opened = s.Memories.Open();
        await s.Fake.Answer("memory_list", new JsonArray([.. notes]));
        await opened;
    }

    [TestMethod]
    public void Memories_are_grouped_with_the_pinned_ones_first() => Test(async s =>
    {
        await Open(s, Note("1", "weakness"), Note("2", "goal", pinned: true), Note("3", "something new"), Note("4", "weakness", scope: "project:math", daysAgo: 10), Note("5", null));
        Assert.AreEqual("置顶:2 容易卡住的地方:1,4 其他:3,5", string.Join(" ", s.Memories.Groups.Select(group => group.Name + ":" + string.Join(",", group.Items.Select(note => note.Id)))));
        s.Memories.Project = "math";
        CollectionAssert.AreEqual(new[] { "4" }, s.Memories.Found.Select(note => note.Id).ToArray());
        // Counted here as long as the backend says nothing.
        Assert.AreEqual((Memories.Days, 0, 5, 4), (s.Memories.Growth.Count, s.Memories.Growth[0], s.Memories.Growth[^1], s.Memories.Week));
    });

    [TestMethod]
    public void Only_the_last_search_for_memories_counts() => Test(async s =>
    {
        await Open(s, Note("1", "weakness"));
        s.Memories.Query = "负";
        s.Memories.Query = "负根";
        var first = await s.Fake.Next("memory_list");
        Assert.AreEqual("负根", first.Arguments.At("query").Text());
        s.Memories.Query = "";
        s.Fake.Send(PacketKind.Reply, first.Id, new JsonArray(Note("9", "goal")));
        await Task.Delay(50);
        CollectionAssert.AreEqual(new[] { "1" }, s.Memories.Found.Select(note => note.Id).ToArray());
    });

    [TestMethod]
    public void A_memory_that_was_not_saved_stays_open() => Test(async s =>
    {
        await Open(s, Note("1", "weakness"));
        var note = s.Memories.Notes[0];
        s.Memories.Editing = "1";
        var update = s.Memories.Update(note, " 新的 ");
        await s.Fake.Fail("memory_update", "memory_too_long");
        await update;
        Assert.AreEqual("1", s.Memories.Editing);
        Assert.IsNotNull(s.Library.Toast);
        await s.Memories.Update(note, "   ");
        Assert.AreEqual("1", s.Memories.Editing);
        // The same text is not worth a call.
        await s.Memories.Update(note, note.Text);
        Assert.IsNull(s.Memories.Editing);
    });

    [TestMethod]
    public void Nothing_is_deleted_without_a_yes() => Test(async s =>
    {
        await Open(s, Note("1", "weakness"));
        s.Agrees = false;
        await s.Memories.Remove(s.Memories.Notes[0]);
        await s.Memories.Clear();
        Assert.HasCount(2, s.Asked);
        Assert.IsTrue(s.Asked.All(choice => choice.Danger));
        CollectionAssert.DoesNotContain(s.Fake.Commands, "memory_delete");
        CollectionAssert.DoesNotContain(s.Fake.Commands, "memory_clear");
        s.Agrees = true;
        var removed = s.Memories.Remove(s.Memories.Notes[0]);
        // What is stored is shown again even after a failure.
        await s.Fake.Fail("memory_delete", "database_failed");
        await s.Fake.Answer("memory_list", new JsonArray(Note("1", "weakness")));
        await removed;
        Assert.HasCount(1, s.Memories.Notes);
    });

    [TestMethod]
    public void A_memory_names_each_conversation_once() => Test(async s =>
    {
        await Open(s, Note("1", "weakness"));
        var asked = s.Memories.Sources(s.Memories.Notes[0]);
        static JsonObject Source(string chat, string anchor) => new() { ["conversation_id"] = chat, ["anchor"] = anchor };
        await s.Fake.Answer("memory_sources", new JsonArray(Source("b", "1"), Source("a", "2"), Source("gone", "3"), Source("b", "4")));
        var found = await asked;
        Assert.AreEqual("b4 a2", string.Join(" ", found!.Select(source => source.Chat.Id + source.Anchor)));
    });

    private static JsonObject File(string id, long at, string kind = "image") => new() { ["id"] = id, ["name"] = id + ".png", ["kind"] = kind, ["conversation_id"] = "a", ["size"] = 10, ["created_at"] = at };
    private static JsonObject Session(string chat, long at) => new() { ["conversation_id"] = chat, ["cover_id"] = "c", ["count"] = 2, ["size"] = 20, ["latest_at"] = at };

    [TestMethod]
    public void Files_and_desk_photos_come_in_one_order_page_by_page() => Test(async s =>
    {
        s.Shelf.Load();
        await s.Fake.Answer("list_files", new JsonArray([.. Enumerable.Range(0, 40).Select(i => File("f" + i, 1000 - i))]));
        await s.Fake.Answer("camera_sessions", new JsonArray(Session("b", 999), Session("a", 5)));
        await Until(() => s.Shelf.Items is not null);
        Assert.AreEqual((40, true), (s.Shelf.Items!.Count, s.Shelf.More));
        // Entries of the same time keep the order of their sources.
        CollectionAssert.AreEqual(new[] { "f0", "f1", "camera-b", "f2" }, s.Shelf.Items.Take(4).Select(item => item.Id).ToArray());
        var next = s.Shelf.Next();
        var request = await s.Fake.Next("list_files");
        Assert.AreEqual(40, (int)request.Arguments.At("offset").Number()!);
        s.Fake.Send(PacketKind.Reply, request.Id, new JsonArray(File("last", 6)));
        await next;
        Assert.AreEqual((43, false), (s.Shelf.Items!.Count, s.Shelf.More));
        CollectionAssert.AreEqual(new[] { "f39", "last", "camera-a" }, s.Shelf.Items.Skip(40).Select(item => item.Id).ToArray());
    });

    [TestMethod]
    public void A_later_filter_replaces_an_earlier_one() => Test(async s =>
    {
        s.Shelf.Kind = "pdf";
        var early = await s.Fake.Next("list_files");
        s.Shelf.Kind = "text";
        var late = await s.Fake.Next("list_files");
        Assert.AreEqual("text", late.Arguments.At("kind").Text());
        s.Fake.Send(PacketKind.Reply, late.Id, new JsonArray(File("t", 1, "text")));
        s.Fake.Send(PacketKind.Reply, early.Id, new JsonArray(File("p", 2, "pdf")));
        await Until(() => s.Shelf.Items is not null);
        await Task.Delay(30);
        CollectionAssert.AreEqual(new[] { "t" }, s.Shelf.Items!.Select(item => item.Id).ToArray());
        CollectionAssert.DoesNotContain(s.Fake.Commands, "camera_sessions");
    });

    [TestMethod]
    public void Deleting_photos_takes_only_photos_of_that_conversation() => Test(async s =>
    {
        var removed = s.Shelf.Remove(new("camera-a", "", "camera", "a", 20, null, 2, "c", 1));
        static JsonObject Row(string id, string origin, string chat) => new() { ["id"] = id, ["name"] = id, ["origin"] = origin, ["conversation_id"] = chat };
        await s.Fake.Answer("list_files", new JsonArray(Row("1", "camera", "a"), Row("2", "upload", "a"), Row("3", "camera", "b"), Row("4", "camera", "a")));
        var arguments = await s.Fake.Answer("delete_files", null);
        Assert.AreEqual("""["1","4"]""", Json.Write(arguments.At("ids")));
        await removed;
        Assert.IsTrue(s.Asked.Single().Danger);
    });

    [TestMethod]
    public void The_developer_panel_follows_new_turns() => Test(async s =>
    {
        s.Fake.Always["set_developer_mode"] = true;
        var developer = new Developer(s.Library, s.Backend);
        developer.Toggle();
        await Until(() => developer.Enabled);
        Assert.IsTrue(developer.HasDemo && s.Library.Store["developerMode"].Flag() == true);
        developer.Open = true;
        static JsonObject Turn(string id) => new() { ["turn_id"] = id };
        await s.Fake.Answer("developer_turns", new JsonArray(Turn("one")));
        await Until(() => developer.Rows.Count == 1);
        developer.Select("one");
        s.Fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "developer-turn", ["payload"] = null });
        await s.Fake.Answer("developer_turns", new JsonArray(Turn("two"), Turn("one")));
        await Until(() => developer.Rows.Count == 2);
        Assert.AreEqual("one", Developer.Id(developer.Current));
        developer.Toggle();
        await Until(() => !developer.Enabled);
        Assert.IsTrue(!developer.Open && developer.Rows.Count == 0);
    });
}
