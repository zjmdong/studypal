using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public enum Device { Camera, Microphone }
public enum SlotState { Off, Opening, Closing, On, Failed }

/// One device of a session. `Text` is the name of the device, or why it does not work.
public sealed record Slot(SlotState State, string Text = "")
{
    public static readonly Slot Off = new(SlotState.Off), Opening = new(SlotState.Opening), Closing = new(SlotState.Closing);
    public bool IsOn => State == SlotState.On;
    public bool IsWaiting => State is SlotState.Opening or SlotState.Closing;
    /// Windows keeps the device from every desktop app.
    public bool Denied { get; init; }
}

/// A live session: the camera and microphone, what they hear and see, and the turns they start.
public sealed class Study
{
    public const int Bars = 35;
    private readonly Tutor tutor;
    private readonly Library library;
    private readonly Backend backend;
    private readonly Settings settings;
    private readonly WorkQueue work = new();

    public bool Live { get; private set; }
    public Slot Camera { get; private set; } = Slot.Off;
    public Slot Microphone { get; private set; } = Slot.Off;
    /// The printed exercise is shown instead of the camera.
    public bool Example { get; private set; }
    /// Size and speed of the camera.
    public string Mode { get; private set; } = "";
    public bool ReadAloud { get; private set; }
    /// Pointing at a place for a moment is a question.
    public bool Points { get; private set; }
    public DateTime Started { get; private set; } = DateTime.UtcNow;
    /// How loud it is, up to 1, and how loud it was while StudyPal listened.
    public double Level { get; private set; }
    public double[] History { get; private set; } = new double[Bars];

    /// A device, a switch, or the session itself.
    public event Action? Changed;
    /// Many times a second while the microphone is on.
    public event Action? Heard;
    /// The newest picture of the camera, as a JPEG file. Null when there is none any more.
    public event Action<byte[]?>? Pictured;

    /// Whether Windows keeps all desktop apps from a device.
    public Func<Device, bool> Denied { get; set; } = Privacy.Denies;

    /// 0 while no session runs. Events and answers for an older one are dropped.
    private int session, serial, turn;
    private int mutedTurn = -1, stoppedTurn = -1;
    /// Every new wait for a follow-up question ends the one before.
    private int follow;
    private bool saveCamera = true, seen;
    private List<FileData> sceneFiles = [], typedFiles = [];
    private readonly List<(object Id, IReadOnlyList<FileData> Files)> typedQueue = [];
    private ulong? frames;
    /// The settings a running session still works with, and whether a key is new.
    private (Prefs From, bool NewKeys)? held;

    public Study(Tutor tutor, Library library, Backend backend, Settings settings)
    {
        (this.tutor, this.library, this.backend, this.settings) = (tutor, library, backend, settings);
        ReadAloud = library.Store["liveReadAloud"].Flag() ?? true;
        Points = library.Store["gestureWake"].Flag() ?? true;
        backend.Listen(BackendEvent.Tutor, Receive);
    }
    private void Tell() => Changed?.Invoke();
    /// For the tour.
    internal int Session => session;

    // The session

    public void Begin()
    {
        if (Live) return;
        if (tutor.Models.Model is { Image: false })
        {
            library.Say("这个模型看不了图，请先换一个再开始学习。");
            library.Board = Board.Chat;
            tutor.Models.Ask();
            return;
        }
        saveCamera = true;
        Live = library.Live = true;
        library.Board = Board.Chat;
        Started = DateTime.UtcNow;
        if (library.Current.Title == "新对话") library.Current.Title = "纸上学习";
        library.Save();
        Restart();
    }
    public void End(bool record = true)
    {
        if (!Live) return;
        Live = library.Live = false;
        session = 0;
        follow++;
        tutor.Cancel();
        Forget();
        (Camera, Microphone, held) = (Slot.Off, Slot.Off, null);
        CloseFrames();
        library.Report(work.Add(backend.StopSession), tutor.Space.Tell);
        if (record)
        {
            library.Current.Add(new ChatMessage(new() { ["role"] = "event", ["text"] = "实时学习已结束 · " + Elapsed }));
            library.Save();
        }
        tutor.Say("");
        Tell();
    }
    public string Elapsed
    {
        get
        {
            var seconds = Math.Max(0, (int)(DateTime.UtcNow - Started).TotalSeconds);
            return $"{seconds / 60:00}:{seconds % 60:00}";
        }
    }
    /// The session ended by itself.
    private void Lose(string message)
    {
        End(record: false);
        // An empty conversation has no place for it.
        if (library.Current.Messages.Count == 0) library.Say(message); else tutor.Say(message, failed: true);
    }

