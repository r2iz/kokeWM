// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>A window, as kokeWM names it: once the window is gone, no other window has its id.</summary>
public readonly record struct WindowId(uint Index, uint Generation);

/// <summary>An output, as kokeWM names it.</summary>
public readonly record struct OutputId(uint Value);

/// <summary>A rectangle in global logical pixels: its top-left corner and its size.</summary>
public readonly record struct Rect(double X, double Y, double Width, double Height);

/// <summary>A size in logical pixels.</summary>
public readonly record struct Size(double Width, double Height);

/// <summary>A point in global logical pixels.</summary>
public readonly record struct Point(double X, double Y);

/// <summary>Which monitor an output shows, as the monitor tells (its serial may be empty).</summary>
public sealed record HeadIdentity
{
    /// <summary>The monitor's maker.</summary>
    public string Make { get; init; } = "";

    /// <summary>Its model.</summary>
    public string Model { get; init; } = "";

    /// <summary>Its serial number, empty when it has none.</summary>
    public string Serial { get; init; } = "";

    /// <summary>The connector it is on (<c>DP-2</c>, say).</summary>
    public string Connector { get; init; } = "";
}

/// <summary>An output that shows windows.</summary>
public sealed record OutputInfo
{
    /// <summary>The output.</summary>
    public OutputId Id { get; init; }

    /// <summary>The monitor it shows.</summary>
    public HeadIdentity Identity { get; init; } = new();

    /// <summary>Where it is.</summary>
    public Rect Rect { get; init; }

    /// <summary>The part of <see cref="Rect"/> windows may use (without the panels' exclusive zones).</summary>
    public Rect Usable { get; init; }

    /// <summary>Its scale.</summary>
    public double Scale { get; init; } = 1;

    /// <summary>Whether it shows anything (false while it is powered off).</summary>
    public bool Powered { get; init; } = true;

    /// <summary>The group it shows; null: no group is declared for it (stage 2 of the contract).</summary>
    public GroupId? ActiveGroup { get; init; }
}

/// <summary>The size mode of a window.</summary>
public enum WindowState
{
    /// <summary>None said (a new window whose client asked for no mode).</summary>
    Unspecified = 0,
    /// <summary>Its own size.</summary>
    Normal = 1,
    /// <summary>The usable part of its output.</summary>
    Maximized = 2,
    /// <summary>The whole of its output.</summary>
    Fullscreen = 3,
}

/// <summary>Where a window was before kokeWM moved it off a monitor that went away.</summary>
/// <param name="Head">The monitor it was on.</param>
/// <param name="Rect">
/// Where it goes back: while the monitor is away, where it was; while it is connected, that place
/// on the monitor as it is now (inside it, at the window's size mode now; the same place when the
/// monitor came back as it was).
/// </param>
public sealed record Home(HeadIdentity Head, Rect Rect);

/// <summary>A mapped window.</summary>
public sealed record WindowInfo
{
    /// <summary>The window.</summary>
    public WindowId Id { get; init; }

    /// <summary>Its client's application id (<c>app_id</c>).</summary>
    public string AppId { get; init; } = "";

    /// <summary>Its title.</summary>
    public string Title { get; init; } = "";

    /// <summary>Where its frame is (with the decoration kokeWM draws around it, if any).</summary>
    public Rect Rect { get; init; }

    /// <summary>The output it is mostly on, if any.</summary>
    public OutputId? Output { get; init; }

    /// <summary>Its size mode.</summary>
    public WindowState State { get; init; } = WindowState.Normal;

    /// <summary>Minimized (by its client or the user); shown again by the policy.</summary>
    public bool Minimized { get; init; }

    /// <summary>Hidden by the policy (on a workspace not shown, say).</summary>
    public bool HiddenByPolicy { get; init; }

    /// <summary>The window it is a dialog of, if any.</summary>
    public WindowId? Parent { get; init; }

