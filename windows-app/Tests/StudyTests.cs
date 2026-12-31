using System.Text.Json.Nodes;

namespace StudyPal.Tests;

[TestClass]
public sealed class StudyTests
{
    [TestInitialize] public void Chinese() => Language.Current = "zh-CN";

    /// A session on a backend that answers what the test does not look at.
    private sealed class Desk : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public FakeSpeaker Speaker { get; } = new();
        public Settings Settings { get; }
        public Library Library { get; }
        public Tutor Tutor { get; }
        public Study Study => Tutor.Study;
        public List<string> Toasts { get; } = [];
        public int Session { get; private set; }
        public ulong Frames { get; private set; }

        public Desk(bool image = true)
        {
            foreach (var command in new[] { "save_conversation", "set_conversation_settings", "conversation_context", "conversation_usage", "stop_session" }) Fake.Always[command] = null;
            Fake.Always["conversation_compactions"] = new JsonArray();
            Fake.Always["conversation_settings"] = new JsonObject { ["model"] = "", ["effort"] = "none" };
            Fake.Always["tutor_profiles"] = JsonNode.Parse("""{"profiles":[{"name":"小派老师","prompt":"P"}],"legacy":[]}""");
            Fake.Always["chat_models"] = new JsonArray(new JsonObject { ["id"] = "a", ["name"] = "a", ["image"] = image, ["thinking"] = new JsonArray("none", "high"), ["always"] = false });
            var backend = new Backend(Fake);
            backend.Start("test", "0");
            var store = new Store(folder.Path);
            Settings = new(store);
            Library = new(backend, store);
            Library.Toasted += () => { if (Library.Toast is { } toast) Toasts.Add(toast.Text); };
            Tutor = new(Library, backend, Settings, Speaker) { Study = { Denied = _ => false } };
            Settings.Load(backend);
            Tutor.Opened();
        }
        public void Change(Action<Prefs> change)
        {
            var next = Settings.All.Copy();
            change(next);
            Settings.Replace(next);
        }
        public async Task<JsonNode> Started(bool save = true)
        {
            var asked = await Fake.Answer("start_session", new JsonObject { ["save_camera"] = save });
            (Session, Frames) = ((int)asked.At("id").Number()!.Value, (ulong)asked.At("frames").Number()!.Value);
            await Settle();
            return asked;
        }
        /// A session with both devices on.
        public async Task Begin()
        {
            await Settle();
            Study.Begin();
            await Started();
            Say("camera", 0, new() { ["name"] = "Desk Cam" });
            Say("ready", 0, new() { ["name"] = "Desk Mic" });
            await Settle();
        }
        public void Say(string kind, int turn, JsonObject? data = null, int? session = null) =>
            Fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "tutor", ["payload"] = new JsonObject { ["session"] = session ?? Session, ["turn"] = turn, ["kind"] = kind, ["data"] = data ?? [] } });
        /// What was sent to the capture process since the last time, as "action value".
        public List<string> Sent()
        {
            var sent = Fake.Waiting.Where(r => r.Command == "sensor_command").ToList();
            foreach (var request in sent)
            {
                Fake.Waiting.Remove(request);
                Fake.Send(PacketKind.Reply, request.Id, null);
            }
            return [.. sent.Select(r => $"{r.Arguments.At("action").Text()} {r.Arguments.At("value").Text()}".Trim())];
        }
        public static Task Settle() => Task.Delay(40);
        public void Dispose() => folder.Dispose();
    }

    [TestMethod]
    public void A_question_about_the_paper_from_the_wake_word_to_a_follow_up() => Pump.Run(async () =>
    {
        using var desk = new Desk();
        await Desk.Settle();
        desk.Change(p => (p.Json["followUp"], p["camera"], p["viewMode"], p["viewTurn"]) = (true, "Desk Cam", "whole", "90"));
        desk.Change(p => p.SetResolution("Desk Cam", "3840x2160"));
        desk.Study.Begin();
        Assert.IsTrue(desk.Study.Live && desk.Study.Camera.IsWaiting && desk.Library.Live);
        Assert.AreEqual(("纸上学习", "正在连接学习设备…"), (desk.Library.Current.Title, desk.Tutor.Status));
        var asked = await desk.Started();
        var config = asked.At("config");
        Assert.AreEqual(("小派", "Hey Pal", "Desk Cam", "3840x2160", "90", "original", "on"), (asked.At("zh").Text(), asked.At("en").Text(), config.At("camera").Text(), config.At("resolution").Text(),
            config.At("whole_view").Text(), config.At("image_style").Text(), config.At("auto_exposure").Text()));
        Assert.AreEqual((false, false, false, true, desk.Library.Current.Id), (config.At("camera_off").Flag(), config.At("mic_off").Flag(), config.At("tts_off").Flag(), config.At("gesture_wake").Flag(), config.At("conversation_id").Text()));

        List<byte[]?> pictures = [];
        desk.Study.Pictured += pictures.Add;
        desk.Fake.Bytes(desk.Frames, 1);
        var view = new object();
        desk.Study.Watch(view);
        desk.Study.Side = 1024;
        desk.Say("camera", 0, new() { ["name"] = "Desk Cam" });
        desk.Say("ready", 0, new() { ["name"] = "Desk Mic" });
        desk.Say("camera_stats", 0, new() { ["width"] = 3840, ["height"] = 2160, ["fps"] = 29.97 });
        await Desk.Settle();
        desk.Fake.Bytes(desk.Frames, 2);
        await Desk.Settle();
        Assert.HasCount(1, pictures, "a picture from before the camera was on is dropped");
        Assert.AreEqual(("3840 × 2160 · 30 fps", "", "Desk Mic"), (desk.Study.Mode, desk.Tutor.Status, desk.Study.Microphone.Text));
        CollectionAssert.AreEqual(new[] { "preview_on 1024" }, desk.Sent());
        // Another view takes over before the old one is gone.
        var other = new object();
        desk.Study.Watch(other);
        desk.Study.Unwatch(view);
        desk.Study.Hidden = true;
        desk.Study.Hidden = false;
        desk.Study.Unwatch(other);
        CollectionAssert.AreEqual(new[] { "preview_on 1024", "preview_off", "preview_on 1024", "preview_off" }, desk.Sent());

        desk.Say("listening", 1, new() { ["wake"] = "zh" });
        desk.Say("meter", 1, new() { ["level"] = 0.25 });
        await Desk.Settle();
        Assert.IsTrue(desk.Study.Listening);
        Assert.AreEqual((0.25, 0.825, 0.0), (desk.Study.Level, desk.Study.History[^1], desk.Study.History[0]));
        Assert.HasCount(1, desk.Speaker.Pieces, "a sound says that StudyPal listens");
        desk.Speaker.EndFirst();

        desk.Say("scene", 1, new() { ["page"] = "data:page", ["roi"] = "data:roi", ["endpoint_ms"] = 700 });
        desk.Say("transcript", 1, new() { ["text"] = "这一步怎么来的", ["anchor"] = "turn-1" });
        desk.Say("answer", 1, new() { ["text"] = "先看左边。", ["ms"] = 900 });
        desk.Say("audio", 1, new() { ["data"] = Convert.ToBase64String(new byte[200]), ["ms"] = 950 });
        await Desk.Settle();
        var question = desk.Library.Current.Messages[0];
        Assert.AreEqual(("这一步怎么来的", "turn-1", "这一步怎么来的"), (question.Text, question.Anchor, desk.Library.Current.Title));
        CollectionAssert.AreEqual(new[] { "本轮纸面.jpg True", "指尖局部.jpg True" }, question.Body.At("attachments").Items().Select(f => $"{f.At("name").Text()} {f.At("camera").Flag()}").ToArray());
        Assert.AreEqual((700.0, "小派正在讲解"), (desk.Tutor.Reply!.Body.At("timing").At("end").Number(), desk.Tutor.Status));
        desk.Say("complete", 1);
        await Desk.Settle();
        CollectionAssert.AreEqual(new[] { "speaking" }, desk.Sent());
        desk.Speaker.EndFirst();
        await Task.Delay(500);
        CollectionAssert.AreEqual(new[] { "quiet", "follow" }, desk.Sent());
        await Desk.Settle();
        Assert.AreEqual("可以直接追问，或继续做题。", desk.Tutor.Status);

        // The follow-up is a turn of its own. What comes late for the first one is dropped.
        desk.Say("listening", 2, new() { ["wake"] = "follow" });
        desk.Say("answer", 1, new() { ["text"] = "太晚", ["ms"] = 1 });
        desk.Say("answer", 2, new() { ["text"] = "别的一次", ["ms"] = 1 }, session: desk.Session + 7);
        await Desk.Settle();
        Assert.IsTrue(desk.Study.Listening);
        desk.Study.FinishListening();
        desk.Say("empty", 2);
        await Desk.Settle();
        Assert.AreEqual(("没有听清问题，可以再叫我。", false, 2), (desk.Tutor.Status, desk.Tutor.Failed, desk.Library.Current.Messages.Count));

        desk.Study.End();
        await Desk.Settle();
        StringAssert.StartsWith(desk.Library.Current.Messages[^1].Text, "实时学习已结束 · 00:0");
        Assert.IsTrue(desk.Fake.Commands.Contains("stop_session") && !desk.Library.Live && pictures[^1] is null);
    });

    [TestMethod]
    public void A_typed_question_takes_its_files_along_and_can_be_stopped() => Pump.Run(async () =>
    {
        using var desk = new Desk();
        await desk.Begin();
        desk.Sent();
        desk.Tutor.Draft.Text = " 打字问一句 ";
        desk.Tutor.Send();
        Assert.IsTrue(desk.Tutor.Pending);
        await Desk.Settle();
        Assert.IsFalse(desk.Tutor.Draft.IsEmpty, "the text stays until it has arrived");
        CollectionAssert.AreEqual(new[] { "text 打字问一句" }, desk.Sent());
        await Desk.Settle();
        Assert.IsTrue(desk.Tutor.Draft.IsEmpty);
        desk.Say("listening", 1, new() { ["wake"] = "text" });
        desk.Say("scene", 1, new() { ["page"] = null, ["roi"] = null, ["endpoint_ms"] = 0 });
        desk.Say("transcript", 1, new() { ["text"] = "打字问一句", ["anchor"] = "t" });
        desk.Say("answer", 1, new() { ["text"] = "一半", ["ms"] = 5 });
        await Desk.Settle();
        Assert.HasCount(0, desk.Speaker.Pieces, "typing makes no sound");
        desk.Tutor.Stop();
        desk.Say("answer", 1, new() { ["text"] = "另一半", ["ms"] = 6 });
        desk.Say("stopped", 2);
        desk.Say("complete", 1);
        await Desk.Settle();
        Assert.AreEqual(("一半", false, "已停止回答，可以继续提问"), (desk.Library.Current.Messages[1].Text, desk.Tutor.Pending, desk.Tutor.Status));
        CollectionAssert.AreEqual(new[] { "stop" }, desk.Sent());

        // Without its voice an answer is only read.
        desk.Study.ToggleReadAloud();
        desk.Say("listening", 3, new() { ["wake"] = "manual" });
        desk.Say("transcript", 3, new() { ["text"] = "再问", ["anchor"] = "u" });
        desk.Say("audio", 3, new() { ["data"] = Convert.ToBase64String(new byte[200]), ["ms"] = 5 });
        await Desk.Settle();
        Assert.IsEmpty(desk.Speaker.Pieces);
        CollectionAssert.Contains(desk.Sent(), "tts_off");
        Assert.IsFalse(desk.Library.Store["liveReadAloud"].Flag());

        // The capture process is gone.
        desk.Say("fatal", 0, new() { ["message"] = "采集进程已退出" });
        await Desk.Settle();
        Assert.AreEqual((false, true, "采集进程已退出"), (desk.Study.Live, desk.Tutor.Failed, desk.Tutor.Status));
        Assert.AreEqual("user", desk.Library.Current.Messages[^1].Role);
    });

    [TestMethod]
    public void A_device_that_does_not_work_says_why() => Pump.Run(async () =>
    {
        using var desk = new Desk();
        await desk.Begin();
        async Task<string> Camera(string cameras, string message = "无法打开摄像头", bool worked = false)
        {
            desk.Say("camera", 0, new() { ["name"] = "Desk Cam" });
            await Desk.Settle();
            if (worked) desk.Fake.Bytes(desk.Frames, 1);
            desk.Say("camera_error", 0, new() { ["message"] = message });
            await Desk.Settle();
            Assert.AreEqual(SlotState.Failed, desk.Study.Camera.State);
            await desk.Fake.Answer("list_devices", JsonNode.Parse($$"""{"camera":{{cameras}},"microphone":[]}"""));
            await Desk.Settle();
            return desk.Study.Camera.Text;
        }
        Assert.AreEqual("没有找到摄像头。请接好摄像头，再开启。", await Camera("[]"));
        Assert.AreEqual("摄像头打不开，可能正被其他应用使用。请关掉那个应用，再开启。", await Camera("""["Desk Cam"]"""));
        // The driver says the same when another app has the camera, but then there never was a picture.
        Assert.AreEqual("摄像头打不开，可能正被其他应用使用。请关掉那个应用，再开启。", await Camera("""["Desk Cam"]""", "摄像头连接已断开"));
        Assert.AreEqual("摄像头连接已断开。请重新接好，再开启。", await Camera("[]", "摄像头连接已断开", worked: true));
        desk.Change(p => p["camera"] = "Other Cam");
        Assert.AreEqual("没有找到设置里选的摄像头。请接好它，或在设置里换一个。", await Camera("""["Desk Cam"]""", "找不到所选摄像头"));

        desk.Say("mic_error", 0, new() { ["message"] = "The requested device is no longer available." });
        await desk.Fake.Answer("list_devices", JsonNode.Parse("""{"camera":[],"microphone":["Other Mic"]}"""));
        await Desk.Settle();
        Assert.AreEqual(("麦克风连接已断开。请重新接好，再开启。", "麦克风不可用"), (desk.Study.Microphone.Text, desk.Tutor.Status));
        // Nothing else is known.
        desk.Say("mic_error", 0, new() { ["message"] = "麦克风没有返回音频" });
        await desk.Fake.Fail("list_devices", "x");
        await Desk.Settle();
        Assert.AreEqual("麦克风没有返回音频", desk.Study.Microphone.Text);
        // Switched on again before the reason was known.
        desk.Say("mic_error", 0, new() { ["message"] = "x" });
        await Desk.Settle();
        desk.Study.Set(Device.Microphone, true);
        await desk.Fake.Answer("list_devices", JsonNode.Parse("""{"camera":[],"microphone":[]}"""));
        await Desk.Settle();
        Assert.IsTrue(desk.Study.Microphone.IsWaiting);

        desk.Study.Denied = _ => true;
        desk.Say("camera_error", 0, new() { ["message"] = "无法打开摄像头" });
        await Desk.Settle();
        Assert.IsTrue(desk.Study.Camera.Denied);
        StringAssert.Contains(desk.Study.Camera.Text, "Windows 设置");
        Assert.IsTrue(desk.Study.Live, "the session goes on");
        foreach (var command in desk.Fake.Waiting) Assert.AreNotEqual("list_devices", command.Command);
    });

    [TestMethod]
    public void New_settings_reach_a_running_session() => Pump.Run(async () =>
    {
        using var desk = new Desk();
        await desk.Begin();
        desk.Sent();
        void Save(Action<Prefs> change, bool open)
        {
            var before = desk.Settings.All.Copy();
            desk.Change(change);
            desk.Study.SettingsChanged(before, false, open);
        }
        Save(p => p["theme"] = "dark", true);
        Save(p => p["imageStyle"] = "document", true);
        await Desk.Settle();
        CollectionAssert.AreEqual(new[] { "camera_on \n\n\ndocument\non" }, desk.Sent());
        desk.Say("camera_off", 0);
        await Desk.Settle();
        Save(p => p["camera"] = "Other", true);
        await Desk.Settle();
        CollectionAssert.AreEqual(Array.Empty<string>(), desk.Sent(), "a camera that is off stays off");

        // Another wake word needs the whole session, once the settings are closed.
        Save(p => p["zh"] = "你好小派", true);
        Save(p => p["preferences"] = "简短", true);
        await Desk.Settle();
        Assert.HasCount(1, desk.Fake.Commands.Where(c => c == "start_session"));
        desk.Study.SettingsClosed();
        var again = await desk.Started();
        Assert.AreEqual(("你好小派", true, false, "Other"), (again.At("zh").Text(), again.At("config").At("camera_off").Flag(), again.At("config").At("mic_off").Flag(), again.At("config").At("camera").Text()));
        desk.Study.SettingsClosed();
        await Desk.Settle();
        Assert.HasCount(2, desk.Fake.Commands.Where(c => c == "start_session"));

        // A training takes the microphone and gives it back.
        var resume = await desk.Study.Pause();
        Assert.IsTrue(desk.Study is { Live: true, Microphone.IsWaiting: true, Camera.State: SlotState.Off });
        resume();
        await desk.Started();
        desk.Library.NewChat();
        await Desk.Settle();
        Assert.IsFalse(desk.Study.Live, "another conversation ends the session");
        resume();
        await Desk.Settle();
        Assert.HasCount(3, desk.Fake.Commands.Where(c => c == "start_session"));
    });

    [TestMethod]
    public void A_session_that_cannot_begin_says_so() => Pump.Run(async () =>
    {
        using var blind = new Desk(image: false);
        await Desk.Settle();
        var wanted = 0;
        blind.Tutor.Models.Wanted += () => wanted++;
        blind.Study.Begin();
        Assert.AreEqual((false, 1, "这个模型看不了图，请先换一个再开始学习。"), (blind.Study.Live, wanted, blind.Toasts[^1]));

        using var desk = new Desk();
        await Desk.Settle();
        desk.Study.Begin();
        await desk.Fake.Fail("start_session", "采集进程启动失败：x");
        await Desk.Settle();
        Assert.AreEqual((false, "采集进程启动失败：x"), (desk.Study.Live, desk.Toasts[^1]));
        desk.Study.Begin();
        await desk.Started(save: false);
        Assert.AreEqual("空间满了，这次学习的画面不会保存。", desk.Toasts[^1]);
        desk.Say("listening", 1, new() { ["wake"] = "gesture" });
        desk.Say("scene", 1, new() { ["page"] = "data:page", ["roi"] = null, ["endpoint_ms"] = 0 });
        desk.Say("transcript", 1, new() { ["text"] = "问", ["anchor"] = "a" });
        await Desk.Settle();
        Assert.IsEmpty(desk.Library.Current.Messages[0].Body.At("attachments").Items());
    });
}