    private async void Restart(bool cameraOff = false, bool micOff = false)
    {
        follow++;
        tutor.Cancel();
        Forget();
        held = null;
        var (tag, prefs) = (++serial, settings.All);
        session = tag;
        (turn, mutedTurn, stoppedTurn) = (0, -1, -1);
        (Camera, Microphone) = (cameraOff ? Slot.Off : Slot.Opening, micOff ? Slot.Off : Slot.Opening);
        CloseFrames();
        var channel = backend.OpenChannel(packet =>
        {
            if (session != tag || !Camera.IsOn || packet.Bytes is not { } picture) return;
            seen = true;
            Pictured?.Invoke(picture);
        });
        frames = channel;
        var config = CameraOptions(prefs);
        foreach (var (key, value) in new (string, JsonNode?)[]
        {
            ("options", prefs.Options()), ("conversation_id", library.Current.Id), ("microphone", prefs["microphone"]), ("camera_off", cameraOff), ("mic_off", micOff),
            ("tts_off", !ReadAloud), ("gesture_wake", Points), ("custom_wake", prefs["customWake"]), ("wake_profiles", Json.Array(prefs.WakeProfiles.Select(p => p?.DeepClone()))),
        }) config[key] = value;
        tutor.Say("正在连接学习设备…");
        Tell();
        try
        {
            await work.Add(async () =>
            {
                if (session != tag) return;
                await settings.Ready;
                await tutor.Models.Settle();
                await library.Work.Idle();
                if (session != tag) return;
                var answer = await backend.StartSession(tag, prefs["zh"], prefs["en"], config, channel);
                if (session != tag) return;
                // Full before it starts: the photos are still looked at, but not kept.
                var kept = saveCamera;
                saveCamera = answer.At("save_camera").Flag() != false;
                if (kept && !saveCamera) library.Say("空间满了，这次学习的画面不会保存。");
            });
        }
        catch (BackendException error) { if (session == tag) Lose(error.Message); }
    }
    /// Lets go of the devices while a wake word is trained. The returned work brings them back.
    public async Task<Action> Pause()
    {
        if (!Live) return () => { };
        var (cameraOff, micOff, paused) = (Camera.State == SlotState.Off, Microphone.State == SlotState.Off, ++serial);
        session = paused;
        follow++;
        tutor.Cancel();
        Forget();
        (Camera, Microphone) = (cameraOff ? Slot.Off : Slot.Opening, micOff ? Slot.Off : Slot.Opening);
        tutor.Say("");
        Tell();
        void Resume()
        {
            if (Live && session == paused) Restart(cameraOff, micOff);
        }
        try { await work.Add(backend.StopSession); }
        catch (BackendException)
        {
            Resume();
            throw;
        }
        return Resume;
    }
    /// Files and pictures of the turn that is over.
    private void Forget()
    {
        (sceneFiles, typedFiles) = ([], []);
        typedQueue.Clear();
        Level = 0;
        Blank();
        Heard?.Invoke();
    }
    /// The camera shows nothing now.
    private void Blank()
    {
        (Example, Mode, seen) = (false, "", false);
        Pictured?.Invoke(null);
    }
    private void CloseFrames()
    {
        if (frames is { } open) backend.CloseChannel(open);
        frames = null;
    }

    // Devices and switches

    /// Everything that needs the camera to open again when it changes.
    private static JsonObject CameraOptions(Prefs p) => new()
    {
        ["camera"] = p["camera"], ["resolution"] = p.Resolution(p["camera"]) ?? "",
        // Degrees to turn the whole picture, or empty to look for the page in it.
        ["whole_view"] = p["viewMode"] == "whole" ? p["viewTurn"] : "",
        ["image_style"] = p["imageStyle"], ["auto_exposure"] = p.On("autoExposure") ? "on" : "off",
    };
    private static string CameraValue(Prefs p) => string.Join('\n', CameraOptions(p).Select(option => option.Value.Text()));

