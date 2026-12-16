// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>Worlds, windows and requests for the policy tests, and kokeWM's way of applying commands.</summary>
static class Worlds
{
    public static PolicyWindowId Id(uint index) => new() { Index = index, Generation = 0 };

    /// <summary>Window <paramref name="index"/> as the SDK names it (<see cref="Id"/> on the wire).</summary>
    public static Sdk.WindowId SdkId(uint index) => new(index, 0);

    public static Rect R(double x, double y, double w, double h) => new() { X = x, Y = y, Width = w, Height = h };

    public static HeadIdentity Head(string connector) => new() { Make = "Maker", Model = "27M2V", Connector = connector };

    /// <summary>Output <paramref name="n"/> at <paramref name="at"/>, whose usable part leaves out a 30 px panel at its top.</summary>
    public static OutputInfo Output(uint n, Rect at) => new()
    {
        Id = new PolicyOutputId { Value = n },
        Identity = Head($"DP-{n}"),
        Rect = at,
        Usable = R(at.X, at.Y + 30, at.Width, at.Height - 30),
        Scale = 1,
        Powered = true,
    };

    public static WindowInfo Window(uint n, Rect at) => new()
    {
        Id = Id(n),
        Rect = at,
        Output = new PolicyOutputId { Value = 0 },
        State = WindowState.Normal,
    };

    /// <summary>Two outputs side by side, the pointer on the first, no windows.</summary>
    public static World Desk() => new()
    {
        Serial = 1,
        Outputs = { Output(0, R(0, 0, 1920, 1080)), Output(1, R(1920, 0, 1280, 1024)) },
        KeyboardOwnerKind = OwnerKind.None,
#pragma warning disable CS0612 // version 1's world says where the pointer is
        Pointer = new Point { X = 10, Y = 10 },
#pragma warning restore CS0612
    };

    /// <summary><see cref="Desk"/> with windows <paramref name="ns"/> (front to back) cascaded on the first output, the front one focused.</summary>
    public static World DeskWith(params uint[] ns)
    {
        var world = Desk();
        for (int k = 0; k < ns.Length; k++)
        {
            world.Windows.Add(Window(ns[k], R(100 * k, 100 * k, 400, 300)));
            world.Stack.Add(Id(ns[k]));
        }
        if (ns.Length > 0) world.WindowFocus = Id(ns[0]);
        return world;
    }

    public static WindowInfo In(World world, uint n) => world.Windows.Single(w => w.Id.Equals(Id(n)));

    public static ManageHints Hints(string appId = "foot", string title = "") =>
        new() { AppId = appId, Title = title, Requested = WindowState.Normal };

    public static Request Manage(ManageHints hints, uint window = 99) =>
        new() { Seq = 1, BudgetMs = 100, Manage = new Manage { Id = Id(window), Hints = hints } };

    public static Request Binding(uint callback) =>
        new() { Seq = 3, BudgetMs = 50, Binding = new Binding { Callback = new CallbackId { Value = callback } } };

    public static Request Activate(bool fromFocused) => new()
    {
        Seq = 2,
        BudgetMs = 100,
        Activate = new Activate { Id = Id(1), Token = new ActivationToken { FromFocused = fromFocused } },
    };

