// SPDX-License-Identifier: MIT
using System.Numerics;

namespace Koke.Policy.Sdk;

// What a decoration's look depends on (stage 3; ADR-031 decisions 30-33): the atoms of a slot's
// state space, whose combinations kokeWM switches between without asking the policy, and what
// it tells the policy for it to rebuild a window's tree.

/// <summary>The atoms a slot's cases and presence are about: at most 8, so at most 256 combinations.</summary>
public sealed record UiStateSpace(UiList<UiAtom> Atoms);

/// <summary>A fact about a window that is true or false.</summary>
public abstract record UiAtom
{
    private protected UiAtom()
    {
    }

    /// <summary>A state kokeWM knows of the window.</summary>
    public sealed record State(UiStateAtom Value) : UiAtom;

    /// <summary>
    /// Whether the window's <paramref name="Field"/> matches <paramref name="Pattern"/> (at most 256
    /// bytes) as <paramref name="Kind"/> says.
    /// </summary>
    public sealed record Matcher(UiMatchField Field, UiMatchKind Kind, string Pattern) : UiAtom;
}

/// <summary>The states of a window an atom can be.</summary>
public enum UiStateAtom
{
    /// <summary>The pointer is on the decoration (not on its client area).</summary>
    Hovered = 1,
    /// <summary>A button is held on the decoration.</summary>
    Pressed = 2,
    /// <summary>The window has the policy's focus.</summary>
    Focused = 3,
    /// <summary>The window is maximized.</summary>
    Maximized = 4,
    /// <summary>The window is fullscreen (and has no decoration drawn).</summary>
    Fullscreen = 5,
    /// <summary>The window is tiled at its left edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    SnappedLeft = 6,
    /// <summary>The window is tiled at its right edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    SnappedRight = 7,
    /// <summary>The window is tiled at its top edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    SnappedTop = 8,
    /// <summary>The window is tiled at its bottom edge: a snap zone's result touches the output's, or the policy said so (<c>SetTiled</c>, stage 6).</summary>
    SnappedBottom = 9,
    /// <summary>The user moves the window.</summary>
    Moving = 10,
    /// <summary>The user resizes the window.</summary>
    Resizing = 11,
    /// <summary>An activation of the window was not granted, and it has not had the focus since.</summary>
    Urgent = 12,
    /// <summary>The window is xwayland-satellite's.</summary>
    Xwayland = 13,
    /// <summary>
    /// The window itself is shared (stage 5): a screen cast of it, or a capture session of it that
    /// is not a cursor's (never a monitor's). Never a rebuild input, nor an insets' atom.
    /// </summary>
    Captured = 14,
    /// <summary>The window has a resolved app icon (stage 5).</summary>
    HasIcon = 15,
}

/// <summary>What a matcher reads of a window.</summary>
public enum UiMatchField
{
    /// <summary>Its title.</summary>
    Title = 1,
    /// <summary>Its app id.</summary>
    AppId = 2,
}

/// <summary>How a matcher matches.</summary>
public enum UiMatchKind
{
    /// <summary>The whole text.</summary>
    Exact = 1,
    /// <summary>The text's start.</summary>
    Prefix = 2,
    /// <summary>A pattern of <c>*</c> and <c>?</c>.</summary>
    Glob = 3,
}

/// <summary>
/// A set of a state space's combinations: combination <c>i</c> is the one in which atom <c>j</c>
/// has the value of bit <c>j</c> of <c>i</c>.
/// </summary>
public readonly record struct UiMask
{
    readonly ulong _bits0, _bits1, _bits2, _bits3;

    /// <summary>How many combinations a mask can hold.</summary>
    public const int Combinations = 256;

    UiMask(ulong bits0, ulong bits1, ulong bits2, ulong bits3)
    {
        (_bits0, _bits1, _bits2, _bits3) = (bits0, bits1, bits2, bits3);
    }

    /// <summary>The mask of <paramref name="combinations"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">A combination is not below <see cref="Combinations"/>.</exception>
    public static UiMask Of(params ReadOnlySpan<int> combinations)
    {
        Span<ulong> bits = stackalloc ulong[4];
        foreach (int combination in combinations)
        {
            ArgumentOutOfRangeException.ThrowIfNegative(combination);
            ArgumentOutOfRangeException.ThrowIfGreaterThanOrEqual(combination, Combinations);
            bits[combination / 64] |= 1UL << (combination % 64);
        }
        return new(bits[0], bits[1], bits[2], bits[3]);
    }

    /// <summary>Whether <paramref name="combination"/> is in the mask.</summary>
    public bool Holds(int combination) => combination is >= 0 and < Combinations && (Word(combination / 64) & (1UL << (combination % 64))) != 0;

    /// <summary>How many combinations are in the mask.</summary>
    public int Count => BitOperations.PopCount(_bits0) + BitOperations.PopCount(_bits1) + BitOperations.PopCount(_bits2) + BitOperations.PopCount(_bits3);

    /// <summary>The combinations in the mask, in order.</summary>
    public IEnumerable<int> Members() => Enumerable.Range(0, Combinations).Where(Holds).ToArray();

    ulong Word(int index) => index switch
    {
        0 => _bits0,
        1 => _bits1,
        2 => _bits2,
        _ => _bits3,
    };

    /// <summary>The combinations in the mask, as a collection expression writes them.</summary>
    public override string ToString() => $"[{string.Join(", ", Members())}]";
}

/// <summary>What changes of a node's style in the combinations of <paramref name="When"/>.</summary>
public sealed record UiCase(UiMask When, UiStyle Style);

/// <summary>A decoration's insets in the combinations of <paramref name="When"/> (of window-state atoms only).</summary>
public sealed record UiInsetsCase(UiMask When, UiInsets Insets);

/// <summary>What a decoration's tree was built from that kokeWM cannot switch on: kokeWM tells the policy of each window's (<see cref="Event.UiStateNotice"/>).</summary>
public sealed record UiRebuildInputs
{
    /// <summary>Atoms past the state space's 8 (at most 8).</summary>
    public UiList<UiAtom> Atoms { get; init; } = [];

    /// <summary>The title's text (which comes in the world).</summary>
    public bool Title { get; init; }

    /// <summary>The app id's text (which comes in the world).</summary>
    public bool AppId { get; init; }
}
