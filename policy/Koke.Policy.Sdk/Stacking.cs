// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// kokeWM's stacking rule (its wm::Stack), which <see cref="Changes"/> follows: a dialog is always
/// right in front of its parent. Each window's family (the window, its dialogs, theirs, and so on)
/// is together in the stack, the window at its back; a parent counts only while it is in the stack
/// too, and parents that come back round (a window its own parent's parent, say) count as none.
/// Raising a window brings its whole family to the front, the window's own family in front of its
/// siblings'; lowering one takes its own family to the back, or, for a dialog, behind its siblings
/// right in front of its parent.
/// </summary>
static class Stacking
{
    /// <summary>The stack of <paramref name="world"/> once window <paramref name="id"/> is raised.</summary>
    public static List<WindowId> Raise(World world, WindowId id)
    {
        var order = world.Stack.Where(w => w != id).Prepend(id).ToList();
        return Regroup(order, Parents(world));
    }

    /// <summary>The stack of <paramref name="world"/> once window <paramref name="id"/> is lowered.</summary>
    public static List<WindowId> Lower(World world, WindowId id)
    {
        var parents = Parents(world);
        bool Own(WindowId w) => Line(w, parents).Any(a => a == id);
        var order = world.Stack.Where(w => !Own(w)).Concat(world.Stack.Where(Own)).ToList();
        return Regroup(order, parents);
    }

    // Each stacked window's parent, where it counts (see the class summary).
    static Dictionary<WindowId, WindowId> Parents(World world)
    {
        var stacked = world.Stack.ToHashSet();
        WindowId? Up(WindowId w) =>
            world.Window(w)?.Parent is { } p && stacked.Contains(p) ? p : null;
        bool ComesBack(WindowId w)
        {
            var a = Up(w);
            for (int n = 0; a is { } at && n < stacked.Count; n++, a = Up(at))
                if (at == w) return true;
            return false;
        }
        var parents = new Dictionary<WindowId, WindowId>();
        foreach (var w in world.Stack)
            if (Up(w) is { } p && !ComesBack(w)) parents[w] = p;
        return parents;
    }

    // `w`, its parent, its parent's parent, and so on.
    static IEnumerable<WindowId> Line(WindowId w, Dictionary<WindowId, WindowId> parents)
    {
        for (WindowId? a = w; a is { } at; a = parents.TryGetValue(at, out var up) ? up : null) yield return at;
    }

    // Each family goes where its front-most member is, and so does each dialog's own family among
    // its siblings': sorted by the fronts of the families from the outermost one to the window's
    // own, then one past every front, so that a family comes before the window at its back.
    static List<WindowId> Regroup(List<WindowId> order, Dictionary<WindowId, WindowId> parents)
    {
        var front = new Dictionary<WindowId, int>();
        for (int at = 0; at < order.Count; at++)
            foreach (var a in Line(order[at], parents)) front.TryAdd(a, at);
        return order
            .OrderBy(w => Line(w, parents).Select(a => front[a]).Reverse().Append(int.MaxValue).ToList(), Lexicographic.Instance)
            .ToList();
    }

    sealed class Lexicographic : IComparer<List<int>>
    {
        public static readonly Lexicographic Instance = new();

        public int Compare(List<int>? x, List<int>? y)
        {
            for (int k = 0; k < Math.Min(x!.Count, y!.Count); k++)
                if (x[k] != y[k]) return x[k].CompareTo(y[k]);
            return x.Count.CompareTo(y.Count);
        }
    }
}
