// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// When the focus follows the mouse (<see cref="PolicyBuilder.FocusFollowsMouse"/>), as Sway's
/// <c>focus_follows_mouse</c> says it.
/// </summary>
public enum FocusFollowsMouseMode
{
    /// <summary>The window the pointer moves onto takes the focus (Sway's <c>yes</c>).</summary>
    Yes,
    /// <summary>
    /// Also the window the pointer moves within when it does not have the focus, once after each
    /// change of the focus (Sway's <c>always</c>).
    /// </summary>
    Always,
}

/// <summary>
/// Which window a notice of the window under the pointer gives the focus when the focus follows
/// the mouse (Sway's <c>focus_follows_mouse</c>); <see cref="PolicyBuilder.FocusFollowsMouse"/>
/// focuses it.
/// </summary>
static class HoverFocus
{
    /// <summary>
    /// The window <paramref name="hover"/> tells, when it is the one to focus in
    /// <paramref name="mode"/>: told for a motion onto it (<see cref="HoverCause.Motion"/>), or in
    /// <see cref="FocusFollowsMouseMode.Always"/> for a motion within it without the focus
    /// (<see cref="HoverCause.MotionUnfocused"/>), shown in <paramref name="world"/>, and no window
    /// cycle goes (<paramref name="cycling"/>). Else null: never for a change of the scene
    /// (<see cref="HoverCause.Scene"/>) or for no window. It may be the window
    /// <paramref name="world"/> shows focused: the caller decides whether that one is focused
    /// again (the world may not show a focus asked for before yet).
    /// </summary>
    public static WindowId? Target(FocusFollowsMouseMode mode, Event.PointerHover hover, World world, bool cycling)
    {
        bool moved = hover.Cause == HoverCause.Motion
            || (hover.Cause == HoverCause.MotionUnfocused && mode == FocusFollowsMouseMode.Always);
        if (!moved || cycling || world.Window(hover.Window) is not { } window) return null;
        return world.Shows(window) ? window.Id : null;
    }
}
