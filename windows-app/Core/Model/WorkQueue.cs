namespace StudyPal;

/// Runs work one after another, in the order it was queued.
public sealed class WorkQueue
{
    private Task tail = Task.CompletedTask;

    public Task<T> Add<T>(Func<Task<T>> work)
    {
        var task = After(tail, work);
        tail = Quiet(task);
        return task;
    }
    public Task Add(Func<Task> work) => Add(async () =>
    {
        await work();
        return true;
    });
    public async Task Idle()
    {
        for (Task? last = null; last != tail;)
        {
            last = tail;
            await last;
            // Whoever waited for that work goes on first, and may queue more.
            await Task.Yield();
        }
    }
    private static async Task<T> After<T>(Task previous, Func<Task<T>> work)
    {
        await previous;
        // Never inside the call that queued it.
        await Task.Yield();
        return await work();
    }
    private static async Task Quiet(Task task)
    {
        try { await task; } catch (Exception) { /* Whoever queued it hears about it. */ }
    }
}
