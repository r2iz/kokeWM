// SPDX-License-Identifier: GPL-3.0-or-later
using System.Diagnostics;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>The waits of a connection, which kokeWM takes one at a time. Each is asked in short
/// turns, so that several share the connection and a cancelled one is soon out of the way.</summary>
internal sealed class AgentWaits(AgentConnection connection)
{
    public static readonly TimeSpan Turn = TimeSpan.FromSeconds(1);
    private readonly ReplySlot _slot = new();

    public async Task<WaitResult> WaitAsync(Func<JsonObject> condition, TimeSpan timeout, TimeSpan turn, CancellationToken ct)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(timeout, TimeSpan.Zero);
        var clock = Stopwatch.StartNew();
        while (true)
        {
            var left = timeout - clock.Elapsed;
            var request = condition();
            request["op"] = "wait";
            request["timeout_ms"] = Math.Max(1, (int)(left < turn ? left : turn).TotalMilliseconds);
            var result = await AskAsync(request, ct).ConfigureAwait(false);
            if (result.Reason != WaitReason.Timeout || clock.Elapsed >= timeout)
            {
                return result;
            }
        }
    }

    private async Task<WaitResult> AskAsync(JsonObject request, CancellationToken ct)
    {
        await _slot.EnterAsync(ct).ConfigureAwait(false);
        Task<JsonElement>? reply = null;
        try
        {
            reply = await connection.SendAsync(request, ct).ConfigureAwait(false);
            var wait = Wire.Read<Wire.Wait>(await reply.WaitAsync(ct).ConfigureAwait(false));
            return new WaitResult(
                wait.Reason switch
                {
                    "changed" => WaitReason.Changed,
                    "quiet" => WaitReason.Quiet,
                    "timeout" => WaitReason.Timeout,
                    "ended" => WaitReason.Ended,
                    _ => throw AgentException.Protocol($"a wait ended with the unknown reason '{wait.Reason}'"),
                },
                wait.Revision);
        }
        finally
        {
            _slot.LeaveAfter(reply ?? Task.CompletedTask);
        }
    }
}