    public async void Set(Device device, bool on)
    {
        if (!Live) return;
        var (tag, camera, prefs) = (session, device == Device.Camera, settings.All);
        var slot = on ? Slot.Opening : Slot.Closing;
        if (camera)
        {
            Camera = slot;
            Blank();
        }
        else Microphone = slot;
        Tell();
        try { await Control((camera ? "camera" : "mic") + (on ? "_on" : "_off"), camera ? CameraValue(prefs) : prefs["microphone"]); }
        catch (BackendException error)
        {
            if (session != tag) return;
            Put(device, new(SlotState.Failed, error.Message));
        }
    }
    private void Put(Device device, Slot slot)
    {
        if (device == Device.Camera) Camera = slot; else Microphone = slot;
        Tell();
    }
    public void ToggleReadAloud()
    {
        if (!Live) return;
        library.Store["liveReadAloud"] = ReadAloud = !ReadAloud;
        if (!ReadAloud)
        {
            mutedTurn = turn;
            tutor.Player.Stop(notify: true);
            if (tutor.Status == "小派正在讲解") tutor.Say("");
        }
        Queue(ReadAloud ? "tts_on" : "tts_off");
        Tell();
    }
    public void TogglePointing()
    {
        if (!Live) return;
        library.Store["gestureWake"] = Points = !Points;
        Queue(Points ? "gesture_on" : "gesture_off");
        Tell();
    }
    public void ShowExample() => Send("example", reports: true);
    public void Listen() => Send("ask", reports: true);
    public bool Listening => Live && tutor.Status == "聆听中";
    /// Turns what was said so far into text. The reply follows as usual.
    public void FinishListening()
    {
        if (!Listening) return;
        tutor.Say("正在转写");
        Send("finish", reports: true);
    }
    /// StudyPal's own voice must not wake it.
    internal void Speaking(bool on)
    {
        if (Live) Send(on ? "speaking" : "quiet");
    }

    /// New settings, saved while a session runs. Only what changed starts again. What needs the
    /// whole session to start again waits until the settings are closed.
    public void SettingsChanged(Prefs old, bool newKeys, bool open)
    {
        if (!Live) return;
        var (now, cameraOff, micOff) = (settings.All, Camera.State == SlotState.Off, Microphone.State == SlotState.Off);
        static JsonObject Service(Prefs p)
        {
            var options = p.Options();
            options.Remove("language");
            return options;
        }
        if (newKeys || !Json.Same(Service(old), Service(now)) || new[] { "zh", "en", "customWake", "wakeProfiles" }.Any(key => !Json.Same(old.Json.At(key), now.Json.At(key))))
        {
            if (!open)
            {
                Restart(cameraOff, micOff);
                return;
            }
            held = (held?.From ?? old, held?.NewKeys == true || newKeys);
        }
        if (!cameraOff && CameraValue(old) != CameraValue(now)) Set(Device.Camera, true);
        if (!micOff && old["microphone"] != now["microphone"]) Set(Device.Microphone, true);
    }
    public void SettingsClosed()
    {
        if (held is not { } last) return;
        held = null;
        SettingsChanged(last.From, last.NewKeys, open: false);
    }

    private Task Control(string action, string value = "", JsonArray? attachments = null) => backend.Control(session, turn, action, value, attachments);
    private async void Send(string action, string value = "", bool reports = false)
    {
        if (session == 0) return;
        var tag = session;
        try { await Control(action, value); } catch (BackendException error) { if (reports && session == tag) tutor.Say(error.Message); }
    }
    /// After the session has really started, so that a switch flipped before that is not lost.
    private async void Queue(string action)
    {
        var tag = session;
        try { await work.Add(() => session == tag ? Control(action) : Task.CompletedTask); }
        catch (BackendException error) { if (session == tag) tutor.Say(error.Message); }
    }

    // The picture

