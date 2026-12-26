// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// A tree of the decorations' nodes that belongs to no window (a cursor's, an overlay's): resolved
/// once, with no state, title, app id or bindable to read.
/// </summary>
static class WindowlessTree
{
    /// <summary>
    /// The tree <paramref name="root"/> declares, its ids by the root's <paramref name="name"/>, and
    /// the images it shows; <paramref name="whose"/> names it in what a refusal says.
    /// </summary>
    /// <exception cref="DecorationException">It reads what it has not, or is past <paramref name="maxNodes"/> or a slot's sums.</exception>
    public static (UiNode Root, IReadOnlyList<UiImage> Images) Resolve(Node root, string name, string whose, int maxNodes)
    {
        ArgumentNullException.ThrowIfNull(root);
        var evaluation = new Evaluation(
            atom => throw new DecorationException($"{whose} reads no window's state (it has no window), not {Evaluation.Describe(atom)}"),
            "", "", insets: false, stage5: true);
        var built = evaluation.Run(() => Resolver.Tree(root, name, new DecorationState(evaluation), evaluation));
        if (evaluation.ReadTitle || evaluation.ReadAppId)
            throw new DecorationException($"{whose} reads no window's title or app id (it has no window)");
        if (evaluation.Bindables.Count > 0)
            throw new DecorationException($"{whose} reads no bindable (it is declared once)");
        var merger = new Merger(1, null);
        var tree = merger.Root([built]) ?? throw new InvalidOperationException("one run's tree has one root");
        if (merger.Nodes > maxNodes) throw new DecorationException($"{whose} has at most {maxNodes} nodes, not {merger.Nodes}");
        if (merger.SumOver() is { } over) throw new DecorationException($"{whose} holds more than {over}");
        return (tree, [.. evaluation.Images.Values]);
    }

    /// <summary><paramref name="node"/> and every node under it.</summary>
    public static IEnumerable<UiNode> Nodes(UiNode node) => [node, .. node.Children.SelectMany(Nodes)];
}
