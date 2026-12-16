// SPDX-License-Identifier: GPL-3.0-or-later
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>What the host does with a message of the world kokeWM sent (ADR-022 decision 6).</summary>
enum WorldFollow
{
    /// <summary>It holds the world the message makes.</summary>
    Held,
    /// <summary>It holds no world the change applies to: it sends Resync and waits for the whole world.</summary>
    Resync,
    /// <summary>It waits for the whole world after a Resync: it drops the change.</summary>
    Dropped,
    /// <summary>A session starts (Welcome): the world of the one before is forgotten.</summary>
    Forgot,
}

/// <summary>
/// The world the host holds, kept by the whole worlds and the changes (WorldDelta, version 2)
/// kokeWM sends, as koke-policy's <c>delta::Replica</c> keeps it: a change applies to the world
/// whose serial is its base, and a change that does not apply (another base, a shape kokeWM never
/// makes, a value of an enum no version has) makes the host send Resync once and drop the changes
/// after it until the whole world comes. Meanwhile the host answers on the world it holds. The
/// windows stay in the order of their ids.
/// </summary>
sealed class WorldReplica
{
    W.World? _world;
    bool _resyncing;

    /// <summary>The world held, if any (the host's own: no message aliases it).</summary>
    public W.World? World => _world;

    /// <summary>A session starts: the world of the one before is forgotten.</summary>
    public WorldFollow Welcome()
    {
        _world = null;
        _resyncing = false;
        return WorldFollow.Forgot;
    }

    /// <summary>kokeWM sent the whole <paramref name="world"/>.</summary>
    public WorldFollow Full(W.World world)
    {
        _world = world.Clone();
        _resyncing = false;
        return WorldFollow.Held;
    }

    /// <summary>kokeWM sent <paramref name="delta"/>: what the host does, and why it does not apply when it does not.</summary>
    public (WorldFollow Follow, string? Refused) Delta(W.WorldDelta delta)
    {
        if (_resyncing) return (WorldFollow.Dropped, null);
        string? refused = _world is null ? null : Refusal(_world, delta);
        if (_world is null || refused is not null)
        {
            _resyncing = true;
            return (WorldFollow.Resync, refused);
        }
        _world = Applied(_world, delta);
        return (WorldFollow.Held, null);
    }

    // Why `delta` does not apply to `world` (the names of koke-policy's DeltaError, and BadEnum), or null.
    static string? Refusal(W.World world, W.WorldDelta delta)
    {
        if (delta.Base != world.Serial) return "Base";
        if (delta.Windows.Any(w => w.Id is null || w.Rect is null)) return "Missing";
        HashSet<W.PolicyWindowId> seen = [];
        foreach (var id in delta.Windows.Select(w => w.Id).Concat(delta.Removed))
        {
            if (seen.Add(id)) continue;
            return delta.Windows.Any(w => Equals(w.Id, id)) && delta.Removed.Contains(id) ? "RemovedAndChanged" : "Twice";
        }
        if (delta.Removed.Any(id => !world.Windows.Any(w => Equals(w.Id, id)))) return "UnknownRemoved";
        bool known = delta.Windows.All(w => Known(w.State)) && (delta.KeyboardOwner is null || Known(delta.KeyboardOwner.Kind));
        return known ? null : "BadEnum";
    }

    // A value of the enum that is not UNSPECIFIED (0), as koke-policy's strict conversion takes it.
    static bool Known<T>(T value) where T : struct, Enum => Enum.IsDefined(value) && Convert.ToInt32(value) != 0;

    static W.World Applied(W.World world, W.WorldDelta delta)
    {
        var now = world.Clone();
        now.Serial = delta.Serial;
        var windows = now.Windows.Where(w => !delta.Removed.Contains(w.Id)).ToList();
        foreach (var changed in delta.Windows)
        {
            int at = windows.FindIndex(w => Equals(w.Id, changed.Id));
            if (at >= 0) windows[at] = changed.Clone();
            else windows.Add(changed.Clone());
        }
        now.Windows.Clear();
        now.Windows.Add(windows.OrderBy(w => w.Id?.Index ?? 0).ThenBy(w => w.Id?.Generation ?? 0));
        if (delta.Outputs is { } outputs) Replace(now.Outputs, outputs.Outputs);
        if (delta.Stack is { } stack) Replace(now.Stack, stack.Stack);
        if (delta.WindowFocus is { } focus) now.WindowFocus = focus.WindowFocus?.Clone();
        if (delta.KeyboardOwner is { } owner) now.KeyboardOwnerKind = owner.Kind;
        if (delta.Groups is { } groups) Replace(now.Groups, groups.Groups);
        return now;
    }

    static void Replace<T>(Google.Protobuf.Collections.RepeatedField<T> held, IEnumerable<T> sent) where T : Google.Protobuf.IDeepCloneable<T>
    {
        held.Clear();
        held.Add(sent.Select(item => item.Clone()));
    }
}
