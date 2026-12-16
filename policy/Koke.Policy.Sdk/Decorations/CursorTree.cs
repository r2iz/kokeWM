// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// A cursor's tree as kokeWM takes one (the contract's <c>CursorLook.tree</c>; koke-policy's
/// <c>ui::check::cursor_tree</c>): the decorations' nodes resolved once and without a window (no
/// state, title, app id or bindable to read: it is declared once), at most 64 nodes, and nothing a
/// cursor has no use of (a role, resize edges, a client area, a backdrop, a window's text or app icon). A
/// live cursor's tree (stage 5; m8-stage5-freeze 1.4) has no hover style, no hover or focus
/// track, no binding of a window's drag or resize nor of the pointer's X, Y or LENGTH, and no
/// pressed style that changes its root's width or height (kokeWM draws such a tree in its rest
/// box; J-8452); the angle drives a live tree's rotation alone, through maps of slope 1 or -1,
/// and no other tree reads it. In any tree a binding's chase and spin back (stage 5 amended) are
/// an angle's alone, a spin back not of the pointer's angle, and milliseconds per degree come with
/// a spin back alone: checked after the rules of the tree's kind, as kokeWM checks them (their
/// numbers, which kokeWM checks last, the SDK does not read). Refused in kokeWM's words.
/// </summary>
static class CursorTree
{
    /// <summary>The most nodes kokeWM takes in a cursor's tree.</summary>
    public const int MaxNodes = 64;

    const string WindowAppIcon = "window's app icon";

    /// <summary>The tree <paramref name="root"/> declares as a cursor's at rest or a live one's (<paramref name="live"/>), and the images it shows.</summary>
    /// <exception cref="DecorationException">kokeWM does not take it as a cursor's of that kind: the message says why.</exception>
    public static (UiNode Root, IReadOnlyList<UiImage> Images) Compile(Node root, bool live)
    {
        var (tree, images) = Resolve(root);
        Check(tree, live);
        return (tree, images);
    }

    /// <summary>Refuses what kokeWM refuses of <paramref name="root"/> as a cursor's tree at rest or a live one's (<paramref name="live"/>).</summary>
    /// <exception cref="DecorationException">kokeWM does not take it as a cursor's of that kind: the message says why.</exception>
    public static void Check(UiNode root, bool live)
    {
        foreach (var node in Nodes(root))
        {
            if (Refusal(node, live) is { } why) throw new DecorationException(why);
        }
        if (live && root.Pressed is { } pressed && (Resizes(pressed.Width, root.Style?.Width) || Resizes(pressed.Height, root.Style?.Height)))
            throw new DecorationException("a live cursor's tree with a pressed style that changes the root's width or height");
    }

    // What kokeWM refuses of `node` in a tree at rest or a live one (koke-policy's walk, in its
    // order: the hover style, the tracks, each binding by the angle's rules, a live tree's, then
    // its chase's and spin back's); null: nothing.
    static string? Refusal(UiNode node, bool live)
    {
        if (node.Content is UiContent.WindowAppIcon) return $"a cursor's tree has no {WindowAppIcon}";
        if (live && node.Hover is not null) return "a live cursor's tree with a hover style";
        if (live && node.Motion?.Tracks.Any(t => t.Trigger is UiTrigger.HoverEnter or UiTrigger.HoverLeave or UiTrigger.FocusGain or UiTrigger.FocusLoss) == true)
            return "a live cursor's tree with a hover or focus track";
        foreach (var binding in node.Bindings)
        {
            if (binding.Component == UiInputComponent.Angle)
            {
                if (!live) return AngleOutside;
                if (binding.Target != UiBindTarget.Rotation) return "an angle that drives another target than the rotation";
                if (!binding.Stages.All(OfSlopeOne)) return "an angle through a stage other than a map of slope 1 or -1";
            }
            if (live && binding.Source is UiInteraction.WindowDrag or UiInteraction.WindowResize)
                return "a live cursor's tree with a binding of a window's drag or resize";
            if (live && binding.Source == UiInteraction.Pointer && binding.Component is UiInputComponent.X or UiInputComponent.Y or UiInputComponent.Length)
                return "a live cursor's tree with a binding of the pointer's X, Y or LENGTH";
            if ((binding.Chase is not null || binding.SpinBack is not null) && binding.Component != UiInputComponent.Angle) return TurningOffTheAngle;
            if (binding.SpinBack is not null && binding.Source == UiInteraction.Pointer) return SpinBackOfThePointer;
            if (binding.SpinBack is null && binding.SpinBackMillisecondsPerDegree != 0) return DegreesWithoutSpinBack;
        }
        return null;
    }

