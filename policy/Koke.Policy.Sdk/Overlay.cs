// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Sdk;

/// <summary>An overlay of the policy's: its own number, under which it shows the overlay again (stage 8).</summary>
public readonly record struct OverlayId(uint Value);

/// <summary>Which part of its output an overlay lies at (stage 8): the middle, the middle of an edge, or a corner.</summary>
public enum OverlayAnchor
{
    /// <summary>The middle of the output.</summary>
    Center = 1,
    /// <summary>The middle of the top edge.</summary>
    Top = 2,
    /// <summary>The middle of the bottom edge.</summary>
    Bottom = 3,
    /// <summary>The middle of the left edge.</summary>
    Left = 4,
    /// <summary>The middle of the right edge.</summary>
    Right = 5,
    /// <summary>The top left corner.</summary>
    TopLeft = 6,
    /// <summary>The top right corner.</summary>
    TopRight = 7,
    /// <summary>The bottom left corner.</summary>
    BottomLeft = 8,
    /// <summary>The bottom right corner.</summary>
    BottomRight = 9,
}

/// <summary>What a <see cref="Command.ShowOverlay"/> shows, where, and for how long (stage 8), as the contract has it: <see cref="Overlay"/> makes it.</summary>
public sealed record OverlayDecl(UiNode Root, OverlayAnchor Anchor)
{
    /// <summary>The output it lies on; null: the one the pointer is on.</summary>
    public OutputId? Output { get; init; }

    /// <summary>Logical pixels inwards from the edges it is anchored to; along an axis without one, to the right or down from the middle.</summary>
    public Point Margin { get; init; }

    /// <summary>How long it is shown before it fades; zero: kokeWM's 1.5 seconds.</summary>
    public TimeSpan Duration { get; init; }
}

/// <summary>
/// What an <see cref="OverlaySlot"/> shows for a moment (stage 8; ADR-047): a small tree of the
/// decorations' nodes, such as the volume as it changes. It is drawn above everything of one output
/// and in no screenshot or recording, takes no input and no focus, and goes by itself. What kokeWM
/// would refuse or clamp is refused here, when it is made.
/// </summary>
/// <example>
/// <code>
/// new Overlay(new Box { Width = 240, Height = 16, Background = back, Children = [new Box { RelativeWidth = volume / 100f, Background = bar, Animation = Spring.Smooth }] })
/// {
///     Anchor = OverlayAnchor.Bottom,
///     Margin = new Point(0, 80),
/// }
/// </code>
/// </example>
public sealed class Overlay
{
    /// <summary>The farthest it is moved from its anchor, in logical pixels (kokeWM clamps the rest there).</summary>
    public const double MaxMargin = 4096;

    /// <summary>The longest one showing lasts before it fades (kokeWM clamps the rest there).</summary>
    public static readonly TimeSpan MaxDuration = TimeSpan.FromSeconds(10);

    /// <summary>
    /// An overlay that shows <paramref name="tree"/>: at most 64 nodes, its root with a
    /// <see cref="Element.Width"/> and a <see cref="Element.Height"/> of 1 to 640 logical pixels. It
    /// reads nothing of a window (no state, title, app id, icon or client area) nor of the pointer (no
    /// role, click callback, hover or pressed look or interaction), no bindable, and has no backdrop
    /// and no shader fill. A node that shows another value than the last time moves there as its
    /// <see cref="Element.Animation"/> says, which needs the tree's shape (or its keys) to stay.
    /// </summary>
    /// <exception cref="DecorationException">The tree is not one kokeWM takes as an overlay's: the message says why.</exception>
    public Overlay(Node tree)
    {
        (Root, Images) = OverlayTree.Resolve(tree);
    }

    /// <summary>The output it lies on; null (the default): the one the pointer is on.</summary>
    public OutputId? Output { get; init; }

    /// <summary>The part of the output it lies at: the middle of the bottom edge by default. The whole output, panels and docks included.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Not an anchor of the contract.</exception>
    public OverlayAnchor Anchor
    {
        get;
        init => field = Enum.IsDefined(value)
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value, "no anchor of an overlay");
    } = OverlayAnchor.Bottom;

    /// <summary>
    /// Logical pixels inwards from the edges it is anchored to; along an axis without one, to the
    /// right or down from the middle. It stays whole on its output.
    /// </summary>
    /// <exception cref="ArgumentOutOfRangeException">Not finite, or past <see cref="MaxMargin"/>.</exception>
    public Point Margin
    {
        get;
        init => field = Within(value.X) && Within(value.Y)
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value, $"an overlay's margin is finite and at most {MaxMargin}");
    }

    /// <summary>How long it is shown before it fades, from a millisecond to <see cref="MaxDuration"/>; null (the default): kokeWM's 1.5 seconds.</summary>
    /// <exception cref="ArgumentOutOfRangeException">Shorter than a millisecond, or longer than <see cref="MaxDuration"/>.</exception>
    public TimeSpan? Duration
    {
        get;
        init => field = value is null || (value.Value >= TimeSpan.FromMilliseconds(1) && value.Value <= MaxDuration)
            ? value
            : throw new ArgumentOutOfRangeException(nameof(value), value, $"an overlay is shown for 1 ms to {MaxDuration.TotalSeconds} s");
    }

    /// <summary>The tree it declares.</summary>
    internal UiNode Root { get; }

    /// <summary>The images it shows, which the SDK sends before it.</summary>
    internal IReadOnlyList<UiImage> Images { get; }

    /// <summary>It as the contract has it.</summary>
    internal OverlayDecl Declaration => new(Root, Anchor) { Output = Output, Margin = Margin, Duration = Duration ?? TimeSpan.Zero };

    static bool Within(double at) => double.IsFinite(at) && Math.Abs(at) <= MaxMargin;
}
