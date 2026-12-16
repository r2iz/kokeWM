// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>
/// The worlds of <see cref="Worlds"/> in the SDK's own types, for the tests of the SDK's parts
/// that take them (<see cref="Changes"/>, <see cref="Placement"/>, <see cref="NewWindow"/>).
/// </summary>
static class SdkWorlds
{
    public static WindowId Id(uint index) => new(index, 0);

    public static Rect R(double x, double y, double w, double h) => new(x, y, w, h);

    public static HeadIdentity Head(string connector) => new() { Make = "Maker", Model = "27M2V", Connector = connector };

    /// <summary>Output <paramref name="n"/> at <paramref name="at"/>, whose usable part leaves out a 30 px panel at its top.</summary>
    public static OutputInfo Output(uint n, Rect at) => new()
    {
        Id = new OutputId(n),
        Identity = Head($"DP-{n}"),
        Rect = at,
        Usable = R(at.X, at.Y + 30, at.Width, at.Height - 30),
        Scale = 1,
        Powered = true,
    };

    public static WindowInfo Window(uint n, Rect at) => new() { Id = Id(n), Rect = at, Output = new OutputId(0), State = WindowState.Normal };

    /// <summary>Two outputs side by side, the pointer on the first, no windows.</summary>
    public static World Desk() => new()
    {
        Serial = 1,
        Outputs = [Output(0, R(0, 0, 1920, 1080)), Output(1, R(1920, 0, 1280, 1024))],
        KeyboardOwner = KeyboardOwner.None,
        Pointer = new Point(10, 10),
    };

    /// <summary><see cref="Desk"/> with windows <paramref name="ns"/> (front to back) cascaded on the first output, the front one focused.</summary>
    public static World DeskWith(params uint[] ns) => Desk() with
    {
        Windows = [.. ns.Select((n, k) => Window(n, R(100 * k, 100 * k, 400, 300)))],
        Stack = [.. ns.Select(Id)],
        WindowFocus = ns.Length > 0 ? Id(ns[0]) : null,
    };

    public static WindowInfo In(World world, uint n) => world.Windows.Single(w => w.Id == Id(n));

    /// <summary><paramref name="world"/> with window <paramref name="n"/> as <paramref name="edit"/> makes it.</summary>
    public static World Edited(World world, uint n, Func<WindowInfo, WindowInfo> edit) =>
        world with { Windows = [.. world.Windows.Select(w => w.Id == Id(n) ? edit(w) : w)] };

    /// <summary><paramref name="world"/> with <paramref name="window"/> too, behind the others (or not stacked).</summary>
    public static World Adding(World world, WindowInfo window, bool stacked = true) =>
        world with { Windows = [.. world.Windows, window], Stack = stacked ? [.. world.Stack, window.Id] : world.Stack };

    public static ManageHints Hints(string appId = "foot", string title = "") =>
        new() { AppId = appId, Title = title, Requested = WindowState.Normal };

    public static Command Raise(uint n) => new Command.Raise(Id(n));

    public static Command Lower(uint n) => new Command.Lower(Id(n));

    public static Command Focus(uint n) => new Command.Focus(Id(n));

    public static Command Minimized(uint n, bool minimized) => new Command.SetMinimized(Id(n), minimized);

    public static Command Visible(uint n, bool visible) => new Command.SetVisible(Id(n), visible);

    public static Command State(uint n, WindowState state) => new Command.SetState(Id(n), state);

    public static Command Place(uint n, Rect rect) => new Command.Place(Id(n), rect);
}
