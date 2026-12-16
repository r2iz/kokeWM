// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;

namespace Koke.Policy.Tests;

/// <summary>
/// What the decorations send stays within what kokeWM takes (m6-plan 4.3, 4.3a; koke-policy's
/// <c>ui::check</c> and <c>ui::patch</c>; CP-M6-2's second run, E4-02, E4-04, E4-05, E4-08): the
/// rebuild's atoms within their cap, a patch's nodes within the slot's at every operation and
/// its operations within a patch's with the insets', and no two nodes of one tree with one id.
/// </summary>
public class DecorationContractTests
{
    // Captured and HasIcon read false below stage 5, so the tests' trees depend on the other 13.
    static readonly UiStateAtom[] Atoms = Enum.GetValues<UiStateAtom>();

    static bool Read(DecorationState s, UiStateAtom atom) => atom switch
    {
        UiStateAtom.Hovered => s.Hovered,
        UiStateAtom.Pressed => s.Pressed,
        UiStateAtom.Focused => s.Focused,
        UiStateAtom.Maximized => s.Maximized,
        UiStateAtom.Fullscreen => s.Fullscreen,
        UiStateAtom.SnappedLeft => s.SnappedLeft,
        UiStateAtom.SnappedRight => s.SnappedRight,
        UiStateAtom.SnappedTop => s.SnappedTop,
        UiStateAtom.SnappedBottom => s.SnappedBottom,
        UiStateAtom.Moving => s.Moving,
        UiStateAtom.Resizing => s.Resizing,
        UiStateAtom.Urgent => s.Urgent,
        UiStateAtom.Xwayland => s.Xwayland,
        UiStateAtom.Captured => s.Captured,
        UiStateAtom.HasIcon => s.HasIcon,
        _ => throw new ArgumentOutOfRangeException(nameof(atom)),
    };

    [Fact]
    public void ThereAreFifteenStateAtoms() => Assert.Equal(15, Atoms.Length);

    [Fact]
    public void AnAtomPastTheRebuildsEightIsRefusedNotDeclared()
    {
        // Every combination's text is its own node of some 4000 bytes: the slot's 64 KiB of text
        // keep 4 atoms in the space, so that 9 would be rebuilt (kokeWM takes 8).
        var heavy = new Lambda(s =>
        {
            int bits = 0;
            for (int i = 0; i < Atoms.Length; i++) bits |= Read(s, Atoms[i]) ? 1 << i : 0;
            return new Column { Children = [new Text($"{bits} {new string('x', 4000)}") { Key = "label" }, new ClientArea()] };
        });
        var e = Assert.Throws<DecorationException>(() => Declared(heavy));
        Assert.Contains("8", e.Message);
        Assert.Contains("rebuil", e.Message);
    }

    [Fact]
    public void ThirteenStatesRebuildFiveOfThem()
    {
        var decoration = Declared(new Lambda(s =>
        {
            int set = Atoms.Count(atom => Read(s, atom));
            return new Column { Children = [new Text($"{set}") { Key = "label" }, new ClientArea()] };
        }));
        Assert.Equal(8, decoration.Space!.Atoms.Count);
        Assert.Equal(5, decoration.RebuildOn!.Atoms.Count);
    }

    // kokeWM's patch (koke-policy's ui::patch::apply): the operations in order, the tree's nodes
    // checked after each against the slot's cap.
    internal static UiNode Applied(UiNode root, IReadOnlyList<UiOp> ops, int cap = 4096)
    {
        Assert.True(ops.Count <= TreeDiff.MaxOps, $"{ops.Count} operations");
        foreach (var op in ops)
        {
            root = op switch
            {
                UiOp.Replace r => Map(root, r.Node.Id, _ => r.Node),
                UiOp.Insert i => Map(root, i.Parent, p => p with
                {
                    Children = [.. p.Children.Take((int)Math.Min(i.Index, (uint)p.Children.Count)), i.Node, .. p.Children.Skip((int)Math.Min(i.Index, (uint)p.Children.Count))],
                }),
                UiOp.Remove r => Assert.IsType<UiNode>(Without(root, r.Id)),
                UiOp.SetText t => Map(root, t.Id, n => n with { Content = new UiContent.Text(t.Text) }),
                UiOp.SetStyle { State: UiStyleState.Base } s => Map(root, s.Id, n => n with { Style = s.Style }),
                UiOp.UpdateNode u => Map(root, u.Node.Id, n => u.Node with { Children = n.Children }),
                UiOp.SetMotion m => Map(root, m.Id, n => n with { Motion = m.Motion }),
                UiOp.SetInsets => root,
                _ => throw new NotSupportedException($"{op}"),
            };
            int nodes = Nodes(root).Count();
            Assert.True(nodes <= cap, $"{nodes} nodes after {op.GetType().Name}");
        }
        return root;
    }

