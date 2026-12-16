// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

// The UI the policy declares and kokeWM draws (stage 3; ADR-031; m6-plan 4.3, 4.3a): the
// decorations of the server-side-decorated windows, as trees of nodes in slots
// (Command.UiDeclare) and changes to them (Command.UiPatch). kokeWM lays them out, draws them,
// hit-tests them and plays their animations itself; a policy hears only the clicks on its
// CUSTOM nodes (Event.UiClicked). A value the contract leaves out is null here, and means what
// the contract says its absence means.

/// <summary>A node's id: unique in its slot, not 0. kokeWM reads nothing in it.</summary>
public readonly record struct UiNodeId(uint Value);

/// <summary>A slot's id, the policy's. Declaring an id again replaces its slot, in its place.</summary>
public readonly record struct UiSlotId(uint Value);

/// <summary>A color: <c>0xRRGGBBAA</c>, straight alpha, in the meaning of untagged SDR content (1.0 is the reference white).</summary>
public readonly record struct UiColor(uint Rgba);

/// <summary>The key kokeWM knows an image by (stage 3; its DeclareImage's): SHA-256 of the image, as the contract says.</summary>
public sealed record UiImageKey(UiList<byte> Bytes);

/// <summary>Whole logical pixels around a window, 0 to 256 each.</summary>
public readonly record struct UiInsets(uint Top, uint Right, uint Bottom, uint Left);

/// <summary>The decoration of the server-side-decorated windows that match (<see cref="Command.UiDeclare"/>).</summary>
public sealed record UiDecoration
{
    /// <summary>The tree, with exactly one <see cref="UiContent.ClientArea"/>: where the window goes.</summary>
    public required UiNode Root { get; init; }

    /// <summary>Which windows; null: every window.</summary>
    public WindowMatch? Match { get; init; }

    /// <summary>The insets around the window; null: 0 on every side.</summary>
    public UiInsets? Insets { get; init; }

    /// <summary>The atoms the tree's cases and presence are about (at most 8); null: none, one combination.</summary>
    public UiStateSpace? Space { get; init; }

    /// <summary>The insets by the window's state, the first that holds (at most 16; on window-state atoms only).</summary>
    public UiList<UiInsetsCase> InsetsCases { get; init; } = [];

    /// <summary>Whether it is the default package's decoration (kokeWM keeps it for when no policy runs).</summary>
    public bool DefaultPackage { get; init; }

    /// <summary>What kokeWM tells the policy of each window for it to rebuild the window's tree (<see cref="Event.UiStateNotice"/>); null: nothing.</summary>
    public UiRebuildInputs? RebuildOn { get; init; }
}

/// <summary>One node of a tree.</summary>
public sealed record UiNode
{
    /// <summary>Its id.</summary>
    public required UiNodeId Id { get; init; }

    /// <summary>What kokeWM does with it; null: nothing (its press and drag go to the nearest role on the way to the root).</summary>
    public UiRole? Role { get; init; }

    /// <summary>The edges a <see cref="UiRole.ResizeEdge"/> resizes; null or none: every edge.</summary>
    public ResizeEdges? Edges { get; init; }

    /// <summary>Its children (a box's only).</summary>
    public UiList<UiNode> Children { get; init; } = [];

    /// <summary>What it shows: a box by default.</summary>
    public UiContent Content { get; init; } = new UiContent.Box();

    /// <summary>Its style; null: every property unspecified.</summary>
    public UiStyle? Style { get; init; }

    /// <summary>What changes of its style while the pointer is on it, over its cases; null: nothing.</summary>
    public UiStyle? Hover { get; init; }

    /// <summary>What changes of its style while a button is held on it, over hover; null: nothing.</summary>
    public UiStyle? Pressed { get; init; }

    /// <summary>The band a <see cref="UiRole.ResizeEdge"/> takes, logical pixels, 0 to 32; null: 4.</summary>
    public uint? EdgeBand { get; init; }

    /// <summary>Its draw-only tracks; null: none.</summary>
    public UiMotion? Motion { get; init; }

    /// <summary>What changes of its style in the combinations of the slot's atoms, the first that holds (at most 16).</summary>
    public UiList<UiCase> Cases { get; init; } = [];

    /// <summary>The combinations it is in; null: every one.</summary>
    public UiMask? Present { get; init; }

    /// <summary>How its and its subtree's properties change; null: as its parent's.</summary>
    public UiAnimation? Animation { get; init; }

    /// <summary>How each property changes, over <see cref="Animation"/> (one each).</summary>
    public UiList<UiPropertyAnimation> Animations { get; init; } = [];

    /// <summary>Values the user's interaction drives (at most 4).</summary>
    public UiList<UiBinding> Bindings { get; init; } = [];
}