    private int side;
    private bool hidden;
    private object? watcher;
    /// The long side of the place the picture is shown at, in pixels of the screen.
    public int Side
    {
        set
        {
            if (side == value) return;
            side = value;
            SendPreview();
        }
    }
    /// A window nobody sees needs no picture. Looking at the page goes on.
    public bool Hidden
    {
        set
        {
            if (hidden == value) return;
            hidden = value;
            SendPreview();
        }
    }
    /// The view that shows the picture. A new one may come before the old one leaves.
    public void Watch(object view)
    {
        watcher = view;
        SendPreview();
    }
    public void Unwatch(object view)
    {
        if (watcher != view) return;
        watcher = null;
        SendPreview();
    }
    /// The capture process makes the pictures as large as they are shown.
    private void SendPreview()
    {
        if (!Camera.IsOn) return;
        if (hidden || watcher is null) Send("preview_off"); else Send("preview_on", side > 0 ? side.ToString() : "");
    }

    // Questions

    /// A typed question goes to the capture process, which adds what the camera sees.
    internal async void Ask(string question, IReadOnlyList<FileData> files)
    {
        var (tag, id, typed) = (session, new object(), tutor.Draft.Trimmed);
        tutor.Await();
        typedQueue.Add((id, files));
        await library.Work.Idle();
        if (session != tag) return;
        try
        {
            await Control("text", question, Json.Array(files.Select(Tutor.Attachment)));
            if (session == tag && tutor.Draft.Trimmed == typed) tutor.Draft.Clear();
        }
        catch (BackendException error)
        {
            if (session != tag) return;
            typedQueue.RemoveAll(entry => entry.Id == id);
            tutor.Fail(error.Message);
        }
    }
    internal void StopAnswer()
    {
        stoppedTurn = mutedTurn = turn;
        Send("stop", reports: true);
    }
    /// False while the answer is not to be heard.
    internal bool IsHeard => !Live || ReadAloud && mutedTurn != turn;

    /// The answer was heard to its end. Listens for a follow-up if the person wants that.
    internal async void Answered()
    {
        if (!Microphone.IsOn || !settings.All.On("followUp"))
        {
            tutor.Say("可以继续输入问题");
            return;
        }
        var (tag, number, mine) = (session, turn, ++follow);
        bool Current() => session == tag && turn == number && follow == mine;
        await Task.Delay(350);
        if (!Current()) return;
        try { await Control("follow"); } catch (BackendException) { return; }
        if (!Current()) return;
        tutor.Say("可以直接追问，或继续做题。");
        await Task.Delay(7000);
        if (Current()) tutor.Say("");
    }
    private void NewTurn(int number)
    {
        turn = number;
        follow++;
        tutor.Cancel();
        sceneFiles = [];
    }

    // Events

