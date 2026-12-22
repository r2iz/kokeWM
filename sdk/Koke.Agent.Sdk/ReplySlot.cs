// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent;

/// <summary>A place kokeWM gives to one operation at a time. It stays taken until the reply of the
/// last request in it, even when the caller has cancelled and gone.</summary>
internal sealed class ReplySlot
{
    private readonly SemaphoreSlim _free = new(1);

    public Task EnterAsync(CancellationToken ct) => _free.WaitAsync(ct);

    public void LeaveAfter(Task last) =>
        last.ContinueWith(_ => _free.Release(), CancellationToken.None, TaskContinuationOptions.ExecuteSynchronously, TaskScheduler.Default);
}
