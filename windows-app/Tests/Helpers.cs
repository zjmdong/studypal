using System.Collections.Concurrent;
using System.Text;
using System.Text.Json.Nodes;

[assembly: DoNotParallelize]

namespace StudyPal.Tests;

/// Runs a test on one thread with a queue, like the interface thread.
sealed class Pump : SynchronizationContext
{
    private readonly BlockingCollection<(SendOrPostCallback Work, object? State)> queue = [];
    public override void Post(SendOrPostCallback d, object? state) => queue.Add((d, state));

    public static void Run(Func<Task> test)
    {
        var (before, pump) = (Current, new Pump());
        SetSynchronizationContext(pump);
        try
        {
            var task = test();
            task.ContinueWith(_ => pump.Post(_ => { }, null), TaskScheduler.Default);
            while (!task.IsCompleted)
            {
                if (!pump.queue.TryTake(out var next, TimeSpan.FromSeconds(30))) throw new TimeoutException("nothing happens any more");
                next.Work(next.State);
            }
            task.GetAwaiter().GetResult();
        }
        finally { SetSynchronizationContext(before); }
    }
}

/// A backend that answers only when the test says so.
sealed class FakeBackend : ITransport
{
    public record Request(ulong Id, string Command, JsonNode Arguments);
    private Action<PacketKind, ulong, byte[]> receive = null!;
    public List<Request> Waiting { get; } = [];
    public List<string> Commands { get; } = [];
    /// Answers for commands the test does not look at.
    public Dictionary<string, JsonNode?> Always { get; } = new() { ["memory_finish"] = null };

    public void Start(string identifier, string version, Action<PacketKind, ulong, byte[]> receive) => this.receive = receive;
    public void Invoke(ulong id, string command, string arguments)
    {
        Commands.Add(command);
        if (Always.TryGetValue(command, out var answer)) Send(PacketKind.Reply, id, answer);
        else Waiting.Add(new(id, command, JsonNode.Parse(arguments)!));
    }
    public void Stop() { }
    public void Send(PacketKind kind, ulong id, JsonNode? value) => receive(kind, id, Encoding.UTF8.GetBytes(Json.Write(value)));
    public void Bytes(ulong id, params byte[] bytes) => receive(PacketKind.Bytes, id, bytes);

    /// Waits until the command was called, and takes it off the list.
    public async Task<Request> Next(string command)
    {
        for (var i = 0; i < 400; i++)
        {
            if (Waiting.Find(request => request.Command == command) is { } found)
            {
                Waiting.Remove(found);
                return found;
            }
            await Task.Delay(5);
        }
        throw new AssertFailedException($"{command} was not called, but {string.Join(", ", Commands)}");
    }
    public async Task<JsonNode> Answer(string command, JsonNode? value)
    {
        var request = await Next(command);
        Send(PacketKind.Reply, request.Id, value);
        return request.Arguments;
    }
    public async Task Fail(string command, JsonNode error) => Send(PacketKind.Failed, (await Next(command)).Id, error);
}

/// A folder that is gone after the test.
sealed class Folder : IDisposable
{
    public string Path { get; } = Directory.CreateTempSubdirectory("studypal-test-").FullName;
    public void Dispose()
    {
        try { Directory.Delete(Path, true); } catch (IOException) { /* The backend may still hold its database. */ }
    }
}
