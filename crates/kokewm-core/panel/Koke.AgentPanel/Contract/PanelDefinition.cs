// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.AgentPanel;

/// <summary>
/// The controls of what agents may do: a card that asks, a card that lists the grants in
/// effect, a notice, and a badge on each controlled window. kokeWM decides where they are.
/// </summary>
public sealed record PanelDefinition
{
    /// <summary>What tells the kinds of access apart.</summary>
    public required Palette Accents { get; init; }

    /// <summary>The texts' fonts.</summary>
    public required TypeScale Types { get; init; }

    /// <summary>How a button's fill and edge change.</summary>
    public required ButtonMotion Motion { get; init; }

    /// <summary>The card that asks.</summary>
    public required Part Prompt { get; init; }

    /// <summary>The card with the grants in effect.</summary>
    public required Part Active { get; init; }

    /// <summary>The card that tells what happened.</summary>
    public required Part Notice { get; init; }

    /// <summary>
    /// The badge, <see cref="BadgeWidth"/> by <see cref="BadgeHeight"/>. With a name it is
    /// <see cref="NamedBadgeWidth"/> wide, or <see cref="Fact.Narrow"/> where that has no room.
    /// </summary>
    public required Part Badge { get; init; }

    /// <summary>The width of the cards' column where the output has the room.</summary>
    public required float MaxWidth { get; init; }

    /// <summary>Without room for this, none of this is shown.</summary>
    public required float MinWidth { get; init; }

    /// <summary>Between the cards.</summary>
    public required float Gap { get; init; }

    /// <summary>The badge's width.</summary>
    public required float BadgeWidth { get; init; }

    /// <summary>The badge's width on a window whose agent has a name, if the window has the room.</summary>
    public required float NamedBadgeWidth { get; init; }

    /// <summary>The badge's height.</summary>
    public required float BadgeHeight { get; init; }

    /// <summary>The pointer of each agent in control.</summary>
    public required CursorDefinition Cursor { get; init; }

    /// <summary>The user's own pointer over the controls, back to front around its hotspot.</summary>
    public required UiList<PointerDisc> Pointer { get; init; }

    /// <summary>The width of the frames around what agents control.</summary>
    public required double FrameWidth { get; init; }
}

/// <summary>The accents of viewing, of controlling a window and of controlling the desktop.</summary>
public sealed record Palette(UiColor View, UiColor Control, UiColor Desktop);

/// <summary>What a text is for.</summary>
public enum Type
{
    /// <summary>The question.</summary>
    Title,
    /// <summary>An app's name.</summary>
    Name,
    /// <summary>A sentence.</summary>
    Body,
    /// <summary>Something beside the rest.</summary>
    Caption,
    /// <summary>A button, or as strong as one.</summary>
    Button,
}

/// <summary>The font of each <see cref="Type"/>.</summary>
public sealed record TypeScale(TypeStyle Title, TypeStyle Name, TypeStyle Body, TypeStyle Caption, TypeStyle Button);

/// <summary>A size in logical pixels and a weight.</summary>
public readonly record struct TypeStyle(float Size, ushort Weight);

/// <summary>
/// How a button's fill and edge go to the look of its new state: as the pointer comes and
/// leaves, and as it is pressed and let go. Each takes at most 200 ms, on a
/// <see cref="Curve.Bezier"/> within 0 to 1.
/// </summary>
public sealed record ButtonMotion(UiAnimation.Timed Enter, UiAnimation.Timed Leave, UiAnimation.Timed Press, UiAnimation.Timed Release);