/// <summary>What kokeWM does with a node on its own; only the clicks on <see cref="Custom"/> nodes go to the policy.</summary>
public enum UiRole
{
    /// <summary>Closes the window.</summary>
    Close = 1,
    /// <summary>Maximizes the window, or restores it from maximized.</summary>
    Maximize = 2,
    /// <summary>Minimizes the window.</summary>
    Minimize = 3,
    /// <summary>A drag moves the window.</summary>
    Move = 4,
    /// <summary>A drag at its edges resizes the window.</summary>
    ResizeEdge = 5,
    /// <summary>The title's text: a drag moves the window.</summary>
    Title = 6,
    /// <summary>A click goes to the policy (<see cref="Event.UiClicked"/>).</summary>
    Custom = 7,
}

/// <summary>What a node shows.</summary>
public abstract record UiContent
{
    private protected UiContent()
    {
    }

    /// <summary>Nothing but its style: a box, the one content with children.</summary>
    public sealed record Box : UiContent;

    /// <summary>A text.</summary>
    public sealed record Text(UiText Value) : UiContent;

    /// <summary>An image kokeWM holds, by its key.</summary>
    public sealed record Image(UiImageKey Key) : UiContent;

    /// <summary>Where the window goes: exactly one in a decoration's tree.</summary>
    public sealed record ClientArea : UiContent;

    /// <summary>A built-in glyph.</summary>
    public sealed record Icon(UiIcon Value) : UiContent;

    /// <summary>The window's resolved app icon, drawn by kokeWM at the output scale (stage 5).</summary>
    public sealed record WindowAppIcon : UiContent;
}

/// <summary>A built-in glyph; a switch by the window's state (maximize, restore) is two nodes, each <see cref="UiNode.Present"/> in its states.</summary>
public enum UiIcon
{
    /// <summary>Close.</summary>
    Close = 1,
    /// <summary>Maximize.</summary>
    Maximize = 2,
    /// <summary>Restore.</summary>
    Restore = 3,
    /// <summary>Minimize.</summary>
    Minimize = 4,
}

/// <summary>A text node's text.</summary>
public abstract record UiText
{
    private protected UiText()
    {
    }

    /// <summary>This text, at most 4 KiB.</summary>
    public sealed record Literal(string Value) : UiText;

    /// <summary>The window's title (cut to 512 bytes), which kokeWM puts in.</summary>
    public sealed record WindowTitle : UiText;

    /// <summary>The window's app id, which kokeWM puts in.</summary>
    public sealed record WindowAppId : UiText;
}

/// <summary>One change of a slot's tree (<see cref="Command.UiPatch"/>).</summary>
public abstract record UiOp
{
    private protected UiOp()
    {
    }

    /// <summary>The subtree whose root has <paramref name="Node"/>'s id, replaced by it.</summary>
    public sealed record Replace(UiNode Node) : UiOp;

    /// <summary><paramref name="Node"/> put among <paramref name="Parent"/>'s children at <paramref name="Index"/> (past the end: last).</summary>
    public sealed record Insert(UiNodeId Parent, uint Index, UiNode Node) : UiOp;

    /// <summary>The subtree whose root is <paramref name="Id"/>, taken away.</summary>
    public sealed record Remove(UiNodeId Id) : UiOp;

    /// <summary>The whole style of <paramref name="State"/> of node <paramref name="Id"/>: <paramref name="Style"/> (null: none).</summary>
    public sealed record SetStyle(UiNodeId Id, UiStyleState State, UiStyle? Style) : UiOp;

    /// <summary>Text node <paramref name="Id"/>'s text.</summary>
    public sealed record SetText(UiNodeId Id, UiText Text) : UiOp;

    /// <summary>The decoration's insets and their cases, both (a slot's patch only).</summary>
    public sealed record SetInsets(UiInsets Insets, UiList<UiInsetsCase> Cases) : UiOp;

    /// <summary>Node <paramref name="Id"/>'s tracks, whole (null: none).</summary>
    public sealed record SetMotion(UiNodeId Id, UiMotion? Motion) : UiOp;

    /// <summary>The fields of the node with <paramref name="Node"/>'s id, but its children (it has none; the node's own stay).</summary>
    public sealed record UpdateNode(UiNode Node) : UiOp;
}

/// <summary>The states a node's style is set for (<see cref="UiOp.SetStyle"/>).</summary>
public enum UiStyleState
{
    /// <summary><see cref="UiNode.Style"/>.</summary>
    Base = 1,
    /// <summary><see cref="UiNode.Hover"/>.</summary>
    Hover = 2,
    /// <summary><see cref="UiNode.Pressed"/>.</summary>
    Pressed = 3,
}
