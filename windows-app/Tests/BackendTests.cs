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
        backend.Start("com.studypal.windows.test", "0.3.2");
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
        }
        finally { await backend.Stop(); }
    });
}
