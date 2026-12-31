using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json.Nodes;

namespace StudyPal;

/// A model service on this computer, for tests and for the tour. What it answers depends on words in
/// the question: 认真想 thinks first, 慢慢说 takes a few seconds, 出错 fails.
sealed class FakeService : IDisposable
{
    private const string Answer = "先看左边：$x^2=4$。\n两边**开方**，得到 $x=\\pm2$。\n\n| 解 | 代入 |\n|:-:|:-:|\n| $2$ | $2^2=4$ |\n| $-2$ | $(-2)^2=4$ |\n\n你来说说，为什么会有**两个**解？";
    private readonly TcpListener listener = new(IPAddress.Loopback, 0);
    private readonly List<string> seen = [];
    public string Origin => "http://127.0.0.1:" + ((IPEndPoint)listener.LocalEndpoint).Port;
    /// The question and settings of each request that was answered as a conversation.
    public List<string> Requests { get { lock (seen) return [.. seen]; } }

    public FakeService()
    {
        listener.Start();
        _ = Task.Run(async () =>
        {
            while (true)
            {
                TcpClient client;
                try { client = await listener.AcceptTcpClientAsync(); } catch (Exception e) when (e is SocketException or ObjectDisposedException) { return; }
                _ = Task.Run(async () =>
                {
                    using (client) try { await Serve(client.GetStream()); } catch (IOException) { /* The other side stopped. */ }
                });
            }
        });
    }
    public void Dispose() => listener.Dispose();

    private async Task Serve(NetworkStream stream)
    {
        List<byte> head = [];
        var one = new byte[1];
        while (head.Count < 4 || !head[^4..].SequenceEqual("\r\n\r\n"u8.ToArray()))
        {
            if (await stream.ReadAsync(one) == 0) return;
            head.Add(one[0]);
        }
        var lines = Encoding.ASCII.GetString([.. head]).Split("\r\n");
        var length = int.Parse(lines.FirstOrDefault(l => l.StartsWith("content-length:", StringComparison.OrdinalIgnoreCase))?.Split(':')[1] ?? "0");
        var body = new byte[length];
        await stream.ReadExactlyAsync(body);
        async Task Whole(string status, string type, byte[] data)
        {
            await stream.WriteAsync(Encoding.ASCII.GetBytes($"HTTP/1.1 {status}\r\ncontent-type: {type}\r\ncontent-length: {data.Length}\r\nconnection: close\r\n\r\n"));
            await stream.WriteAsync(data);
        }
        var path = lines[0].Split(' ')[1];
        if (path.EndsWith("/models"))
        {
            await Whole("200 OK", "application/json", Encoding.UTF8.GetBytes(Models));
            return;
        }
        if (path.EndsWith("/speech"))
        {
            // A quiet tone, 24 kHz.
            await Whole("200 OK", "audio/pcm", [.. Enumerable.Range(0, 16_800).SelectMany(i => BitConverter.GetBytes((short)(600 * Math.Sin(i / 12.0))))]);
            return;
        }
        if (path.EndsWith("/transcriptions"))
        {
            await Whole("200 OK", "application/json", Encoding.UTF8.GetBytes("""{"text":"这一步怎么来的"}"""));
            return;
        }
        var request = JsonNode.Parse(body);
        var question = Json.Write(request.At("messages").Items().LastOrDefault(m => m.At("role").Text() == "user").At("content"));
        lock (seen) seen.Add($"{request.At("model").Text()} {request.At("reasoning_effort").Text()} {question}");
        if (question.Contains("出错"))
        {
            await Whole("401 Unauthorized", "application/json", """{"error":{"message":"bad key"}}"""u8.ToArray());
            return;
        }
        await stream.WriteAsync("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n"u8.ToArray());
        async Task Send(JsonNode part) => await stream.WriteAsync(Encoding.UTF8.GetBytes("data: " + Json.Write(part) + "\n\n"));
        Task Delta(string key, string text) => Send(new JsonObject { ["choices"] = new JsonArray(new JsonObject { ["index"] = 0, ["delta"] = new JsonObject { [key] = text }, ["finish_reason"] = null }) });
        var slow = question.Contains("慢慢说");
        if (question.Contains("认真想"))
            foreach (var text in Enumerable.Repeat(new[] { "先看条件，", "$x^2=4$ 有两个解。\n\n", "要提醒学生，", "别漏掉负的那个。\n\n" }, 4).SelectMany(t => t))
            {
                await Delta("reasoning_content", text);
                await Task.Delay(80);
            }
        var sentences = Json.Array(Answer.Split('\n', 2).Select((text, i) => new JsonObject { ["display"] = i == 0 ? text : text + "\n", ["speech"] = "两边开方。" }));
        var answer = Json.Write(new JsonObject { ["sentences"] = sentences });
        for (var i = 0; i < answer.Length; i += 8)
        {
            await Delta("content", answer[i..Math.Min(answer.Length, i + 8)]);
            await Task.Delay(slow ? 120 : 12);
        }
        await Send(new JsonObject
        {
            ["choices"] = new JsonArray(new JsonObject { ["index"] = 0, ["delta"] = new JsonObject(), ["finish_reason"] = "stop" }),
            ["usage"] = new JsonObject
            {
                ["prompt_tokens"] = 5210, ["completion_tokens"] = 318, ["total_tokens"] = 5528, ["prompt_tokens_details"] = new JsonObject { ["cached_tokens"] = 4096 },
                ["completion_tokens_details"] = new JsonObject { ["reasoning_tokens"] = 96 },
            },
        });
        await stream.WriteAsync("data: [DONE]\n\n"u8.ToArray());
    }

    /// The names are real, so that the backend knows how to talk to them.
    private const string Models = """
        {"data":[
          {"id":"deepseek-v4.1-flash","type":"chat","name":"DeepSeek V4.1 Flash","limit":{"context":1000000,"output":65536},"modalities":{"input":["text","image"]},"capabilities":{"reasoning":{"effort":["none","low","high","max"]}}},
          {"id":"kimi-k3","type":"chat","name":"Kimi K3","limit":{"context":262144,"output":65536},"modalities":{"input":["text","image"]},"capabilities":{"reasoning":{"toggle":true}}},
          {"id":"plain-text-1","type":"chat","name":"Plain Text 1","limit":{"context":131072,"output":16384},"modalities":{"input":["text"]},"capabilities":{}}
        ]}
        """;
}
