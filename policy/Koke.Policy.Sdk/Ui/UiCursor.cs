// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

// The decoration cursor as the contract declares it (stage 3; m6-plan 4.8; the contract's
// DeclareCursor): what a cursor of the policy's looks like, where it applies and how it goes with
// the plain cursor. kokeWM checks each declaration and tells what it refuses
// (Event.DeclarationsRefused, kind Cursor). A policy declares its cursors with
// PolicyBuilder.Cursors, which checks them first and sends their images; these are what goes on
// the wire.

/// <summary>A cursor of the policy's: the policy's own number. Declaring an id again replaces its cursor, in its place.</summary>
public readonly record struct CursorId(uint Value);

/// <summary>What a cursor of the policy's looks like.</summary>
public abstract record CursorLook
{
    private protected CursorLook()
    {
    }

    /// <summary>An image kokeWM holds, by its key (<see cref="Command.DeclareImage"/>).</summary>
    public sealed record Image(UiImageKey Key) : CursorLook;

    /// <summary>
    /// A small UI tree (at most 64 nodes; no client area, role, resize edges or backdrop), which
    /// kokeWM draws once a scale when it is declared: its hover and pressed styles do not change
    /// it, unless the cursor is live (<see cref="CursorDecl.Live"/>, stage 5).
    /// </summary>
    public sealed record Tree(UiNode Root) : CursorLook;
}

/// <summary>Where a cursor of the policy's applies. Where several do: a node's hover over a window's over everywhere.</summary>
public abstract record CursorScope
{
    private protected CursorScope()
    {
    }

    /// <summary>Everywhere.</summary>
    public sealed record Everywhere : CursorScope;

    /// <summary>Over the windows <paramref name="Match"/> holds for (its app id at most 256 bytes).</summary>
    public sealed record Windows(WindowMatch Match) : CursorScope;

    /// <summary>
    /// While the pointer is over node <paramref name="Node"/> of slot <paramref name="Slot"/>'s
    /// decoration, or a node in it (a node kokeWM does not know of shows no cursor of the policy's).
    /// </summary>
    public sealed record Hover(UiSlotId Slot, UiNodeId Node) : CursorScope;
}

/// <summary>How a cursor of the policy's goes with the plain cursor.</summary>
public enum CursorForm
{
    /// <summary>Instead of the plain cursor.</summary>
    Replace = 1,
    /// <summary>Behind and around the plain cursor, which stays as it is (on the cursor plane where it is on one).</summary>
    Decorate = 2,
}

/// <summary>
/// A cursor of the policy's as <see cref="Command.DeclareCursor"/> declares it: its look, its
/// hotspot (in the look's logical pixels; for <see cref="CursorForm.Decorate"/>, from the plain
/// cursor's hotspot; kokeWM clamps it to 256 either way), where it applies and its form. kokeWM
/// refuses one with a number that is NaN or infinite.
/// </summary>
public sealed record CursorDecl(CursorLook Look, Point Hotspot, CursorScope Scope, CursorForm Form)
{
    /// <summary>A factor on the look's (SDR) colors on an HDR output, clamped to 8; 0: 1.0 (the contract's absence).</summary>
    public double Brightness { get; init; }

    /// <summary>
    /// Whether its tree plays its motion against the pointer and the buttons held (stage 5); null:
    /// drawn at rest. kokeWM refuses it on an image look. A session of an earlier stage gets the
    /// cursor without it (at rest).
    /// </summary>
    public CursorLive? Live { get; init; }
}

/// <summary>The buttons whose press a live cursor counts (<see cref="CursorLive.Buttons"/>), wherever they are pressed.</summary>
[Flags]
public enum CursorButtons
{
    /// <summary>The left button (<c>BTN_LEFT</c>).</summary>
    Left = 1,
    /// <summary>The right button (<c>BTN_RIGHT</c>).</summary>
    Right = 2,
    /// <summary>The middle button (<c>BTN_MIDDLE</c>).</summary>
    Middle = 4,
    /// <summary>The side button (<c>BTN_SIDE</c>).</summary>
    Side = 8,
    /// <summary>The extra button (<c>BTN_EXTRA</c>).</summary>
    Extra = 16,
    /// <summary>Every one of them (the contract's 0).</summary>
    All = Left | Right | Middle | Side | Extra,
}

/// <summary>
/// What makes a cursor's tree live (stage 5; m8-stage5-freeze 1.4): while one of
/// <see cref="Buttons"/> is held anywhere (on a window, a decoration, the desktop, the overview,
/// a Mod+drag of kokeWM's own), every node of its tree is pressed: its pressed styles show and
/// its Press, Release and Click tracks play (Click on a release, Release alone when kokeWM
/// cancels the press). Its tree has no hover; its pointer is always on (its velocity and speed
/// in global logical pixels a second, and its angle), its press reads global logical pixels
/// from where the button went down; the angle (<see cref="Decorations.InteractionSource.Angle"/>)
/// drives its rotation.
/// </summary>
/// <example><c>new Cursor(ring, new Point(14, 14)) { Form = CursorForm.Decorate, Live = new CursorLive { Buttons = CursorButtons.Left | CursorButtons.Right } }</c></example>
public sealed record CursorLive
{
    /// <summary>The buttons whose press counts; <see cref="CursorButtons.All"/> by default.</summary>
    /// <exception cref="ArgumentOutOfRangeException">None of them, or a button past the five.</exception>
    public CursorButtons Buttons
    {
        get;
        init
        {
            if ((value & ~CursorButtons.All) != 0)
                throw new ArgumentOutOfRangeException(nameof(value), value, $"a live cursor's buttons 0x{(uint)value:x}, past bits 0 to 4");
            if (value == 0) throw new ArgumentOutOfRangeException(nameof(value), value, "a live cursor counts one button at least (CursorButtons.All: every one)");
            field = value;
        }
    } = CursorButtons.All;
}
