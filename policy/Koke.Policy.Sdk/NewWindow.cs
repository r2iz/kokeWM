// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// A window kokeWM asks the policy to manage before it is shown: what its client said of it
/// (<see cref="Hints"/>), and the world it comes into. Window rules match on it and placements
/// place it.
/// </summary>
public sealed class NewWindow
{
    /// <summary>Window <paramref name="id"/>, of <paramref name="hints"/>, coming into <paramref name="world"/>.</summary>
    public NewWindow(World world, WindowId id, ManageHints hints)
        : this(world, id, hints, hints.Size)
    {
    }

    NewWindow(World world, WindowId id, ManageHints hints, Size? size)
    {
        World = world;
        Id = id;
        Hints = hints;
        Size = size;
        Parent = world.Window(hints.Parent);
        Output = world.OutputForNewWindow();
    }

    /// <summary>The world as it is before the window comes.</summary>
    public World World { get; }

    /// <summary>The window's id.</summary>
    public WindowId Id { get; }

    /// <summary>What its client said of it.</summary>
    public ManageHints Hints { get; }

    /// <summary>Its client's application id (<c>app_id</c>).</summary>
    public string AppId => Hints.AppId;

    /// <summary>Its title.</summary>
    public string Title => Hints.Title;

    /// <summary>Whether it is a dialog: its client gave it a parent window.</summary>
    public bool IsDialog => Hints.Parent is not null;

    /// <summary>Its parent window, when it is a dialog of a window in the world.</summary>
    public WindowInfo? Parent { get; }

    /// <summary>Whether its client says it is a modal dialog of its parent (stage 7; <see cref="WindowInfo.Modal"/>).</summary>
    public bool Modal => Hints.Modal;

    /// <summary>What its client calls this toplevel among its own (stage 7; <see cref="WindowInfo.ToplevelTag"/>); empty: it said nothing.</summary>
    public string ToplevelTag => Hints.ToplevelTag;

    /// <summary>The same for a person to read (stage 7; <see cref="WindowInfo.ToplevelDescription"/>); empty: it said nothing.</summary>
    public string ToplevelDescription => Hints.ToplevelDescription;

    /// <summary>The size it will have, when it is known: the window rules', else its client's.</summary>
    public Size? Size { get; }

    /// <summary>
    /// The output it goes on unless a placement says otherwise (<see cref="WorldQueries.OutputForNewWindow"/>);
    /// null without outputs.
    /// </summary>
    public OutputInfo? Output { get; }

    /// <summary>This window at <paramref name="size"/>, or at its own size when null.</summary>
    internal NewWindow WithSize(Size? size) => size is null ? this : new(World, Id, Hints, size);
}
