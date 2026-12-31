using System.Text.Json.Nodes;

namespace StudyPal.Tests;

/// The check for a new version and the question about it.
[TestClass]
public sealed class UpdateTests
{
    private sealed class Setup : IDisposable
    {
        private readonly Folder folder = new();
        public FakeBackend Fake { get; } = new();
        public Store Store { get; }
        public Updates Updates { get; }
        public bool Left { get; private set; }
        public Setup()
        {
            var backend = new Backend(Fake);
            backend.Start("test", "0");
            Store = new(folder.Path) { ["prefs"] = new JsonObject { ["updateAutomatic"] = true, ["updateSource"] = "auto" } };
            var (library, settings) = (new Library(backend, Store), new Settings(Store));
            foreach (var name in new[] { "set_update_settings", "cancel_update", "skip_update_version" }) Fake.Always[name] = null;
            Updates = new(settings, Store, backend, new Tutor(library, backend, settings, new FakeSpeaker()).Study) { Leave = () => Left = true };
        }
        public async Task Offer(bool automatic = false, bool skipped = false)
        {
            var check = Updates.Check(automatic);
            await Fake.Answer("check_update", new JsonObject { ["version"] = "9.0.0", ["notes"] = "Notes", ["source"] = "github", ["skipped"] = skipped });
            await check;
        }
        public void Dispose() => folder.Dispose();
    }
    private static void Test(Func<Setup, Task> test) => Pump.Run(async () =>
    {
        Language.Current = "zh-CN";
        Environment.SetEnvironmentVariable("STUDYPAL_UPDATE_ENDPOINT", "test");
        try
        {
            using var setup = new Setup();
            await test(setup);
        }
        finally { Environment.SetEnvironmentVariable("STUDYPAL_UPDATE_ENDPOINT", null); }
    });

    [TestMethod]
    public void A_new_version_is_downloaded_and_then_installed() => Test(async s =>
    {
        await s.Offer();
        Assert.IsTrue(s.Updates.Asks);
        Assert.AreEqual("发现新版本 9.0.0", s.Updates.Result);
        var download = s.Updates.Download();
        s.Fake.Send(PacketKind.Event, 0, new JsonObject { ["event"] = "update-progress", ["payload"] = new JsonObject { ["source"] = "cloudflare", ["received"] = 1_572_864, ["total"] = 3_145_728 } });
        await Task.Delay(20);
        Assert.AreEqual("正在从 Cloudflare 下载 · 1.5 MB", s.Updates.Status);
        Assert.AreEqual("9.0.0", (await s.Fake.Answer("download_and_install_update", null)).At("version").Text());
        await download;
        Assert.AreEqual(UpdatePhase.Verified, s.Updates.Phase);
        var install = s.Updates.Install();
        // Nothing can be put off now.
        s.Updates.Dismiss();
        Assert.AreEqual(UpdatePhase.Installing, s.Updates.Phase);
        await s.Fake.Answer("install_verified_update", null);
        await install;
        Assert.IsTrue(s.Left);
    });

    [TestMethod]
    public void A_no_to_the_administrator_question_changes_nothing() => Test(async s =>
    {
        await s.Offer();
        var download = s.Updates.Download();
        await s.Fake.Answer("download_and_install_update", null);
        await download;
        var install = s.Updates.Install();
        await s.Fake.Fail("install_verified_update", "拒绝访问。 (os error 5)");
        await install;
        Assert.IsFalse(s.Left);
        Assert.AreEqual(UpdatePhase.Offer, s.Updates.Phase);
        Assert.AreEqual("更新失败 · 拒绝访问。 (os error 5)", s.Updates.Status);
        Assert.Contains("cancel_update", s.Fake.Commands);
    });

    [TestMethod]
    public void A_download_can_fail_or_be_stopped() => Test(async s =>
    {
        Language.Current = "en";
        await s.Offer();
        var download = s.Updates.Download();
        await s.Fake.Fail("download_and_install_update", "github: 连接更新源超时 · cloudflare: HTTP 404");
        await download;
        Assert.AreEqual("Update failed · github: The update source timed out. · cloudflare: HTTP 404", s.Updates.Status);
        download = s.Updates.Download();
        Assert.DoesNotContain("404", s.Updates.Status);
        s.Updates.Dismiss();
        await s.Fake.Fail("download_and_install_update", "已取消下载");
        await download;
        Assert.IsFalse(s.Updates.Asks);
        Assert.AreEqual("Download canceled", s.Updates.Result);
    });

    [TestMethod]
    public void It_looks_once_a_day_and_respects_a_skipped_version() => Test(async s =>
    {
        await s.Offer(automatic: true, skipped: true);
        Assert.IsFalse(s.Updates.Asks);
        await s.Updates.Check(automatic: true);
        Assert.IsEmpty(s.Fake.Waiting);
        // Asked for by hand it is offered all the same.
        await s.Offer(skipped: true);
        Assert.IsTrue(s.Updates.Asks);
        await s.Updates.Skip();
        Assert.AreEqual("9.0.0", s.Store["skippedUpdate"].Text());
        Assert.IsFalse(s.Updates.Asks);
        s.Store["updateCheckedAt"] = Ids.Now() - 90_000_000;
        var check = s.Updates.Check(automatic: false);
        await s.Fake.Answer("check_update", null);
        await check;
        Assert.AreEqual("已是最新版本", s.Updates.Result);
    });
}