    /// <summary>Why kokeWM refuses an angle anywhere but in a live cursor's tree (an effect's binding too).</summary>
    public const string AngleOutside = "an angle outside a live cursor's tree";

    /// <summary>Why kokeWM refuses a chase or a spin back of any value but an angle.</summary>
    public const string TurningOffTheAngle = "a binding with a chase or a spin back but no angle";

    /// <summary>Why kokeWM refuses a spin back of the pointer's angle (whose source never ends in a live cursor's tree).</summary>
    public const string SpinBackOfThePointer = "a binding with a spin back of the pointer's angle";

    /// <summary>Why kokeWM refuses milliseconds per degree without a spin back.</summary>
    public const string DegreesWithoutSpinBack = "a binding with milliseconds per degree but no spin back";

    // Whether `stage` is a map of slope 1 or -1, exactly as kokeWM reads it (in double).
    static bool OfSlopeOne(UiStage stage) =>
        stage is UiStage.Map map && Math.Abs((double)map.Out1 - map.Out0) == Math.Abs((double)map.In1 - map.In0);

    // Whether a pressed style's size `pressed` changes the rest style's `rest`.
    static bool Resizes(UiLength? pressed, UiLength? rest) => pressed is not null && pressed != rest;

    /// <summary>The tree <paramref name="root"/> declares, and the images it shows, by the rules of every cursor's tree (at rest and live).</summary>
    /// <exception cref="DecorationException">kokeWM does not take it as a cursor's: the message says why.</exception>
    public static (UiNode Root, IReadOnlyList<UiImage> Images) Resolve(Node root)
    {
        ArgumentNullException.ThrowIfNull(root);
        var evaluation = new Evaluation(
            atom => throw new DecorationException($"a cursor's tree reads no window's state (it has no window), not {Evaluation.Describe(atom)}"),
            "", "", insets: false, stage5: true);
        var built = evaluation.Run(() => Resolver.Tree(root, "Cursor", new DecorationState(evaluation), evaluation));
        if (evaluation.ReadTitle || evaluation.ReadAppId)
            throw new DecorationException("a cursor's tree reads no window's title or app id (it has no window)");
        if (evaluation.Bindables.Count > 0)
            throw new DecorationException("a cursor's tree reads no bindable (it is declared once)");
        var merger = new Merger(1, null);
        var tree = merger.Root([built]) ?? throw new InvalidOperationException("one run's tree has one root");
        if (merger.Nodes > MaxNodes) throw new DecorationException($"a cursor's tree has at most {MaxNodes} nodes, not {merger.Nodes}");
        if (merger.SumOver() is { } over) throw new DecorationException($"a cursor's tree holds more than {over}");
        foreach (var node in Nodes(tree))
        {
            if (Unused(node) is { } what) throw new DecorationException($"a cursor's tree has no {what}");
        }
        return (tree, [.. evaluation.Images.Values]);
    }

    /// <summary>
    /// Whether kokeWM draws anything of <paramref name="root"/> as a cursor's look: it draws a
    /// tree's solid and image fills, its borders and its images, not its texts, icons, shadows
    /// or gradients. A fill counts whatever its color (a transparent fill is the policy's choice);
    /// a border, as koke-ui's scene draws one, only with a width and a color that is not
    /// transparent (without a color it is transparent).
    /// </summary>
    public static bool Draws(UiNode root) => Nodes(root).Any(node =>
        node.Content is UiContent.Image
        || node.Style is { Fill: UiFill.Solid or UiFill.Image }
        || node.Style is { BorderWidth: > 0, BorderColor.Rgba: var rgba } && (rgba & 0xFF) != 0);

    static IEnumerable<UiNode> Nodes(UiNode node) => [node, .. node.Children.SelectMany(Nodes)];

    // What `node` has that kokeWM refuses in a cursor's tree, or (a window's text) that it would
    // draw nothing of; null: none.
    static string? Unused(UiNode node) => node switch
    {
        { Role: UiRole.Custom } => "click callback or Custom role",
        { Role: not null } => $"role ({node.Role})",
        { Edges: not null } => "resize edges",
        { Content: UiContent.ClientArea } => "client area",
        { Content: UiContent.Text { Value: UiText.WindowTitle or UiText.WindowAppId } } => "window's title or app id",
        { Content: UiContent.WindowAppIcon } => WindowAppIcon,
        _ when node.Style?.Backdrop is not null || node.Hover?.Backdrop is not null || node.Pressed?.Backdrop is not null => "backdrop",
        _ => null,
    };
}
