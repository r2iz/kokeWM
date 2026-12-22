// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>Leave to see a target. It sends no input, and does not keep the user from the target.</summary>
public sealed class ScreenGrant : AgentGrant
{
    private const int MaxImage = 16 << 20;
    private const int MaxPiece = 32 << 10;
    private readonly AgentConnection _connection;
    private readonly AgentWaits _waits;
    private readonly ReplySlot _observing = new();

    internal ScreenGrant(AgentConnection connection, AgentWaits waits, Wire.Grant grant)
        : base(connection, grant)
    {
        _connection = connection;
        _waits = waits;
    }

    /// <summary>Captures the target now. One at a time; more wait their turn.</summary>
    public async Task<Observation> ObserveAsync(CancellationToken ct = default)
    {
        await _observing.EnterAsync(ct).ConfigureAwait(false);
        Task last = Task.CompletedTask;
        try
        {
            var seen = Wire.Read<Wire.Seen>(await AskAsync(Request("observe")).ConfigureAwait(false));
            var size = seen.Image.Bytes;
            if (seen.Image.Format != "png" || size is <= 0 or > MaxImage || seen.Image.Width <= 0 || seen.Image.Height <= 0)
            {
                throw AgentException.Protocol($"an image of {size} bytes of '{seen.Image.Format}'");
            }

            var png = new byte[size];
            for (var offset = 0; offset < size;)
            {
                var read = Request("image_read");
                read["observation"] = seen.Observation;
                read["offset"] = offset;
                var piece = Wire.Read<Wire.Piece>(await AskAsync(read).ConfigureAwait(false));
                var room = png.AsSpan(offset, Math.Min(MaxPiece, size - offset));
                if (!Convert.TryFromBase64String(piece.Data, room, out var length) || length == 0
                    || (piece.Next is { } next && next != offset + length))
                {
                    throw AgentException.Protocol($"a broken piece of an image at {offset}");
                }

                offset += length;
            }

            return new Observation(seen, png);
        }
        finally
        {
            _observing.LeaveAfter(last);
        }

        async Task<JsonElement> AskAsync(JsonObject request)
        {
            var reply = await _connection.SendAsync(request, ct).ConfigureAwait(false);
            last = reply;
            return await OutcomeAsync(reply.WaitAsync(ct), ct).ConfigureAwait(false);
        }
    }

    /// <summary>Waits until the target may have changed since a revision
    /// (<see cref="Observation.Revision"/>, <see cref="WaitResult.Revision"/>).</summary>
    public Task<WaitResult> WaitForChangeAsync(ulong since, TimeSpan timeout, CancellationToken ct = default) =>
        OutcomeAsync(
            _waits.WaitAsync(
                () =>
                {
                    var request = Request("wait");
                    request["for"] = "change";
                    request["since"] = since;
                    return request;
                },
                timeout,
                AgentWaits.Turn,
                ct),
            ct);

    /// <summary>Waits until the target has not changed for <paramref name="quiet"/> (200 ms to 5 s).
    /// Something that keeps moving, as a video, never gets there: look at the reason.</summary>
    /// <param name="quiet">How long without a change.</param>
    /// <param name="timeout">How long to wait at most, by default 10 s.</param>
    /// <param name="ct">Cancels the wait.</param>
    public async Task<WaitResult> WaitForQuietAsync(TimeSpan quiet, TimeSpan? timeout = null, CancellationToken ct = default)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(quiet, TimeSpan.FromMilliseconds(200));
        ArgumentOutOfRangeException.ThrowIfGreaterThan(quiet, TimeSpan.FromSeconds(5));
        return await OutcomeAsync(
            _waits.WaitAsync(
                () =>
                {
                    var request = Request("wait");
                    request["for"] = "quiet";
                    request["quiet_ms"] = (int)quiet.TotalMilliseconds;
                    return request;
                },
                timeout ?? TimeSpan.FromSeconds(10),
                quiet + AgentWaits.Turn,
                ct),
            ct).ConfigureAwait(false);
    }
}
