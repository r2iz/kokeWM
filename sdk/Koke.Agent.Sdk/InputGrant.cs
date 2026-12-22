// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text;
using System.Text.Json.Nodes;

namespace Koke.Agent;

/// <summary>A pointer button.</summary>
public enum MouseButton
{
    /// <summary>The primary one.</summary>
    Left = 272,

    /// <summary>The secondary one.</summary>
    Right = 273,

    /// <summary>The wheel's.</summary>
    Middle = 274,
}

/// <summary>Control of a target. The user cannot use the target meanwhile, so return it soon.
/// A completed action was delivered to the app; only an observation tells what came of it.
/// Cancelling an action does not undo one already sent.</summary>
public sealed class InputGrant : AgentGrant
{
    // The most kokeWM types with one temporary keymap.
    private const int MaxRunes = 247;
    private readonly AgentConnection _connection;

    internal InputGrant(AgentConnection connection, Wire.Grant grant)
        : base(connection, grant)
    {
        _connection = connection;
        Seat = grant.SeatMode;
        SeatFallback = grant.SeatFallback;
    }

    /// <summary>The devices input arrives from, or null if kokeWM tells none this SDK knows.</summary>
    public SeatMode? Seat { get; }

    /// <summary>Whether input goes through the user's seat since the window could not have the
    /// separate one that was asked for.</summary>
    public bool SeatFallback { get; }

    /// <summary>Moves the pointer. On the desktop this chooses the app that input goes to.</summary>
    public Task MoveAsync(InputPoint to, CancellationToken ct = default) => ActAsync(RequestAt("move", to), ct);

    /// <summary>Moves to a point, presses and releases, as one.</summary>
    public Task ClickAsync(InputPoint at, MouseButton button = MouseButton.Left, int count = 1, CancellationToken ct = default)
    {
        var request = RequestAt("click", at);
        request["button"] = (int)button;
        request["count"] = count;
        return ActAsync(request, ct);
    }

    /// <summary>Presses, moves and releases. If it fails or is cancelled on the way, the grant is
    /// returned instead, which lets go without dropping at the wrong place.</summary>
    public async Task DragAsync(InputPoint from, InputPoint to, MouseButton button = MouseButton.Left, CancellationToken ct = default)
    {
        await MoveAsync(from, ct).ConfigureAwait(false);
        try
        {
            await ButtonAsync(button, true, ct).ConfigureAwait(false);
            await MoveAsync(to, ct).ConfigureAwait(false);
            await ButtonAsync(button, false, ct).ConfigureAwait(false);
        }
        catch
        {
            await DisposeAsync().ConfigureAwait(false);
            throw;
        }
    }

    /// <summary>Scrolls where the pointer is, in logical pixels: right and down are positive. How
    /// far that takes the content is up to the app.</summary>
    public Task ScrollAsync(double dx, double dy, CancellationToken ct = default)
    {
        var request = Request("scroll");
        request["x"] = dx;
        request["y"] = dy;
        return ActAsync(request, ct);
    }

    /// <summary>Moves to a point and scrolls there.</summary>
    public Task ScrollAtAsync(InputPoint at, double dx, double dy, CancellationToken ct = default)
    {
        var request = RequestAt("scroll_at", at);
        request["dx"] = dx;
        request["dy"] = dy;
        return ActAsync(request, ct);
    }

    /// <summary>Turns the wheel where the pointer is, by whole notches as a mouse does: right and
    /// down are positive, 64 at most each way.</summary>
    public Task ScrollNotchesAsync(int x, int y, CancellationToken ct = default)
    {
        var request = Request("scroll");
        request["x"] = x;
        request["y"] = y;
        request["unit"] = "notch";
        return ActAsync(request, ct);
    }

    /// <summary>Moves to a point and turns the wheel there, as <see cref="ScrollNotchesAsync"/>.</summary>
    public Task ScrollNotchesAtAsync(InputPoint at, int x, int y, CancellationToken ct = default)
    {
        var request = RequestAt("scroll_at", at);
        request["dx"] = x;
        request["dy"] = y;
        request["unit"] = "notch";
        return ActAsync(request, ct);
    }

    /// <summary>Presses or releases a button. Prefer <see cref="ClickAsync"/>, which leaves nothing
    /// held.</summary>
    public Task ButtonAsync(MouseButton button, bool pressed, CancellationToken ct = default)
    {
        var request = Request("button");
        request["button"] = (int)button;
        request["pressed"] = pressed;
        return ActAsync(request, ct);
    }

    /// <summary>Presses or releases a key. Prefer <see cref="ChordAsync"/>, which leaves nothing
    /// held.</summary>
    public Task KeyAsync(Key key, bool pressed, CancellationToken ct = default)
    {
        var request = Request("key");
        request["code"] = (int)key;
        request["pressed"] = pressed;
        return ActAsync(request, ct);
    }

    /// <summary>Presses the keys in order and releases them in reverse, as one.</summary>
    public Task ChordAsync(IEnumerable<Key> keys, CancellationToken ct = default)
    {
        var request = Request("chord");
        request["codes"] = new JsonArray([.. keys.Select(key => (JsonNode)(int)key)]);
        return ActAsync(request, ct);
    }

    /// <summary>Types text, whatever the keyboard's layout. Text past 247 characters goes in several
    /// requests, so that a failure can leave its beginning typed.</summary>
    public async Task TypeAsync(string text, CancellationToken ct = default)
    {
        ArgumentNullException.ThrowIfNull(text);
        foreach (var piece in text.EnumerateRunes().Chunk(MaxRunes))
        {
            var request = Request("text");
            request["text"] = piece.Aggregate(new StringBuilder(), (sum, rune) => sum.Append(rune.ToString())).ToString();
            await ActAsync(request, ct).ConfigureAwait(false);
        }
    }

    private JsonObject RequestAt(string op, InputPoint at)
    {
        var request = Request(op);
        request["x"] = at.X;
        request["y"] = at.Y;
        if (at is ObservedPoint seen)
        {
            request["observation"] = seen.Observation;
            if (seen.RequireUnchanged)
            {
                request["require_revision"] = true;
            }
        }

        return request;
    }

    private Task ActAsync(JsonObject request, CancellationToken ct) =>
        OutcomeAsync(_connection.CallAsync(request, ct, acts: true), ct);
}