    // The tree with the first node of `id` (depth first) as `change` makes it.
    static UiNode Map(UiNode node, UiNodeId id, Func<UiNode, UiNode> change)
    {
        if (node.Id == id) return change(node);
        for (int i = 0; i < node.Children.Count; i++)
        {
            var child = Map(node.Children[i], id, change);
            if (!ReferenceEquals(child, node.Children[i])) return node with { Children = [.. node.Children.Take(i), child, .. node.Children.Skip(i + 1)] };
        }
        return node;
    }

    static UiNode? Without(UiNode node, UiNodeId id)
    {
        if (node.Id == id) return null;
        for (int i = 0; i < node.Children.Count; i++)
        {
            var child = Without(node.Children[i], id);
            if (!ReferenceEquals(child, node.Children[i]))
                return node with { Children = [.. node.Children.Take(i), .. child is null ? Array.Empty<UiNode>() : [child], .. node.Children.Skip(i + 1)] };
        }
        return node;
    }

    sealed class Mover : DecorationComponent
    {
        public Bindable<bool> Across { get; } = new(false);

        static Node[] Big() => [new Column { Key = "big", Children = [.. Enumerable.Range(0, 2999).Select(i => new Box { Key = $"n{i}" })] }];

        protected override Node Build(DecorationState state) => new Column
        {
            Children =
            [
                new Column { Key = "b", Children = Across.Value ? Big() : [] },
                new Column { Key = "a", Children = Across.Value ? [] : Big() },
                new ClientArea { Key = "client" },
            ],
        };
    }

