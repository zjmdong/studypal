using System.Text.Json.Nodes;

namespace StudyPal;

/// Made-up conversations for trying out a development build, whose own data starts empty.
static class Samples
{
    public const string Answer = """
        在 $[0,3]$ 上，$f(x)=x^2-2x$ 开口向上，顶点在 $x=1$。

        1. **先算顶点**：$f(1)=-1$，这是最小值。
        2. **别漏端点**：$f(0)=0$，$f(3)=3$。
           - 嵌套一层，==重点==在这里
           - `code` 和 *强调* 与 [链接](https://example.com)

        $$x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}$$

        > 引用：反应是 $\ce{2H2 + O2 -> 2H2O}$。

        | 点 | 值 | 说明 |
        |:--|--:|:-:|
        | $x=0$ | 0 | 端点 |
        | $x=1$ | $-1$ | 顶点 |

        ```
        let a = 1
        let b = 2
        ```

        $$\begin{cases}x+y=3\\x-y=1\end{cases}$$

        ### 小结
        最大值是 $3$，最小值是 $-1$。\frac 没有美元号时保持原样。
        """;
    private static readonly (string Title, string? Project, int Days, string[] Messages)[] Chats =
    [
        ("二次函数在闭区间上的最值", "高二数学", 0, ["第 57 页第 2 题，f(x) = x² − 2x 在 [0, 3] 上的最大值和最小值怎么求？", Answer]),
        ("数列求和的错位相减", "高二数学", 1,
        [
            "$S_n=\\sum_{k=1}^{n}k\\cdot2^k$ 怎么求？",
            "把式子乘以公比 $2$，再和原式**错位相减**：\n\n$$S_n-2S_n=2+2^2+\\cdots+2^n-n\\cdot2^{n+1}$$\n\n所以 $S_n=(n-1)\\cdot2^{n+1}+2$。\n\n你来验证一下 $n=1$ 时两边是不是都等于 $2$？",
            "左边 $1\\cdot2=2$，右边 $0+2=2$，对的。",
            "没错。再试一次 $n=2$，如果也对，就可以放心了。",
        ]),
        ("斜面上的受力分析", "高一物理", 3,
            ["木块静止在 30° 的斜面上，摩擦力多大？", "沿斜面方向平衡：$f=mg\\sin30^\\circ=\\frac{1}{2}mg$。\n\n先别急着用 $f=\\mu N$，那是**滑动**摩擦力。木块没有动，你知道它受的是哪一种吗？"]),
        ("配平氧化还原反应", null, 5, ["$\\ce{Cu + HNO3}$（稀）怎么配平？", "先标化合价：铜升 $2$，氮降 $3$，最小公倍数是 $6$。\n\n$$\\ce{3Cu + 8HNO3 = 3Cu(NO3)2 + 2NO ^ + 4H2O}$$"]),
        ("A question about the unit circle", null, 40, ["Why is $\\sin^2\\theta+\\cos^2\\theta=1$?", "A point on the unit circle is $(\\cos\\theta,\\sin\\theta)$, and its distance from the origin is $1$. Which theorem connects the three lengths?"]),
    ];

    public static async Task Load()
    {
        var (library, backend) = (App.Library, App.Backend);
        foreach (var name in new[] { "高二数学", "高一物理" }) await library.CreateProject(name);
        foreach (var (title, project, days, messages) in Chats)
        {
            var (id, anchor) = (Ids.New(), "");
            JsonArray changes = [];
            foreach (var (text, i) in messages.Select((text, i) => (text, i)))
            {
                var message = Ids.New();
                if (i % 2 == 0) anchor = message;
                changes.Add((JsonNode)new JsonObject { ["id"] = message, ["anchor"] = anchor, ["message"] = new JsonObject { ["role"] = i % 2 == 0 ? "user" : "assistant", ["text"] = text } });
            }
            var data = new JsonObject
            {
                ["id"] = id, ["title"] = title, ["named"] = true, ["updated"] = Ids.Now() - days * 86_400_000L, ["live"] = false, ["create"] = true, ["changes"] = changes, ["files"] = new JsonArray(),
            };
            if (library.Projects.FirstOrDefault(p => p.Name == project) is { } owner) data["project_id"] = owner.Id;
            await library.Work.Add(() => backend.SaveConversation(data));
        }
        library.Load();
    }
}
