using System.Text.Json.Nodes;

namespace StudyPal.Tests;

[TestClass]
public sealed class SettingsTests
{
    [TestInitialize] public void Chinese() => Language.Current = "zh-CN";
    [TestCleanup] public void Back() => Language.Current = "zh-CN";

    private sealed class Room : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public FakeSpeaker Speaker { get; } = new();
        public Settings Settings { get; }
        public Store Store { get; }
        public SettingsDraft Draft { get; }
        public List<Choice> Asked { get; } = [];
        public bool Answer { get; set; }
        public List<string> Unsaved { get; } = [];
        public Room(JsonObject? saved = null)
        {
            Fake.Always["tutor_profiles"] = JsonNode.Parse("""{"profiles":[{"name":"小派老师","prompt":"标准"},{"name":"英语老师","prompt":"英语"}],"legacy":[]}""");
            Fake.Always["list_devices"] = JsonNode.Parse("""{"camera":["A","B"],"microphone":["M"]}""");
            Fake.Always["list_camera_modes"] = JsonNode.Parse("[[1920,1080,30.0],[3840,2160,29.97]]");
            Fake.Always["storage_stats"] = JsonNode.Parse("""{"limit":10000000000,"used":1000000000,"by_kind":{},"state":"ok"}""");
            Fake.Always["preview_instruction"] = "完整提示";
            Fake.Always["project_key"] = "••••";
            foreach (var command in new[] { "validate_wake_words", "save_service_key", "check_service", "cancel_wake_training", "opencode_models" }) Fake.Always[command] = null;
            var backend = new Backend(Fake);
            backend.Start("test", "0");
            Store = new(folder.Path);
            if (saved is not null) Store["prefs"] = saved;
            Settings = new(Store);
            Settings.Load(backend);
            var library = new Library(backend, Store);
            Draft = new(Settings, backend, new DiskSpace(library, backend), Speaker)
            {
                Ask = choice =>
                {
                    Asked.Add(choice);
                    return Task.FromResult(Answer);
                },
            };
            Draft.Unsaved += Unsaved.Add;
        }
        public JsonNode? Kept => new Store(folder.Path)["prefs"];
        /// A folder with this name keeps the settings from being saved.
        public string Blocked => Path.Combine(folder.Path, "interface.json.new");
        public int Count(string command) => Fake.Commands.Count(name => name == command);
        public void Dispose() => folder.Dispose();
    }
    private static async Task Until(Func<bool> done)
    {
        for (var i = 0; i < 400 && !done(); i++) await Task.Delay(5);
        Assert.IsTrue(done());
    }

    [TestMethod]
    public void The_dialog_says_when_the_file_cannot_be_written() => Pump.Run(async () =>
    {
        using var room = new Room();
        Directory.CreateDirectory(room.Blocked);
        await room.Draft.Open();
        room.Draft.Set("theme", "dark");
        await Until(() => room.Draft.Wrong);
        StringAssert.Contains(room.Draft.Note, "无法读写设置文件");
        // Closing tries once more, and says it where it can still be seen.
        room.Draft.Close();
        await Until(() => room.Unsaved.Count > 0);
        StringAssert.Contains(room.Unsaved[^1], "无法读写设置文件");
        // Nothing has to change again for the next try.
        Directory.Delete(room.Blocked);
        await room.Draft.Open();
        room.Draft.Save();
        await Until(() => room.Kept.At("theme").Text() == "dark");
        Assert.IsFalse(room.Draft.Wrong);
    });

    [TestMethod]
    public void Changes_are_saved_by_themselves() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open();
        Assert.IsNull(room.Kept, "looking changes nothing");
        Assert.AreEqual("", draft.Values["nickname"]);
        List<string> changed = [];
        room.Settings.Changed += changed.Add;
        draft.Set("theme", "dark");
        await Until(() => draft.Saved && draft.Note == "设置已保存");
        Assert.AreEqual("dark", room.Kept.At("theme").Text());
        CollectionAssert.AreEqual(new[] { "theme" }, changed);
        draft.Set("nickname", " 小明 ", typing: true);
        Assert.IsFalse(draft.Saved);
        await Task.Delay(100);
        Assert.AreEqual("本地用户", room.Kept.At("nickname").Text(), "not while typing");
        draft.Close();
        await draft.Idle();
        Assert.AreEqual("小明", room.Kept.At("nickname").Text(), "closing saves at once");
        Assert.IsEmpty(room.Unsaved);
    });

    [TestMethod]
    public void What_cannot_be_saved_keeps_its_last_good_value() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open(SettingsPage.Api);
        var good = room.Settings.Api("chat");
        draft.SetUrl("http://example.com/v1");
        draft.SetKey("typed");
        draft.Set("theme", "dark");
        draft.Save();
        await draft.Idle();
        Assert.IsTrue(draft.Wrong && !draft.Saved);
        Assert.AreEqual((good, "dark"), (room.Settings.Api("chat"), room.Settings.Theme), "the rest is saved");
        Assert.AreEqual(0, room.Count("save_service_key"), "and no key for a wrong address");
        draft.SetPrompt(" ");
        draft.Save();
        await draft.Idle();
        Assert.AreEqual("标准", room.Settings.All.Profiles[0].Prompt);
        draft.Close();
        StringAssert.Contains(room.Unsaved.Single(), "请填写系统提示词");
    });

    [TestMethod]
    public void Keys_belong_to_their_address() => Pump.Run(async () =>
    {
        using var room = new Room();
        room.Fake.Always.Remove("save_service_key");
        var draft = room.Draft;
        await draft.Open(SettingsPage.Api);
        await Until(() => draft.Dots == "••••");
        Assert.AreEqual("", draft.Key);
        // Typed and taken back at once: the saved key stays.
        draft.SetKey("x");
        draft.SetKey("");
        draft.Save();
        Assert.AreEqual(0, room.Count("save_service_key"));
        draft.SetKey(" first ");
        draft.Save();
        var saved = await room.Fake.Answer("save_service_key", null);
        Assert.AreEqual(("chat", "https://api.deepseek.com/chat/completions", "first"), (saved.At("service").Text(), saved.At("url").Text(), saved.At("key").Text()));
        await Until(() => draft.Saved);
        draft.Save();
        Assert.AreEqual(1, room.Count("save_service_key"), "saved once");
        draft.SetKey("");
        draft.Save();
        Assert.AreEqual("", (await room.Fake.Answer("save_service_key", null)).At("key").Text(), "emptied on purpose");
        await draft.Idle();
        draft.SetKey("second");
        draft.SetUrl("https://example.com/v1");
        Assert.AreEqual("", draft.Key, "a key belongs to its address");
        draft.Save();
        await draft.Idle();
        Assert.AreEqual(2, room.Count("save_service_key"));
        Assert.IsFalse(Json.Write(room.Kept).Contains("first") || Json.Write(room.Kept).Contains("second"), "keys are never among the settings");
        draft.Close();
    });

    [TestMethod]
    public void Another_provider_fills_in_its_values() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open(SettingsPage.Api);
        Assert.AreEqual("deepseek", draft.Provider);
        draft.SetService("tts");
        Assert.IsTrue(draft.BuiltIn);
        draft.SetVoice("tide");
        draft.SetProvider("zhipu");
        Assert.AreEqual((new ServiceEndpoint("https://open.bigmodel.cn/api/paas/v4", "glm-tts", "zhipu"), ""), (draft.Api, draft.Values["voice"]));
        draft.SetProvider("deepseek");
        draft.SetUrl("https://example.com/v1");
        Assert.AreEqual("compatible", draft.Provider);
        draft.SetProvider("deepseek");
        draft.SetVoice("custom");
        draft.Save();
        await draft.Idle();
        Assert.IsTrue(draft.CustomVoice && draft.Wrong, "a custom voice needs its name");
        draft.Set("voice", "mine");
        draft.SetService("chat");
        draft.SetProvider("opencode");
        await draft.Idle();
        Assert.AreEqual(("opencode", Providers.GoModel, "mine"), (draft.Provider, draft.Api.Model, room.Settings.All["voice"]));
        draft.Close();
        foreach (var (address, provider) in new[] { ("", "deepseek"), ("https://api.deepseek.com:8443", "compatible"), ("https://opencode.ai/zen/go/v1", "opencode"), ("http://127.0.0.1:9/inference/go", "opencode"), ("https://opencode.ai/inference/gone", "compatible"), ("https://example.com/inference/go", "compatible"), ("x", "compatible") })
            Assert.AreEqual(provider, Providers.Chat(address), address);
    });

    [TestMethod]
    public void Devices_and_their_sizes() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open();
        await Until(() => draft.CameraModes.Count == 2);
        CollectionAssert.AreEqual(new[] { "A", "B" }, draft.Devices["camera"].ToArray());
        Assert.AreEqual("1920 × 1080 · 30 fps（默认）", draft.CameraModes[0].Label);
        draft.SetCamera("B");
        await Until(() => draft.CameraModes.Count == 2);
        draft.SetResolution("3840x2160");
        await Until(() => draft.Saved);
        Assert.AreEqual(("B", "3840x2160"), (room.Settings.All["camera"], room.Settings.All.Resolution("B")));
        draft.SetCamera("");
        Assert.AreEqual(CameraMode.Usual, draft.Resolution);
        draft.Close();
    });

    [TestMethod]
    public void Profiles_can_be_added_and_deleted() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open(SettingsPage.Chat);
        Assert.IsNotNull(draft.AddProfile(" "));
        Assert.IsNotNull(draft.AddProfile("小派老师"));
        Assert.IsNull(draft.AddProfile(" 我的 "));
        Assert.AreEqual(("我的", "标准", 3), (draft.Values["configName"], draft.Prompt, draft.Values.Profiles.Count));
        draft.SetPrompt("只提问");
        await draft.DeleteProfile();
        Assert.HasCount(3, draft.Values.Profiles, "asks first");
        Assert.IsTrue(room.Asked.Single().Danger);
        draft.Save();
        await draft.Idle();
        Assert.AreEqual("只提问", room.Settings.Options().At("systemPrompt").Text());
        room.Answer = true;
        foreach (var _ in Enumerable.Range(0, 4)) await draft.DeleteProfile();
        Assert.HasCount(1, draft.Values.Profiles, "one stays");
        draft.Close();
    });

    [TestMethod]
    public void A_new_wake_word_is_checked_and_trained() => Pump.Run(async () =>
    {
        using var room = new Room();
        room.Fake.Always.Remove("validate_wake_words");
        var draft = room.Draft;
        await draft.Open(SettingsPage.Voice);
        draft.SetCustomWake("㐀");
        draft.Save();
        await room.Fake.Fail("validate_wake_words", "唤醒模型词典中没有 㐀");
        await draft.Idle();
        Assert.AreEqual((true, "", "㐀"), (draft.Wrong, room.Settings.All["customWake"], draft.Values["customWake"]));
        Assert.IsEmpty(room.Asked);
        draft.SetCustomWake("小星星");
        room.Answer = true;
        draft.Save();
        await room.Fake.Answer("validate_wake_words", null);
        var asked = await room.Fake.Next("train_wake_word");
        StringAssert.Contains(room.Asked.Single().Detail, "小星星");
        Assert.AreEqual("小星星", asked.Arguments.At("request").At("phrase").Text());
        var channel = (ulong)asked.Arguments.At("events").Number()!.Value;
        room.Fake.Send(PacketKind.Channel, channel, new JsonObject { ["step"] = 3, ["phase"] = "listen", ["message"] = "" });
        await Until(() => draft.Training!.Step == 3);
        Assert.AreEqual("这次轻声一点", draft.Training!.Guide);
        room.Fake.Send(PacketKind.Reply, asked.Id, new JsonObject { ["phrase"] = "小星星", ["microphone"] = "", ["level"] = 1 });
        await Until(() => draft.Training is null);
        Assert.IsTrue(draft.IsTrained);
        await Until(() => draft.Saved);
        Assert.AreEqual("小星星", room.Settings.All.TrainedWords.Single());
        // A word no longer used takes its training with it.
        draft.SetCustomWake("");
        draft.Save();
        await room.Fake.Answer("validate_wake_words", null);
        await draft.Idle();
        Assert.IsEmpty(room.Settings.All.WakeProfiles);
        Assert.HasCount(1, room.Asked);
        draft.Close();
    });

    [TestMethod]
    public void A_stopped_training_lets_go_of_the_microphone_first() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Draft;
        await draft.Open(SettingsPage.Voice);
        var resumed = 0;
        draft.PauseStudy = () => Task.FromResult<Action>(() => resumed++);
        await draft.Train();
        var training = draft.Training!;
        CollectionAssert.AreEqual(new[] { "小派", "Hey Pal" }, training.Words.ToArray());
        var first = await room.Fake.Next("train_wake_word");
        training.Start("Hey Pal");
        await Until(() => room.Count("cancel_wake_training") == 1);
        Assert.AreEqual(1, room.Count("train_wake_word"), "one at a time");
        room.Fake.Send(PacketKind.Failed, first.Id, "已取消");
        var second = await room.Fake.Next("train_wake_word");
        Assert.AreEqual("Hey Pal", second.Arguments.At("request").At("phrase").Text());
        draft.Close();
        await Until(() => room.Count("cancel_wake_training") == 2);
        Assert.AreEqual(0, resumed);
        room.Fake.Send(PacketKind.Reply, second.Id, new JsonObject { ["phrase"] = "Hey Pal", ["microphone"] = "", ["level"] = 1 });
        await Until(() => resumed == 1);
        Assert.IsEmpty(room.Settings.All.WakeProfiles, "stopping keeps nothing");
    });

    [TestMethod]
    public void The_voice_can_be_heard() => Pump.Run(async () =>
    {
        using var room = new Room();
        room.Fake.Always["preview_voice"] = Convert.ToBase64String(new byte[4800]);
        var draft = room.Draft;
        await draft.Open(SettingsPage.Voice);
        draft.Set("rate", 1.5);
        await draft.Preview();
        Assert.AreEqual((36_000, "正在试听"), (room.Speaker.Pieces.Single().Rate, draft.VoiceFeedback));
        room.Speaker.EndFirst();
        Assert.AreEqual("试听结束", draft.VoiceFeedback);
        await draft.Preview();
        var stops = room.Speaker.Stops;
        draft.Close();
        Assert.AreEqual(stops + 1, room.Speaker.Stops, "closing ends it");
    });

    [TestMethod]
    public void Diagnostics_name_nothing_private()
    {
        var text = new Prefs(Preferences.Read((JsonObject)JsonNode.Parse("""
            {"nickname":"王同学","preferences":"秘密偏好","customWake":"小星星","configs":[{"name":"私人老师","prompt":"秘密提示"}],"apis":{"chat":{"url":"https://private.example.com/v1","model":"m"}}}
            """)!, [], [])).Diagnostics;
        foreach (var secret in new[] { "王同学", "秘密", "小星星", "私人", "private.example.com" }) Assert.DoesNotContain(secret, text);
        StringAssert.Contains(text, "custom wake word true");
        StringAssert.Contains(text, "chat: compatible, model m");
    }

    [TestMethod]
    public void Only_training_for_words_in_use_counts()
    {
        var prefs = new Prefs(Preferences.Read((JsonObject)JsonNode.Parse("""
            {"wakeProfiles":[{"phrase":"小派","microphone":"A","level":1},{"phrase":"小派","microphone":"B","level":0},{"phrase":"hello friend","microphone":"A","level":1}]}
            """)!, [], []));
        CollectionAssert.AreEqual(new[] { "小派" }, prefs.TrainedWords.ToArray());
        prefs["customWake"] = "Hello Friend";
        CollectionAssert.AreEqual(new[] { "hello friend" }, prefs.TrainedWords.ToArray());
    }
}