    [Fact]
    public void ABigSubtreeMovedToAnEarlierParentStaysWithinTheSlotsNodesAtEveryOperation()
    {
        var mover = new Mover();
        var set = Set(Stage3(), mover);
        var declared = Declare(set.Open(World()));
        Assert.Equal(3004, Nodes(declared.Decoration!.Root).Count());
        mover.Across.Value = true;
        var patch = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set)));
        var across = new Mover();
        across.Across.Value = true;
        Assert.Equal(Declared(across).Root, Applied(declared.Decoration.Root, patch.Ops));
    }

    // A tree of ids drawn from `pool` (each once), its root `root`: boxes and texts.
    static UiNode RandomTree(Random random, uint root, List<uint> pool, int depth)
    {
        int children = depth < 4 && random.Next(3) > 0 ? random.Next(0, 5) : -1;
        if (children < 0)
            return new UiNode { Id = new UiNodeId(root), Content = new UiContent.Text(new UiText.Literal(random.Next(2) == 0 ? "a" : "b")) };
        var kids = new List<UiNode>();
        for (int i = 0; i < children && pool.Count > 0; i++)
        {
            int at = random.Next(pool.Count);
            uint id = pool[at];
            pool.RemoveAt(at);
            kids.Add(RandomTree(random, id, pool, depth + 1));
        }
        return new UiNode { Id = new UiNodeId(root), Children = [.. kids] };
    }

    [Fact]
    public void AnyPatchMakesItsTreeWithinTheLargerTreesNodesAtEveryOperation()
    {
        var random = new Random(4047);
        for (int run = 0; run < 2000; run++)
        {
            UiNode Tree() => RandomTree(random, 1, [.. Enumerable.Range(2, 40).Select(i => (uint)i)], 1) is { Content: UiContent.Box } box
                ? box
                : new UiNode { Id = new UiNodeId(1) };
            var (before, after) = (Tree(), Tree());
            var ops = TreeDiff.Ops(before, after)!;
            Assert.Equal(after, Applied(before, ops, Math.Max(Nodes(before).Count(), Nodes(after).Count())));
        }
    }

    sealed class Many(int texts) : DecorationComponent
    {
        public Bindable<bool> Flip { get; } = new(false);

        protected override Insets Insets(DecorationState state) => Flip.Value ? new Insets(top: 4) : new Insets(top: 2);

        protected override Node Build(DecorationState state) => new Column
        {
            Children = [.. Enumerable.Range(0, texts).Select(i => new Text(Flip.Value ? "b" : "a") { Key = $"t{i}" }), new ClientArea { Key = "client" }],
        };
    }

    [Theory]
    [InlineData(1023, false)]
    [InlineData(1024, true)]
    public void TheInsetsChangeCountsInThePatchsOperations(int texts, bool replaced)
    {
        var many = new Many(texts);
        var set = Set(Stage3(), many);
        var declared = Declare(set.Open(World()));
        many.Flip.Value = true;
        var ops = Assert.IsType<Command.UiPatch>(Assert.Single(Flush(set))).Ops;
        Assert.True(ops.Count <= TreeDiff.MaxOps, $"{ops.Count} operations");
        var flipped = new Many(texts);
        flipped.Flip.Value = true;
        var after = Declared(flipped);
        Assert.Equal(new UiOp.SetInsets(new UiInsets(4, 0, 0, 0), []), ops[^1]);
        if (replaced) Assert.Equal([new UiOp.Replace(after.Root), ops[^1]], ops);
        else Assert.Equal(texts + 1, ops.Count);
        Assert.Equal(after.Root, Applied(declared.Decoration!.Root, ops));
    }

    static void IdsDiffer(UiDecoration decoration)
    {
        var ids = Nodes(decoration.Root).Select(n => n.Id).ToList();
        Assert.Equal(ids.Count, ids.Distinct().Count());
    }

    [Fact]
    public void AKeyThatLooksLikeAVariantHasAnIdOfItsOwn() =>
        IdsDiffer(Declared(new Lambda(s => new Column
        {
            Children =
            [
                s.Focused ? new Icon(UiIcon.Close) { Key = "x" } : new Text("x") { Key = "x" },
                new Text("forged") { Key = "x~0" },
                new ClientArea(),
            ],
        })));

    [Fact]
    public void AKeyThatLooksLikeANestedPathHasAnIdOfItsOwn() =>
        IdsDiffer(Declared(new Lambda(_ => new Column
        {
            Children =
            [
                new Row { Key = "a", Children = [new Text("inner") { Key = "b" }] },
                new Text("forged") { Key = "a/k:b" },
                new ClientArea(),
            ],
        })));

    // CP-M6-3 G6-1: two keys whose segments joined by a newline spell one string ("a" then
    // "a\nk:a", or the other way round) are two orders of the row's children, and the row two
    // variants whose presence covers the combinations between them.
    [Fact]
    public void ChildrenWhoseKeysHoldANewlineInAnotherOrderAreAVariantOfTheirOwn()
    {
        var decoration = Declared(new Lambda(s => new Column
        {
            Children =
            [
                new Row
                {
                    Key = "row",
                    Children = s.Focused
                        ? [new Box { Key = "a" }, new Box { Key = "a\nk:a" }]
                        : [new Box { Key = "a\nk:a" }, new Box { Key = "a" }],
                },
                new ClientArea(),
            ],
        }));
        var rows = decoration.Root.Children.Where(n => n.Content is not UiContent.ClientArea).ToList();
        Assert.Equal(2, rows.Count);
        Assert.Equal([UiMask.Of(0), UiMask.Of(1)], rows.Select(r => r.Present).OrderBy(p => p == UiMask.Of(0) ? 0 : 1));
        IdsDiffer(decoration);
    }

    sealed class Part : Component
    {
        protected override Node Build(DecorationState state) => new Text("part") { Key = "b" };
    }

    [Fact]
    public void AComponentsPartAndAnElementsChildOfOnePathHaveIdsOfTheirOwn() =>
        IdsDiffer(Declared(new Lambda(s => new Column
        {
            Children =
            [
                s.Focused ? new Row { Key = "a", Children = [new Text("child") { Key = "b" }] } : new Part { Key = "a" },
                new ClientArea(),
            ],
        })));

    [Fact]
    public void AnOrdinaryKeysIdIsTheHashOfItsPath()
    {
        var decoration = Declared(new Lambda(_ => new Column { Children = [new Text("plain") { Key = "title-bar_1.x" }, new ClientArea()] }));
        Assert.Equal(Fnv1a("Lambda/Column#0/k:title-bar_1.x"), Text(decoration, "plain").Id.Value);
    }

    static uint Fnv1a(string path)
    {
        uint hash = 2166136261;
        foreach (byte b in System.Text.Encoding.UTF8.GetBytes(path))
        {
            hash ^= b;
            hash *= 16777619;
        }
        return hash == 0 ? 1 : hash;
    }
}
