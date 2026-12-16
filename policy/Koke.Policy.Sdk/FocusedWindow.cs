// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// The actions a key binding can have kokeWM run on the focused window by itself, without asking
/// the policy (<see cref="PolicyBuilder.Bind(string, WindowAction, BindingFlags?)"/>): they work
/// even while the policy is slow or gone.
/// </summary>
public static class FocusedWindow
{
    /// <summary>Asks the window's client to close it.</summary>
    public static WindowAction Close() => new WindowAction.Close();

    /// <summary>Puts the window in front of the others.</summary>
    public static WindowAction Raise() => new WindowAction.Raise();

    /// <summary>Puts the window behind the others.</summary>
    public static WindowAction Lower() => new WindowAction.Lower();

    /// <summary>Minimizes the window.</summary>
    public static WindowAction Minimize() => new WindowAction.SetMinimized(true);

    /// <summary>Puts the window in <paramref name="state"/>.</summary>
    public static WindowAction SetState(WindowState state) => new WindowAction.SetState(state);

    /// <summary>Maximizes the window.</summary>
    public static WindowAction Maximize() => SetState(WindowState.Maximized);

    /// <summary>Gives the window its own size back; a fullscreen window goes back to the state it had before (maximized stays maximized).</summary>
    public static WindowAction Restore() => SetState(WindowState.Normal);

    /// <summary>Makes the window fullscreen.</summary>
    public static WindowAction Fullscreen() => SetState(WindowState.Fullscreen);
}
