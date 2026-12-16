// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Tests;

/// <summary>Helpers of the decorations' tests: a set of decorations on a session of stage 3, and the nodes of what it declares.</summary>
static class Decorated
{
    public static PolicyContext Stage3(UiSession? session = null) => new() { ProtocolVersion = 3, Log = TextWriter.Null, Ui = session ?? new UiSession() };

    public static WindowId Window1 { get; } = new(1, 1);

    public static World World(string title = "", string appId = "") => new()
    {
        Serial = 1,
        Windows = [new WindowInfo { Id = Window1, Title = title, AppId = appId, Rect = new Rect(0, 0, 200, 150) }],
    };

    /// <summary>
    /// A set with the plan's limits for <paramref name="context"/>'s session, timed on a clock that
    /// stands: no deadline passes on a loaded machine (J-7030). A test of the times passes its own.
    /// </summary>
    public static DecorationSet Set(PolicyContext context, params DecorationComponent[] decorations) =>
        new(context, decorations, PrecomputeLimits.Plan(context.Ui.NodeLimit) with { Clock = new StepClock() });

    public static DecorationSet Set(PolicyContext context, PrecomputeLimits limits, params DecorationComponent[] decorations) =>
        new(context, decorations, limits);

    /// <summary>The one declaration of <paramref name="commands"/>.</summary>
    public static Command.UiDeclare Declare(IReadOnlyList<Command> commands) => Assert.Single(commands.OfType<Command.UiDeclare>());

    /// <summary>What <paramref name="decoration"/> alone declares when a session opens.</summary>
    public static UiDecoration Declared(DecorationComponent decoration) =>
        Declare(Set(Stage3(), decoration).Open(World())).Decoration!;

    public static IEnumerable<UiNode> Nodes(UiNode root) => [root, .. root.Children.SelectMany(Nodes)];

    public static UiNode Only(UiDecoration decoration, Func<UiNode, bool> which) => Assert.Single(Nodes(decoration.Root), n => which(n));

    public static UiNode Content<T>(UiDecoration decoration) where T : UiContent => Only(decoration, n => n.Content is T);

    public static UiNode Text(UiDecoration decoration, string text) =>
        Only(decoration, n => n.Content is UiContent.Text { Value: UiText.Literal { Value: var t } } && t == text);

    public static UiAtom State(UiStateAtom atom) => new UiAtom.State(atom);

    /// <summary>The changes a handler makes of <paramref name="e"/>.</summary>
    public static IReadOnlyList<Command> Handle(DecorationSet set, Event e, World? world = null)
    {
        var changes = new Changes(world ?? World());
        set.Handle(changes, e);
        set.Flush(changes);
        return changes.Commands;
    }

    /// <summary>The patches of the bindables changed since.</summary>
    public static IReadOnlyList<Command> Flush(DecorationSet set, World? world = null)
    {
        var changes = new Changes(world ?? World());
        set.Flush(changes);
        return changes.Commands;
    }

    public static UiImage Image(byte shade, uint size = 2) =>
        new(size, size, 120, Enumerable.Repeat(shade, (int)(size * size * 4)).ToArray());
}

/// <summary>A decoration of a function of the state: the tests' way to write one.</summary>
class Lambda(Func<DecorationState, Node> build, Func<DecorationState, Insets>? insets = null, WindowMatch? match = null) : DecorationComponent(match)
{
    protected override Insets Insets(DecorationState state) => insets?.Invoke(state) ?? default;

    protected override Node Build(DecorationState state) => build(state);
}
