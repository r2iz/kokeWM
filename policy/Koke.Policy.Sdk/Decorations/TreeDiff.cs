// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// The least change of one tree into another by node id (ADR-031 decisions 8, 44; m6-plan 4.3a's
/// patch rows): a style, a text or tracks changed alone are their own op; any other field of a
/// node changed is its <see cref="UiOp.UpdateNode"/> (all but its children); the children are
/// kept in the longest order the two share, the others removed and inserted; a node that becomes
/// a box or stops being one is replaced. The ops that take nodes away (the removes, and the
/// replaces by smaller subtrees) go first, so that kokeWM, which checks the tree's nodes after
/// each op, never holds more than the larger of the two trees. Past a patch's ops (with the ops
/// the caller adds) the root is replaced whole. No patch makes a root of another id (kokeWM's
/// <see cref="UiOp.Replace"/> names the node it replaces).
/// </summary>
static class TreeDiff
{
    /// <summary>The ops of a patch.</summary>
    public const int MaxOps = 1024;

    /// <summary>
    /// The ops that make <paramref name="before"/> <paramref name="after"/> (none when they are the
    /// same), leaving room for <paramref name="added"/> ops the caller adds; null when their roots'
    /// ids differ, which only a declaration changes.
    /// </summary>
    public static List<UiOp>? Ops(UiNode before, UiNode after, int added = 0)
    {
        if (before.Id != after.Id) return null;
        var ops = new Patch();
        Node(before, after, ops);
        return ops.Count + added > MaxOps ? [new UiOp.Replace(after)] : [.. ops.Taking, .. ops.Rest];
    }

    // A patch's ops on the way: those that take nodes away, and the others, each in the order of
    // the walk.
    sealed class Patch
    {
        public List<UiOp> Taking { get; } = [];

        public List<UiOp> Rest { get; } = [];

        public int Count => Taking.Count + Rest.Count;

        public void Add(UiOp op) => Rest.Add(op);

        public void Remove(UiNodeId id) => Taking.Add(new UiOp.Remove(id));

        public void Replace(UiNode before, UiNode after) =>
            (Size(after) < Size(before) ? Taking : Rest).Add(new UiOp.Replace(after));

        static int Size(UiNode node) => 1 + node.Children.Sum(Size);
    }

    static void Node(UiNode before, UiNode after, Patch ops)
    {
        if ((before.Content is UiContent.Box) != (after.Content is UiContent.Box))
        {
            ops.Replace(before, after);
            return;
        }
        var bare = before with { Children = [] };
        var target = after with { Children = [] };
        if (bare != target)
        {
            var rest = bare with { Style = target.Style, Hover = target.Hover, Pressed = target.Pressed, Motion = target.Motion, Content = Text(bare, target) };
            if (rest != target)
            {
                ops.Add(new UiOp.UpdateNode(target));
            }
            else
            {
                if (bare.Style != target.Style) ops.Add(new UiOp.SetStyle(after.Id, UiStyleState.Base, target.Style));
                if (bare.Hover != target.Hover) ops.Add(new UiOp.SetStyle(after.Id, UiStyleState.Hover, target.Hover));
                if (bare.Pressed != target.Pressed) ops.Add(new UiOp.SetStyle(after.Id, UiStyleState.Pressed, target.Pressed));
                if (bare.Content != target.Content) ops.Add(new UiOp.SetText(after.Id, ((UiContent.Text)target.Content).Value));
                if (bare.Motion != target.Motion) ops.Add(new UiOp.SetMotion(after.Id, target.Motion));
            }
        }
        Children(before, after, ops);
    }

    // The content `before` gets by a SetText: the target's when both are texts.
    static UiContent Text(UiNode before, UiNode after) =>
        before.Content is UiContent.Text && after.Content is UiContent.Text ? after.Content : before.Content;

    static void Children(UiNode before, UiNode after, Patch ops)
    {
        var old = before.Children.Select(c => c.Id).ToList();
        var now = after.Children.Select(c => c.Id).ToList();
        var kept = Common(old, now);
        foreach (var child in before.Children)
        {
            if (!kept.Contains(child.Id)) ops.Remove(child.Id);
        }
        var oldOf = before.Children.ToDictionary(c => c.Id);
        for (int i = 0; i < after.Children.Count; i++)
        {
            var child = after.Children[i];
            if (kept.Contains(child.Id)) Node(oldOf[child.Id], child, ops);
            else ops.Add(new UiOp.Insert(after.Id, (uint)i, child));
        }
    }

    // The ids of the longest sequence the two lists share in order.
    static HashSet<UiNodeId> Common(List<UiNodeId> a, List<UiNodeId> b)
    {
        var length = new int[a.Count + 1, b.Count + 1];
        for (int i = a.Count - 1; i >= 0; i--)
        {
            for (int j = b.Count - 1; j >= 0; j--)
                length[i, j] = a[i] == b[j] ? length[i + 1, j + 1] + 1 : Math.Max(length[i + 1, j], length[i, j + 1]);
        }
        var common = new HashSet<UiNodeId>();
        for (int i = 0, j = 0; i < a.Count && j < b.Count;)
        {
            if (a[i] == b[j])
            {
                common.Add(a[i]);
                i++;
                j++;
            }
            else if (length[i + 1, j] >= length[i, j + 1])
            {
                i++;
            }
            else
            {
                j++;
            }
        }
        return common;
    }
}