    /// <summary>Applies <paramref name="commands"/> to <paramref name="world"/> as kokeWM would.</summary>
    public static void Apply(World world, IEnumerable<Command> commands)
    {
        foreach (var command in commands)
        {
            switch (command.KindCase)
            {
                // The stack as Changes keeps it, which ChangesTests holds to kokeWM's rule.
                case Command.KindOneofCase.Raise:
                    Restack(world, new Sdk.Changes(WireMapping.ToSdk(world)).Raise(WireMapping.ToSdk(command.Raise)).World);
                    break;
                case Command.KindOneofCase.Lower:
                    Restack(world, new Sdk.Changes(WireMapping.ToSdk(world)).Lower(WireMapping.ToSdk(command.Lower)).World);
                    break;
                case Command.KindOneofCase.Focus:
                    world.WindowFocus = command.Focus;
                    break;
                case Command.KindOneofCase.SetMinimized:
                    world.Windows.Single(w => w.Id.Equals(command.SetMinimized.Id)).Minimized = command.SetMinimized.Minimized;
                    if (command.SetMinimized.Minimized) StepAside(world, command.SetMinimized.Id);
                    break;
                case Command.KindOneofCase.SetVisible:
                    world.Windows.Single(w => w.Id.Equals(command.SetVisible.Id)).HiddenByPolicy = !command.SetVisible.Visible;
                    if (!command.SetVisible.Visible) StepAside(world, command.SetVisible.Id);
                    break;
                // The output and the home as Changes keeps them, which ChangesTests holds to
                // kokeWM's rule.
                case Command.KindOneofCase.Place:
                    var (id, rect) = (WireMapping.ToSdk(command.Place.Id), command.Place.Rect);
                    var homed = new Sdk.Changes(WireMapping.ToSdk(world)).Place(id, new Sdk.Rect(rect.X, rect.Y, rect.Width, rect.Height))
                        .World.Windows.Single(w => w.Id == id).Home is not null;
                    var placed = world.Windows.Single(w => w.Id.Equals(command.Place.Id));
                    placed.Rect = rect;
                    placed.Output = OutputOf(world, rect);
                    if (!homed) placed.Home = null;
                    break;
                case Command.KindOneofCase.SetState:
                    world.Windows.Single(w => w.Id.Equals(command.SetState.Id)).State = command.SetState.State;
                    break;
                case Command.KindOneofCase.SetTag:
                    world.Windows.Single(w => w.Id.Equals(command.SetTag.Id)).Tag = command.SetTag.Tag;
                    break;
                default:
                    throw new InvalidOperationException($"not a command the tests apply: {command}");
            }
        }
    }

    /// <summary>The output a window at <paramref name="rect"/> is on, as kokeWM tells: the one it overlaps most (the last of equals).</summary>
    public static PolicyOutputId? OutputOf(World world, Rect rect)
    {
        PolicyOutputId? on = null;
        double most = 0;
        foreach (var output in world.Outputs)
        {
            var o = output.Rect;
            double across = Math.Min(rect.X + rect.Width, o.X + o.Width) - Math.Max(rect.X, o.X);
            double down = Math.Min(rect.Y + rect.Height, o.Y + o.Height) - Math.Max(rect.Y, o.Y);
            double area = Math.Max(across, 0) * Math.Max(down, 0);
            if (area > 0 && area >= most)
            {
                most = area;
                on = output.Id.Clone();
            }
        }
        return on;
    }

    static void Restack(World world, Sdk.World changed)
    {
        world.Stack.Clear();
        world.Stack.Add(changed.Stack.Select(WireMapping.ToWire));
    }

    // kokeWM moves the focus off a window that is not shown (to the most recent other one; the
    // tests' worlds have no such history).
    static void StepAside(World world, PolicyWindowId id)
    {
        if (id.Equals(world.WindowFocus)) world.WindowFocus = null;
    }

    public static Command Raise(uint n) => new() { Raise = Id(n) };

    public static Command Focus(uint n) => new() { Focus = Id(n) };

    public static Command Minimized(uint n, bool minimized) =>
        new() { SetMinimized = new SetMinimized { Id = Id(n), Minimized = minimized } };

    public static Command Visible(uint n, bool visible) => new() { SetVisible = new SetVisible { Id = Id(n), Visible = visible } };

    public static Command State(uint n, WindowState state) => new() { SetState = new SetState { Id = Id(n), State = state } };

    public static Command Place(uint n, Rect rect) => new() { Place = new Place { Id = Id(n), Rect = rect } };

    public static Command Tag(uint n, string tag) => new() { SetTag = new SetTag { Id = Id(n), Tag = tag } };

    /// <summary><paramref name="commands"/> but the tags (which <see cref="WorkspaceTests"/> looks at).</summary>
    public static List<Command> Untagged(IEnumerable<Command> commands) =>
        [.. commands.Where(c => c.KindCase != Command.KindOneofCase.SetTag)];
}
