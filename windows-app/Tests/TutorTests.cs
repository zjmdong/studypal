using System.Text;
using System.Text.Json.Nodes;

namespace StudyPal.Tests;

/// A speaker that plays only when the test says so.
sealed class FakeSpeaker : ISpeaker
{
    public List<(int Rate, byte[] Samples, Action<bool> Ended)> Pieces { get; } = [];
    public int Stops { get; private set; }
    public double Latency => 40;
    public void Play(int rate, byte[] samples, Action<bool> ended) => Pieces.Add((rate, samples, ended));
    public void Stop() => Stops++;
    public void EndFirst(bool ok = true)
    {
        var ended = Pieces[0].Ended;
        Pieces.RemoveAt(0);
        ended(ok);
    }
}

[TestClass]
public sealed class TutorTests
{
    [TestInitialize] public void Chinese() => Language.Current = "zh-CN";
    [TestCleanup] public void Back() => Language.Current = "zh-CN";

    /// Everything a conversation needs, on a backend that answers what the test does not look at.
    private sealed class Room : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public FakeSpeaker Speaker { get; } = new();
        public Backend Backend { get; }
        public Settings Settings { get; }
        public Library Library { get; }
        public Tutor Tutor { get; }
        public Room(JsonNode? models = null)
        {
            foreach (var command in new[] { "save_conversation", "cancel_text", "set_conversation_settings", "conversation_context", "conversation_usage", "check_service" }) Fake.Always[command] = null;
            Fake.Always["storage_check"] = new JsonObject { ["ok"] = true };
            Fake.Always["conversation_compactions"] = new JsonArray();
            Fake.Always["conversation_settings"] = new JsonObject { ["model"] = "", ["effort"] = "none", ["later"] = 1 };
            Fake.Always["tutor_profiles"] = JsonNode.Parse("""{"profiles":[{"name":"小派老师","prompt":"P"}],"legacy":[]}""");
            Fake.Always["chat_models"] = models ?? JsonNode.Parse("""[{"id":"a","name":"deepseek-flash","image":true,"thinking":["none","low","high"],"always":false},{"id":"b","name":"Blind","image":false,"thinking":[],"always":true}]""");
            Backend = new(Fake);
            Backend.Start("test", "0");
            var store = new Store(folder.Path);
            Settings = new(store);
            Library = new(Backend, store);
            Tutor = new(Library, Backend, Settings, Speaker);
            Settings.Load(Backend);
            Tutor.Opened();
        }
        public async Task<(FakeBackend.Request Request, ulong Channel, int Id)> Ask(string question)
        {
            Tutor.Draft.Text = question;
            Tutor.Send();
            var request = await Fake.Next("ask_text");
            return (request, (ulong)request.Arguments.At("events").Number()!.Value, (int)request.Arguments.At("request").At("id").Number()!.Value);
        }
        public void Say(ulong channel, string kind, JsonNode? data = null) => Fake.Send(PacketKind.Channel, channel, new JsonObject { ["kind"] = kind, ["data"] = data ?? new JsonObject() });
        public void Answer(ulong channel, string text) => Say(channel, "answer", new JsonObject { ["text"] = text, ["ms"] = 5 });
        /// Lets everything that has arrived be handled.
        public static Task Settle() => Task.Delay(30);
        public void Dispose() => folder.Dispose();
    }

    [TestMethod]
    public void A_question_is_saved_first_and_its_answer_grows() => Pump.Run(async () =>
    {
        using var room = new Room();
        var (request, channel, id) = await room.Ask("  为什么 $x^2$ 有两个解？再讲讲二次方程的图像吧\n");
        var asked = request.Arguments.At("request");
        Assert.AreEqual("为什么 $x^2$ 有两个解？再讲讲二次方程的图像吧", asked.At("question").Text());
        Assert.AreEqual(room.Library.Current.Id, asked.At("conversation_id").Text());
        Assert.AreEqual(room.Library.Current.Messages[0].Id, asked.At("anchor").Text());
        Assert.AreEqual((false, "P", "zh-CN"), (asked.At("speak").Flag(), asked.At("options").At("systemPrompt").Text(), asked.At("options").At("language").Text()));
        Assert.AreEqual("https://api.deepseek.com/chat/completions deepseek-flash", $"{asked.At("options").At("apis").At("chat").At("url").Text()} {asked.At("options").At("apis").At("chat").At("model").Text()}");
        Assert.IsLessThan(room.Fake.Commands.IndexOf("ask_text"), room.Fake.Commands.IndexOf("save_conversation"));
        // Letters outside the basic plane count as one.
        Assert.AreEqual("为什么 $x^2$ 有两个解？再讲讲二次方程的图", room.Library.Current.Title);
        Assert.IsTrue(room.Tutor is { Pending: true, Reply: null, Stops: true } && room.Tutor.Draft.IsEmpty);

        room.Answer(channel, "先看左边。");
        room.Answer(channel, "两边开方。");
        await Room.Settle();
        Assert.AreEqual("先看左边。两边开方。", room.Tutor.Reply!.Text);
        room.Say(channel, "complete");
        await Room.Settle();
        var reply = room.Library.Current.Messages[1];
        Assert.AreEqual((false, null, 5.0), (room.Tutor.Pending, room.Tutor.Reply, reply.Body.At("timing").At("caption").Number()));
        Assert.IsNotNull(reply.Body.At("timing").At("total").Number());
        Assert.AreEqual(reply.Anchor, room.Library.Current.Messages[0].Id);
        // Nothing of a finished turn can change it.
        room.Answer(channel, "太晚了");
        room.Fake.Send(PacketKind.Failed, request.Id, new JsonObject { ["code"] = "x", ["message"] = "太晚了" });
        await Room.Settle();
        Assert.AreEqual("先看左边。两边开方。", reply.Text);
        Assert.IsFalse(room.Tutor.Failed);
    });

    [TestMethod]
    public void A_stopped_turn_never_speaks_again() => Pump.Run(async () =>
    {
        using var room = new Room();
        var (first, channel, id) = await room.Ask("一");
        room.Answer(channel, "说到一半");
        await Room.Settle();
        room.Tutor.Stop();
        var cut = room.Library.Current.Messages[1];
        Assert.AreEqual((false, "已停止回答"), (room.Tutor.Pending, room.Tutor.Status));
        Assert.Contains("cancel_text", room.Fake.Commands);
        room.Answer(channel, "迟到");
        room.Say(channel, "complete");
        await Room.Settle();
        Assert.AreEqual("说到一半", cut.Text);

        var (second, other, next) = await room.Ask("二");
        Assert.IsGreaterThan(id, next);
        // The first turn ends only now, and its last words belong to nobody.
        room.Answer(channel, "迟到");
        room.Fake.Send(PacketKind.Failed, first.Id, new JsonObject { ["code"] = "cancelled", ["message"] = "已取消" });
        await Room.Settle();
        Assert.AreEqual((true, null, false), (room.Tutor.Pending, room.Tutor.Reply, room.Tutor.Failed));
        room.Answer(other, "第二个回答");
        await Room.Settle();
        Assert.AreEqual("第二个回答", room.Tutor.Reply!.Text);
        // Another conversation ends the turn of this one.
        room.Library.NewChat();
        room.Answer(other, "迟到");
        await Room.Settle();
        Assert.HasCount(0, room.Library.Current.Messages);
        Assert.AreEqual((false, ""), (room.Tutor.Pending, room.Tutor.Status));
    });

    [TestMethod]
    public void A_question_stopped_before_it_was_sent_is_not_sent() => Pump.Run(async () =>
    {
        using var room = new Room();
        await Room.Settle();
        room.Fake.Always.Remove("save_conversation");
        room.Tutor.Draft.Text = "先别发";
        room.Tutor.Send();
        await room.Fake.Next("save_conversation");
        room.Tutor.Stop();
        await Room.Settle();
        Assert.DoesNotContain("ask_text", room.Fake.Commands);
    });

    [TestMethod]
    public void A_failure_is_told_and_the_next_question_works() => Pump.Run(async () =>
    {
        using var room = new Room();
        var (request, channel, _) = await room.Ask("一");
        room.Say(channel, "reasoning", new JsonObject { ["delta"] = "想" });
        await Room.Settle();
        room.Fake.Send(PacketKind.Failed, request.Id, new JsonObject { ["code"] = "failed", ["message"] = "对话模型连接失败" });
        await Room.Settle();
        Assert.AreEqual((true, "对话模型连接失败", false), (room.Tutor.Failed, room.Tutor.Status, room.Tutor.Pending));
        Assert.AreEqual("stop", room.Library.Current.Messages[1].Body.At("steps").Items().Single().At("state").Text());
        await room.Ask("再问一次");
        Assert.AreEqual((false, true), (room.Tutor.Failed, room.Tutor.Pending));
    });

    // Steps

    [TestMethod]
    public void Thinking_and_tools_become_steps() => Pump.Run(async () =>
    {
        using var room = new Room();
        var (_, channel, _) = await room.Ask("看第 3 页");
        room.Say(channel, "reasoning", new JsonObject { ["delta"] = "先看" });
        room.Say(channel, "reasoning", new JsonObject { ["delta"] = "条件" });
        await Task.Delay(150);
        var reply = room.Tutor.Reply!;
        Assert.AreEqual(("先看条件", "正在思考"), (reply.Steps[0].Text, reply.Steps[0].Label(true)));
        room.Say(channel, "reasoning_done", new JsonObject { ["ms"] = 2600 });
        room.Say(channel, "tool_started", JsonNode.Parse("""{"call_id":"c","name":"read_pdf","file":"讲义.pdf","args_preview":"{\"pages\":\"3-4\"}"}"""));
        room.Say(channel, "tool_started", JsonNode.Parse("""{"call_id":"d","name":"search_memory","args":{"query":"判别式"}}"""));
        room.Say(channel, "tool_finished", JsonNode.Parse("""{"call_id":"c","ok":false,"ms":1234,"error":{"code":"page_out_of_range","message":"内部","params":{"total":2,"page":3}}}"""));
        await Room.Settle();
        Assert.AreEqual("已思考 3 秒", reply.Steps[0].Label(true));
        Assert.AreEqual(("读取 讲义.pdf 第 3-4 页", StepState.Fail, "这份 PDF 只有 2 页，没有第 3 页。"), (reply.Steps[1].Label(true), reply.Steps[1].State(true), reply.Steps[1].Reason));
        Assert.AreEqual(("查找记忆", "判别式", StepState.Run), (reply.Steps[2].Label(true), reply.Steps[2].Query, reply.Steps[2].State(true)));
        room.Answer(channel, "好。");
        await Room.Settle();
        Assert.AreEqual(StepState.Done, reply.Steps[2].State(true));
        // Neither the thinking nor file names are saved with the message.
        var saved = Json.Write(reply.Body.At("steps"));
        Assert.IsFalse(saved.Contains("条件") || saved.Contains("讲义") || saved.Contains("判别式"), saved);
        Assert.AreEqual(4.0, reply.Body.At("steps").Items().First().At("size").Number());
        room.Tutor.Cancel();
    });

    [TestMethod]
    public void The_thinking_of_an_old_turn_is_cut_up_again() => Pump.Run(async () =>
    {
        CollectionAssert.AreEqual(new[] { "ab", "中", "" }, Step.Cut("ab中", [2, 1, 0]));
        CollectionAssert.AreEqual(new[] { "ab中", "ab中" }, Step.Cut("ab中", [2, 2]));
        using var room = new Room();
        ChatMessage message = new((JsonObject)JsonNode.Parse("""{"role":"assistant","steps":[{"type":"think","size":2,"state":"run","new":1},{"type":"tool","name":"x"},{"type":"think","size":1,"ms":900}]}""")!, anchor: "turn");
        Assert.AreEqual("思考已停止", message.Steps[0].Label(false));
        var first = room.Tutor.LoadSteps(message);
        await room.Fake.Fail("turn_steps", new JsonObject { ["message"] = "x" });
        await first;
        Assert.IsTrue(message.Steps[0] is { Failed: true, Loaded: false });
        var second = room.Tutor.LoadSteps(message);
        await room.Fake.Answer("turn_steps", new JsonArray());
        await room.Fake.Answer("turn_reasoning", new JsonObject { ["text"] = "先看吧" });
        await second;
        Assert.AreEqual(("先看", "吧", true), (message.Steps[0].Text, message.Steps[2].Text, message.Steps[0].Loaded));
    });

    // Speech

    [TestMethod]
    public void Speech_is_played_in_order_and_stops_at_once() => Pump.Run(async () =>
    {
        using var room = new Room();
        room.Settings.Speak = true;
        var (request, channel, _) = await room.Ask("读给我听");
        Assert.IsTrue(request.Arguments.At("request").At("speak").Flag());
        room.Answer(channel, "好。");
        // One second in two packets that are cut in the middle of a sample.
        var sound = Enumerable.Repeat((short)1000, 24_000).SelectMany(BitConverter.GetBytes).ToArray();
        foreach (var part in new[] { sound[..24_001], sound[24_001..] }) room.Say(channel, "audio", new JsonObject { ["data"] = Convert.ToBase64String(part), ["ms"] = 700 });
        room.Say(channel, "complete");
        await Room.Settle();
        Assert.AreEqual("小派正在讲解", room.Tutor.Status);
        Assert.IsTrue(room.Tutor is { Pending: false, Speaking: true, Stops: true });
        Assert.AreEqual(48_000, room.Speaker.Pieces.Sum(p => p.Samples.Length));
        Assert.IsTrue(room.Speaker.Pieces.All(p => p.Rate == 24_000 && BitConverter.ToInt16(p.Samples, 2) == 800));
        Assert.IsGreaterThanOrEqualTo(740, room.Library.Current.Messages[1].Body.At("timing").At("voice").Number()!.Value);
        while (room.Speaker.Pieces.Count > 1) room.Speaker.EndFirst();
        Assert.IsTrue(room.Tutor.Speaking);
        room.Speaker.EndFirst();
        Assert.AreEqual((false, ""), (room.Tutor.Speaking, room.Tutor.Status));

        (_, channel, _) = await room.Ask("再读一次");
        room.Say(channel, "audio", new JsonObject { ["data"] = Convert.ToBase64String(sound), ["ms"] = 1 });
        await Room.Settle();
        room.Tutor.Stop();
        Assert.IsFalse(room.Tutor.Speaking);
        var late = room.Speaker.Pieces[0].Ended;
        var stops = room.Speaker.Stops;
        late(true);
        Assert.AreEqual("已停止回答", room.Tutor.Status);
        Assert.AreEqual(stops, room.Speaker.Stops);
    });

    [TestMethod]
    public void Long_speech_waits_its_turn_and_a_broken_device_ends_it()
    {
        var speaker = new FakeSpeaker();
        var player = new SpeechPlayer(speaker);
        var second = Convert.ToBase64String(new byte[48_000]);
        Assert.AreEqual(40, player.Play(second, "自然", 1, 100));
        Assert.AreEqual(1040, player.Play(second, "自然", 1, 100), 0.1);
        for (var i = 0; i < 8; i++) player.Play(second, "轻快", 1.5, 100);
        Assert.HasCount(7, speaker.Pieces);
        speaker.EndFirst();
        Assert.HasCount(7, speaker.Pieces);
        Assert.AreEqual((int)Math.Round(24_000 * 1.5 * 1.07), speaker.Pieces[^1].Rate);
        var done = 0;
        player.Finished(() => done++);
        speaker.EndFirst(ok: false);
        Assert.AreEqual((1, false), (done, player.Active));
    }

    [TestMethod]
    [TestCategory("Device")]
    public void The_real_speaker_ends_what_it_plays() => Pump.Run(async () =>
    {
        var speaker = new WaveSpeaker();
        List<bool> ended = [];
        // Silence, at two speeds.
        speaker.Play(24_000, new byte[9_600], ended.Add);
        speaker.Play(31_000, new byte[9_600], ended.Add);
        for (var i = 0; i < 200 && ended.Count < 2; i++) await Task.Delay(20);
        // Without a sound card both fail, and that is told too.
        Assert.HasCount(2, ended);
        speaker.Play(24_000, new byte[480_000], ended.Add);
        await Task.Delay(100);
        speaker.Stop();
        await Task.Delay(400);
        Assert.IsTrue(ended.Count == 2 || !ended[^1]);
    });

    // Files

    [TestMethod]
    public void Files_are_checked_before_they_are_added() => Pump.Run(async () =>
    {
        using var room = new Room();
        var draft = room.Tutor.Draft;
        Draft.Picture = data => Task.FromResult(data.Length == 0 ? null : "data:image/png;base64," + new string('A', data.Length));
        async Task<string> Wrong(params DraftSource[] sources)
        {
            room.Library.Hush();
            var before = draft.Files.Count();
            Assert.IsFalse(await draft.Add(sources));
            Assert.AreEqual((before, false), (draft.Files.Count(), draft.Importing));
            return room.Library.Toast!.Text;
        }
        Assert.AreEqual("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件", await Wrong(new DraftSource([1], "a.exe")));
        Assert.AreEqual("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件", await Wrong(new DraftSource([], "broken.png")));
        Assert.AreEqual("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件", await Wrong(new DraftSource([0xC4, 0xE3], "gbk.txt")));
        Assert.AreEqual("单个附件最大为 10 MB", await Wrong(new DraftSource("a.png", 11 << 20, () => throw new InvalidOperationException())));
        Assert.AreEqual("PDF 最大为 20 MB", await Wrong(new DraftSource("a.pdf", 21 << 20, () => throw new InvalidOperationException())));
        Assert.AreEqual("文本附件需要 1–40000 字", await Wrong(new DraftSource([0xEF, 0xBB, 0xBF, 32, 10], "empty.md")));
        Assert.AreEqual("文本附件需要 1–40000 字", await Wrong(new DraftSource(Encoding.UTF8.GetBytes(new string('字', 40_001)), "long.txt")));
        Assert.AreEqual("无法读取文件", await Wrong(new DraftSource(@"C:\there\is\nothing.txt")));

        Assert.IsTrue(await draft.Add([new([0xEF, 0xBB, 0xBF, .. Encoding.UTF8.GetBytes("好\n")], "a.TXT"), new([1], "b.png")]));
        Assert.AreEqual("好\n", draft.Files.First().Text);
        Assert.AreEqual("每条消息最多 6 个附件", await AfterFilling());
        async Task<string> AfterFilling()
        {
            Assert.IsTrue(await draft.Add([.. Enumerable.Range(0, 4).Select(i => new DraftSource([1], i + ".png"))]));
            return await Wrong(new DraftSource([1], "7.png"));
        }
        draft.Clear();
        // The pages of all files together are limited too.
        var adding = draft.Add([new([1], "p.pdf"), new([1], "x.png")]);
        await room.Fake.Answer("prepare_pdf", new JsonObject { ["id"] = "p", ["name"] = "p.pdf", ["images"] = Json.Array(Enumerable.Range(0, 12).Select(_ => (JsonNode?)"x")), ["text"] = "", ["pending_pdf"] = true });
        Assert.IsFalse(await adding);
        Assert.AreEqual("请减少本轮图片或 PDF 页数", room.Library.Toast!.Text);
        Assert.AreEqual("p", draft.Files.Single().Id);
        // What is read for a question that was given up is dropped.
        var late = draft.Add([new([1], "late.pdf")]);
        var request = await room.Fake.Next("prepare_pdf");
        draft.Clear();
        room.Fake.Send(PacketKind.Reply, request.Id, new JsonObject { ["id"] = "late" });
        Assert.IsFalse(await late);
        Assert.IsTrue(draft.IsEmpty && draft.AcceptsFiles);
    });

    [TestMethod]
    public void Files_go_with_the_question_unless_the_model_is_blind() => Pump.Run(async () =>
    {
        using var room = new Room();
        Draft.Picture = _ => Task.FromResult<string?>("data:image/png;base64,AA==");
        await Room.Settle();
        room.Tutor.Models.Choose(room.Tutor.Models.Models[1]);
        await room.Tutor.Draft.Add([new([1], "题.png")]);
        var wanted = 0;
        room.Tutor.Models.Wanted += () => wanted++;
        room.Tutor.Send();
        Assert.AreEqual((1, false, "这个模型看不了图，请先换一个再发送图片。"), (wanted, room.Tutor.Pending, room.Library.Toast!.Text));
        room.Tutor.Models.Choose(room.Tutor.Models.Models[0]);
        room.Tutor.Send();
        var request = (await room.Fake.Next("ask_text")).Arguments.At("request");
        Assert.AreEqual("请看一下我上传的材料。", request.At("question").Text());
        Assert.AreEqual("题.png", request.At("attachments").Items().Single().At("name").Text());
        Assert.DoesNotContain("base64", Json.Write(room.Library.Current.Messages[0].Body));
        room.Tutor.Cancel();
    });

    // Models and settings

    [TestMethod]
    public void The_choice_of_a_model_is_saved_for_its_chat() => Pump.Run(async () =>
    {
        using var room = new Room();
        await Room.Settle();
        var models = room.Tutor.Models;
        Assert.AreEqual(("DeepSeek Flash", true, "none", "思考关闭"), (models.Model!.Label, models.Adjustable, models.Effort, models.LevelName(models.Effort)));
        room.Fake.Always.Remove("set_conversation_settings");
        var saving = models.Save(effort: "high");
        Assert.AreEqual("high", models.Effort);
        Assert.AreEqual("""{"model":"","effort":"high","later":1}""", Json.Write((await room.Fake.Answer("set_conversation_settings", null)).At("settings")));
        await saving;
        // A model without that level goes back to none, and a refused choice does not stay.
        models.Choose(models.Models[1]);
        Assert.AreEqual(("b", "none", "这个模型会按它自己的方式回答"), (models.Model!.Id, models.Effort, models.Hint("none")));
        await room.Fake.Fail("set_conversation_settings", new JsonObject { ["message"] = "存不了" });
        await Room.Settle();
        Assert.AreEqual(("a", "high", "存不了"), (models.Model!.Id, models.Effort, room.Library.Toast!.Text));
    });

    [TestMethod]
    public void Settings_of_any_version_are_understood()
    {
        TutorProfile[] builtin = [new("小派老师", "标准 提示"), new("考前", "K")];
        JsonObject Read(string json) => Preferences.Read((JsonObject)JsonNode.Parse(json)!, builtin, ["旧 的\n提示"]);
        var fresh = Read("{}");
        Assert.AreEqual(("小派老师", 1.0, 80.0, "page", true), (fresh.At("configName").Text(), fresh.At("rate").Number(), fresh.At("volume").Number(), fresh.At("viewMode").Text(), fresh.At("updateAutomatic").Flag()));
        Assert.AreEqual("deepseek https://api.deepseek.com/v1/tools/tts", $"{fresh.At("apis").At("tts").At("provider").Text()} {fresh.At("apis").At("tts").At("url").Text()}");
        var old = Read("""{"rate":9,"volume":"x","theme":5,"later":{"a":1},"apis":{"chat":{"url":"https://api.deepseek.com/","model":""},"asr":{"url":"http://127.0.0.1:1/v1","provider":"new"}},"configs":[{"name":"我的","prompt":"旧的 提示，多一句"},{"name":" ","prompt":"x"}],"configName":"没有了","resolutions":{"c":"1x1","d":"1280x720"}}""");
        Assert.AreEqual((1.6, 80.0, "system"), (old.At("rate").Number(), old.At("volume").Number(), old.At("theme").Text()));
        Assert.AreEqual("""{"a":1}""", Json.Write(old.At("later")));
        Assert.AreEqual("""{"d":"1280x720"}""", Json.Write(old.At("resolutions")));
        Assert.AreEqual("https://api.deepseek.com/chat/completions deepseek-flash compatible", $"{old.At("apis").At("chat").At("url").Text()} {old.At("apis").At("chat").At("model").Text()} {old.At("apis").At("asr").At("provider").Text()}");
        CollectionAssert.AreEqual(new[] { "我的", "小派老师", "考前" }, old.At("configs").Items().Select(p => p.At("name").Text()).ToArray());
        Assert.AreEqual(("标准 提示\n，多一句", "我的"), (old.At("configs").Items().First().At("prompt").Text(), old.At("configName").Text()));
        // Once the profiles were added, a deleted one stays deleted.
        Assert.HasCount(1, Read("""{"tutorProfiles":2,"configs":[{"name":"我的","prompt":"P"}]}""").At("configs").Items());
        // Before there were profiles.
        var first = Read("""{"persona":"同桌学伴","systemPrompt":"多画图"}""");
        Assert.AreEqual("同桌学伴 · 耐心温和", first.At("configName").Text());
        StringAssert.EndsWith(first.At("configs").Items().Last().At("prompt").Text(), "多画图");

        foreach (var (address, fine) in new[] { ("https://a.b/v1", true), ("http://a.b/v1", false), ("http://localhost:8/v1", true), ("http://[::1]:8/v1", true), ("https://u:p@a.b/", false), ("https://a.b/?k=1", false), ("a.b", false), ("", false) })
            Assert.AreEqual(fine, Preferences.Problem(new(address, "m")) is null, address);
        Assert.IsNotNull(Preferences.Problem(new("https://a.b/v1", " ")));
        Assert.IsTrue(Preferences.IsOfficial("https://api.deepseek.com/x") && !Preferences.IsOfficial("https://api.deepseek.com.evil.cn/") && !Preferences.IsOfficial("http://api.deepseek.com"));
    }

    // Usage

    [TestMethod]
    public void Usage_is_added_up_once() => Pump.Run(async () =>
    {
        using var room = new Room();
        var usage = room.Tutor.Usage;
        static JsonObject Part(double input, double output, double cost, string turn = "") => new() { ["turn_id"] = turn, ["input"] = input, ["output"] = output, ["cost"] = new JsonObject { ["amount"] = cost, ["currency"] = "CNY" } };
        JsonObject Total(string last) => new() { ["input"] = 160, ["output"] = 0, ["last_turn_id"] = last, ["answer"] = Part(150, 0, 0.5), ["background"] = Part(10, 0, 0.1), ["cost"] = new JsonObject { ["amount"] = 0.6, ["currency"] = "CNY" } };
        await Room.Settle();
        room.Fake.Always["conversation_usage"] = Total("t1");
        usage.Load();
        await Room.Settle();
        Assert.AreEqual((160.0, null, 10.0), (usage.All!.Input, usage.Turn?.Id, usage.Background!.Input));
        usage.Add(Part(30, 5, 0.2, "t2"));
        usage.Add(Part(20, 5, 0.2, "t2"));
        Assert.AreEqual((210.0, 10.0, 200.0), (usage.All!.Input, usage.All.Output, usage.Answer!.Input));
        Assert.AreEqual(1.0, usage.All.Cost!.Amount, 1e-9);
        // The saved total has the turn in it now, although its end has not been told yet.
        room.Fake.Always["conversation_usage"] = Total("t2");
        room.Fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "background_usage", ["payload"] = new JsonObject { ["conversation_id"] = room.Library.Current.Id } });
        await Room.Settle();
        Assert.AreEqual(160.0, usage.All!.Input);
        Assert.AreEqual(50.0, usage.Turn!.Value.Tokens.Input);
    });

    [TestMethod]
    public void Numbers_are_written_for_people()
    {
        Assert.AreEqual("9,999 1 万 7.1 万", $"{Tokens.Count(9999)} {Tokens.Count(10_000)} {Tokens.Count(71_200)}");
        Assert.AreEqual("不到 ¥0.01 约 ¥1.23 $0.004", $"{new Money(0.001, "CNY").Text()} {new Money(1.234, "CNY").Text(true)} {new Money(0.0041, "USD").Text()}");
        Assert.IsNull(Tokens.Sum(new(1, 0, 0, 0, new(1, "CNY")), new(1, 0, 0, 0, null))!.Cost);
        Assert.AreEqual("0.5 秒 9.5 秒 12 秒", $"{Numbers.SecondsText(480)} {Numbers.SecondsText(9460)} {Numbers.SecondsText(11_800)}");
        Assert.AreEqual("0 MB 1 KB 1.5 MB 2 GB", $"{Numbers.Bytes(0)} {Numbers.Bytes(20)} {Numbers.Bytes(1.5e6)} {Numbers.Bytes(2e9)}");
        Language.Current = "en";
        Assert.AreEqual("999 7.1K 71.2K 712K 7.1M", $"{Tokens.Count(999)} {Tokens.Count(7100)} {Tokens.Count(71_200)} {Tokens.Count(712_000)} {Tokens.Count(7_100_000)}");
        var context = ContextUse.Read(JsonNode.Parse("""{"used":100,"limit":256000,"compact_at":200000,"parts":[{"key":"history","tokens":60}]}"""))!;
        Assert.AreEqual(("<0.1%", "50%", false, 60.0), (context.Share(100), context.Share(128_000), context.High, context.Parts["history"]));
    }

    [TestMethod]
    public void A_summary_belongs_after_its_turn() => Pump.Run(async () =>
    {
        using var room = new Room();
        var chat = room.Library.Current;
        ChatMessage Message(string role, string anchor) => new(new() { ["role"] = role, ["text"] = "x" }, anchor: anchor);
        chat.Add(Message("user", "1"), Message("assistant", "1"), Message("user", "2"));
        void Send(string state, string trigger) => room.Fake.Send(PacketKind.Event, 0, new JsonObject
        {
            ["event"] = "compaction", ["payload"] = new JsonObject { ["id"] = "c", ["conversation_id"] = chat.Id, ["state"] = state, ["trigger"] = trigger, ["before"] = 128_000, ["turns"] = 3 },
        });
        Send("started", "before_send");
        await Room.Settle();
        var row = room.Tutor.Usage.RowsAfter(chat.Messages[1], chat.Messages[2]).Single();
        Assert.IsEmpty(room.Tutor.Usage.RowsAfter(chat.Messages[0], chat.Messages[1]));
        Assert.AreEqual(("正在自动整理上下文", true, "50%"), (row.Label, room.Tutor.Usage.Summarizing, row.Rows(256_000)[1].Value));
        Send("failed", "before_send");
        await Room.Settle();
        Assert.AreEqual(("这次没有整理成功", false), (row.Label, room.Tutor.Usage.Summarizing));
    });

    // Storage

    [TestMethod]
    public void Nothing_is_deleted_without_a_yes() => Pump.Run(async () =>
    {
        using var room = new Room();
        var space = room.Tutor.Space;
        room.Fake.Always["storage_stats"] = JsonNode.Parse("""{"limit":2e9,"used":2e9,"by_kind":{"camera":1e9},"state":"full"}""");
        room.Fake.Always["storage_plan"] = JsonNode.Parse("""{"groups":[{"reason":"camera","count":3,"bytes":5e8}],"bytes":5e8,"remaining":1.5e9,"enough":true,"token":"T"}""");
        List<CleanQuestion> asked = [];
        space.Ask = question =>
        {
            asked.Add(question);
            return Task.FromResult(asked.Count > 1);
        };
        await space.Load();
        await Room.Settle();
        Assert.IsTrue(asked.Single() is { Needed: true, Bigger: true, Smaller: false });
        Assert.DoesNotContain("storage_clean", room.Fake.Commands);
        // The list was too old: a new one is shown before anything goes.
        var cleaning = space.Clean(2e9, true);
        await room.Fake.Fail("storage_clean", new JsonObject { ["code"] = "plan_expired", ["message"] = "x" });
        var arguments = await room.Fake.Answer("storage_clean", new JsonObject { ["bytes"] = 5e8 });
        Assert.IsTrue(await cleaning);
        Assert.AreEqual(("T", "清单已过期，请重新确认。", "已清理 500 MB"), (arguments.At("token").Text(), asked[^1].Note, room.Library.Toast!.Text));
        room.Fake.Always["storage_check"] = new JsonObject { ["ok"] = false };
        Assert.IsFalse(await room.Tutor.Draft.Add([new([65], "a.txt")]));
        Assert.IsTrue(room.Tutor.Draft.IsEmpty);
    });

    // The knob of the thinking level

    [TestMethod]
    public void The_knob_glides_and_never_jumps()
    {
        var glide = new Glide(0);
        Assert.IsFalse(glide.Point(0.54, 3));
        Assert.IsTrue(glide.Point(0.6, 3) && glide.Level == 1 && glide.Shown == 0);
        var (last, largest, time) = (0.0, 0.0, 0);
        while (!glide.Rests)
        {
            glide.Move(1 / 120.0);
            largest = Math.Max(largest, Math.Abs(glide.Shown - last));
            last = glide.Shown;
            Assert.IsLessThan(120, ++time);
        }
        Assert.AreEqual(1.0, glide.Shown);
        Assert.IsLessThan(0.12, largest);
        Assert.IsGreaterThan(20, time);
        // A trembling hand at the middle does not send it back.
        Assert.IsFalse(glide.Point(0.47, 3));
    }
}
