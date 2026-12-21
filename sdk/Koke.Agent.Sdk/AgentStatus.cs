// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent;

/// <summary>What a grant allows.</summary>
public enum AgentAccess
{
    /// <summary>To see the target.</summary>
    Screen,

    /// <summary>To send input to the target.</summary>
    Input,
}

/// <summary>Where a grant stands.</summary>
public enum GrantState
{
    /// <summary>A state this SDK does not know. It allows nothing.</summary>
    Unknown,

    /// <summary>Behind other requests; the user is not asked yet.</summary>
    Queued,

    /// <summary>The user is asked.</summary>
    Pending,

    /// <summary>Allowed, and not yet shown on every monitor or ready for input.</summary>
    Presenting,

    /// <summary>Usable.</summary>
    Active,
}

/// <summary>The devices input arrives from.</summary>
public enum SeatMode
{
    /// <summary>The grant's own keyboard and pointer. The default for a window.</summary>
    Separate,

    /// <summary>The user's seat, for apps that know no other. The default for the desktop.</summary>
    Existing,
}

/// <summary>A grant of this connection.</summary>
/// <param name="Number">Its public number, as the panel shows it.</param>
/// <param name="Access">What it allows.</param>
/// <param name="State">Where it stands.</param>
/// <param name="Target">What it covers.</param>
/// <param name="Seat">The devices, for input.</param>
/// <param name="ExpiresIn">The time left when the status was made.</param>
public sealed record GrantInfo(
    ulong Number, AgentAccess Access, GrantState State, AgentTarget Target, SeatMode? Seat, TimeSpan? ExpiresIn)
{
    internal static GrantInfo Of(Wire.Grant grant) => new(
        grant.Number,
        grant.Access switch
        {
            "screen" => AgentAccess.Screen,
            "input" => AgentAccess.Input,
            _ => throw AgentException.Protocol($"a grant has the unknown access '{grant.Access}'"),
        },
        grant.State switch
        {
            "queued" => GrantState.Queued,
            "pending" => GrantState.Pending,
            "presenting" => GrantState.Presenting,
            "active" => GrantState.Active,
            _ => GrantState.Unknown,
        },
        grant.Target.ToPublic(),
        grant.Seat switch { "separate" => SeatMode.Separate, "existing" => SeatMode.Existing, _ => null },
        grant.ExpiresMs is { } ms ? TimeSpan.FromMilliseconds(ms) : null);
}

/// <summary>The grants of this connection at one moment.</summary>
/// <param name="Revision">Grows with every change of them.</param>
/// <param name="Grants">Those that have not ended.</param>
public sealed record AgentStatus(ulong Revision, IReadOnlyList<GrantInfo> Grants);

/// <summary>Why a wait returned.</summary>
public enum WaitReason
{
    /// <summary>Something changed.</summary>
    Changed,

    /// <summary>Nothing changed for as long as asked.</summary>
    Quiet,

    /// <summary>The time was up first.</summary>
    Timeout,

    /// <summary>The grant ended.</summary>
    Ended,
}

/// <summary>The end of a wait.</summary>
/// <param name="Reason">Why it returned.</param>
/// <param name="Revision">The revision to wait from next, if told.</param>
public sealed record WaitResult(WaitReason Reason, ulong? Revision);