    /// <summary>
    /// Where it was before kokeWM moved it off a monitor that went away, until it is placed onto
    /// that monitor or moved onto another output (see <see cref="Changes.Place(WindowId, Rect)"/>);
    /// a second monitor that goes keeps the first home.
    /// </summary>
    public Home? Home { get; init; }

    /// <summary>The policy's tag (<see cref="Changes.Tag"/>), which kokeWM keeps for the window's life.</summary>
    public string Tag { get; init; } = "";

    /// <summary>Its group; null: none, it shows with every group of its output (stage 2 of the contract).</summary>
    public GroupId? Group { get; init; }

    /// <summary>
    /// Its client says it is a modal dialog of its <see cref="Parent"/> (xdg-dialog-v1; stage 7);
    /// false without a parent. A later change of this, or of <see cref="ToplevelTag"/> and
    /// <see cref="ToplevelDescription"/>, is no event: it is in the next call's world.
    /// </summary>
    public bool Modal { get; init; }

    /// <summary>
    /// What its client calls this toplevel among its own (<c>main window</c>, <c>settings</c>),
    /// untranslated, for rules (xdg-toplevel-tag-v1; stage 7); at most 128 bytes, empty: it said
    /// nothing. Not <see cref="Tag"/>, which is the policy's.
    /// </summary>
    public string ToplevelTag { get; init; } = "";

    /// <summary>
    /// What its client calls this toplevel for a person to read, translated by the client
    /// (xdg-toplevel-tag-v1; stage 7); at most 256 bytes, empty: it said nothing.
    /// </summary>
    public string ToplevelDescription { get; init; } = "";
}

/// <summary>What holds the keyboard.</summary>
public enum KeyboardOwner
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>Nothing.</summary>
    None = 1,
    /// <summary>The focused window.</summary>
    Window = 2,
    /// <summary>A popup.</summary>
    Popup = 3,
    /// <summary>A panel or another layer surface.</summary>
    Layer = 4,
    /// <summary>The lock screen.</summary>
    Lock = 5,
}

/// <summary>
/// The world as kokeWM sent it: the outputs, the mapped windows, their stack and the focus. A
/// world is never changed: <see cref="Changes"/> makes the worlds its commands leave. Two worlds
/// are equal when all of it is.
/// </summary>
public sealed record World
{
    /// <summary>Increases with every change kokeWM makes.</summary>
    public ulong Serial { get; init; }

    /// <summary>The outputs that show windows.</summary>
    public IReadOnlyList<OutputInfo> Outputs { get; init; } = [];

    /// <summary>The mapped windows.</summary>
    public IReadOnlyList<WindowInfo> Windows { get; init; } = [];

    /// <summary>The mapped windows, front to back; a dialog is always right in front of its parent.</summary>
    public IReadOnlyList<WindowId> Stack { get; init; } = [];

    /// <summary>The window that has the focus, if one has.</summary>
    public WindowId? WindowFocus { get; init; }

    /// <summary>What holds the keyboard (the focused window unless a popup, panel or lock took it).</summary>
    public KeyboardOwner KeyboardOwner { get; init; }

    /// <summary>Where the pointer is.</summary>
    public Point Pointer { get; init; }

    /// <summary>The groups the policy declared, in its order (stage 2 of the contract).</summary>
    public IReadOnlyList<GroupDecl> Groups { get; init; } = [];

    /// <summary>Whether <paramref name="other"/> is the same world, list by list.</summary>
    public bool Equals(World? other) =>
        other is not null
        && Serial == other.Serial
        && Outputs.SequenceEqual(other.Outputs)
        && Windows.SequenceEqual(other.Windows)
        && Stack.SequenceEqual(other.Stack)
        && WindowFocus == other.WindowFocus
        && KeyboardOwner == other.KeyboardOwner
        && Pointer == other.Pointer
        && Groups.SequenceEqual(other.Groups);

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(Serial, Windows.Count, Stack.Count, WindowFocus, Pointer);
}