    internal void Receive(JsonNode? happened)
    {
        if (!Live || happened.At("session").Number() != session) return;
        var (kind, data, number) = (happened.At("kind").Text() ?? "", happened.At("data"), (int)(happened.At("turn").Number() ?? 0));
        var message = data.At("message").Text() ?? "";
        switch (kind)
        {
            case "fatal":
                Lose(message);
                break;
            case "camera":
                Camera = new(SlotState.On, data.At("name").Text() ?? "");
                Example = false;
                SendPreview();
                Tell();
                break;
            case "ready":
                Microphone = new(SlotState.On, data.At("name").Text() ?? "");
                tutor.Say("");
                Tell();
                break;
            case "camera_stats":
                if (!Camera.IsOn || data.At("width").Number() is not { } width || data.At("height").Number() is not { } height) break;
                Mode = $"{width} × {height} · {Math.Round(data.At("fps").Number() ?? 0, MidpointRounding.AwayFromZero)} fps";
                Tell();
                break;
            case "meter":
                Level = Math.Clamp(data.At("level").Number() ?? 0, 0, 1);
                if (Listening) History = [.. History.Skip(1), Math.Min(1, Math.Sqrt(Level) * 1.65)];
                Heard?.Invoke();
                break;
            case "camera_error":
                Explain(Device.Camera, message, seen);
                Blank();
                Tell();
                break;
            case "camera_off" or "example":
                Camera = Slot.Off;
                Blank();
                Example = kind == "example";
                Tell();
                break;
            case "mic_error" or "mic_off":
                var worked = Microphone.IsOn;
                if (message.Length == 0) Microphone = Slot.Off;
                else Explain(Device.Microphone, message, worked);
                Level = 0;
                Heard?.Invoke();
                if (number > turn) NewTurn(number);
                tutor.Say(message.Length == 0 ? "麦克风已关闭" : "麦克风不可用");
                Tell();
                break;
            case "listening":
                if (number < turn) break;
                NewTurn(number);
                var wake = data.At("wake").Text() ?? "";
                typedFiles = [];
                if (wake == "text" && typedQueue.Count > 0)
                {
                    typedFiles = [.. typedQueue[0].Files];
                    typedQueue.RemoveAt(0);
                }
                if (wake is "zh" or "en" or "custom" or "gesture") tutor.Player.Chime(settings.Volume);
                History = new double[Bars];
                Heard?.Invoke();
                tutor.Say(wake == "text" ? "正在看题" : "聆听中");
                break;
            case "stopped":
                turn = Math.Max(turn, number);
                break;
            default:
                if (number == turn && number != stoppedTurn) Answer(kind, data, message);
                break;
        }
    }
    private void Answer(string kind, JsonNode? data, string message)
    {
        switch (kind)
        {
            case "scene":
                sceneFiles = [];
                if (saveCamera)
                    foreach (var (key, name) in new[] { ("page", "本轮纸面.jpg"), ("roi", "指尖局部.jpg") })
                        if (data.At(key).Text() is { Length: > 0 } picture) sceneFiles.Add(new() { Id = Ids.New(), Name = Tr(name), Images = [picture], Camera = true });
                tutor.Clock(data.At("endpoint_ms").Number() ?? 0);
                break;
            case "transcript":
                if (data.At("text").Text() is { Length: > 0 } text) tutor.AddQuestion(text, [.. sceneFiles, .. typedFiles], data.At("anchor").Text());
                (sceneFiles, typedFiles) = ([], []);
                break;
            case "empty":
                tutor.Fail("没有听清问题，可以再叫我。", quiet: true);
                break;
            case "error":
                tutor.Fail(message);
                break;
            default:
                tutor.Receive(kind, data);
                break;
        }
    }

    // What went wrong with a device

    /// The backend knows that a device does not work, but not why: Windows forbids it, it is not there,
    /// or another app has it. `worked` when it did until now.
    private async void Explain(Device device, string message, bool worked)
    {
        var camera = device == Device.Camera;
        if (Denied(device))
        {
            Put(device, new(SlotState.Failed, camera ? "Windows 没有允许桌面应用使用摄像头。请在 Windows 设置的隐私页面中打开，再回来开启。" : "Windows 没有允许桌面应用使用麦克风。请在 Windows 设置的隐私页面中打开，再回来开启。") { Denied = true });
            return;
        }
        var slot = new Slot(SlotState.Failed);
        Put(device, slot);
        List<string>? names = null;
        try { names = [.. (await backend.Devices()).At(camera ? "camera" : "microphone").Items().Select(name => name.Text()).OfType<string>()]; } catch (BackendException) { /* What the backend said remains. */ }
        // It may have been switched again since.
        if (!ReferenceEquals(camera ? Camera : Microphone, slot)) return;
        var chosen = settings.All[camera ? "camera" : "microphone"];
        // A long name may have been cut off by an older version.
        var there = names is not null && (chosen.Length == 0 ? names.Count > 0 : names.Exists(name => name == chosen || chosen.Length >= 30 && name.StartsWith(chosen, StringComparison.Ordinal)));
        Put(device, new(SlotState.Failed, (camera, names, there, worked) switch
        {
            (_, null, _, _) => message,
            (true, { Count: 0 }, _, false) => "没有找到摄像头。请接好摄像头，再开启。",
            (false, { Count: 0 }, _, false) => "没有找到麦克风。请接好麦克风，再开启。",
            (true, _, false, true) or (true, _, true, true) => "摄像头连接已断开。请重新接好，再开启。",
            (false, _, false, true) or (false, _, true, true) => "麦克风连接已断开。请重新接好，再开启。",
            (true, _, false, false) => "没有找到设置里选的摄像头。请接好它，或在设置里换一个。",
            (false, _, false, false) => "没有找到设置里选的麦克风。请接好它，或在设置里换一个。",
            (true, _, true, false) => "摄像头打不开，可能正被其他应用使用。请关掉那个应用，再开启。",
            (false, _, true, false) => "麦克风打不开，可能正被其他应用占用。请关掉那个应用，再开启。",
        }));
    }
}
