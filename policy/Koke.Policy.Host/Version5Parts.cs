// SPDX-License-Identifier: GPL-3.0-or-later
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>
/// What version 5 of the contract adds to the commands of versions 3 and 4 (m8-stage5-freeze
/// 1.1–1.3, 2): in a UI tree (a decoration's, a patch's, a cursor's) a style's text shadows (present
/// and empty too), a TEXT_SHADOWS animation, a TEXT_SHADOW_MIX or ANGLE binding, and a binding
/// with a chase, a spin back or milliseconds per degree (not 0: NaN too; judgment-log 132.2); a
/// window app icon; a decoration's <c>Captured</c> or <c>HasIcon</c> atom in its space or rebuild inputs; a
/// cursor's live; an overview mode's drop inputs and sends (an input's, the drag's release's). A
/// command that holds one is of version 5, as koke-policy's <c>Command::version</c> reads it;
/// without them it is of what its other parts are.
/// </summary>
static class Version5Parts
{
    static readonly Google.Protobuf.ByteString NeverPresent = Google.Protobuf.ByteString.CopyFrom(new byte[32]);

    /// <summary>Whether <paramref name="command"/> holds a part of version 5.</summary>
    public static bool In(W.Command command) => command.KindCase switch
    {
        W.Command.KindOneofCase.UiDeclare => In(command.UiDeclare.Decoration?.Root) || HoldsStage5Atom(command.UiDeclare.Decoration),
        W.Command.KindOneofCase.UiPatch => command.UiPatch.Ops.Any(In),
        // A cursor forgotten (no look) reads no live, as kokeWM reads it.
        W.Command.KindOneofCase.DeclareCursor => command.DeclareCursor.Look is { } look
            && (command.DeclareCursor.Live is not null || In(look.Tree)),
        W.Command.KindOneofCase.DeclareOverview => command.DeclareOverview.Body is { } body
            && (body.Inputs.Any(OfVersion5) || Sends(body.Drag?.OnRelease)),
        _ => false,
    };

    /// <summary>
    /// <paramref name="command"/> without its parts of version 5: a copy whose styles keep all
    /// but their text shadows, whose nodes keep their other animations and bindings (a binding
    /// with a part of version 5 goes whole), whose cursor is not live, and whose overview mode
    /// keeps its other inputs and its drag (whose release then does nothing). A window icon becomes
    /// an absent leaf with the same id and position, so later patches still address the same tree.
    /// A decoration with Captured or HasIcon stays of version 5: its masks and rebuild inputs depend
    /// on the ordered atoms. The command itself is left intact.
    /// </summary>
    public static W.Command Without(W.Command command)
    {
        var copy = command.Clone();
        switch (copy.KindCase)
        {
            case W.Command.KindOneofCase.UiDeclare when copy.UiDeclare.Decoration is { } decoration && !IsWindowIcon(decoration.Root):
                decoration.Root = Strip(decoration.Root, icons: true);
                break;
            case W.Command.KindOneofCase.UiPatch:
                foreach (var op in copy.UiPatch.Ops) Strip(op);
                break;
            case W.Command.KindOneofCase.DeclareCursor:
                copy.DeclareCursor.Live = null;
                Strip(copy.DeclareCursor.Look?.Tree, icons: false);
                break;
            case W.Command.KindOneofCase.DeclareOverview when copy.DeclareOverview.Body is { } body:
                Keep(body.Inputs, input => !OfVersion5(input));
                if (Sends(body.Drag?.OnRelease)) body.Drag!.OnRelease = null;
                break;
        }
        return copy;
    }

    static bool In(W.UiNode? node) =>
        node is not null
        && (IsWindowIcon(node) || Styles(node).Any(In) || node.Animations.Any(OfVersion5) || node.Bindings.Any(OfVersion5) || node.Children.Any(In));

    static bool In(W.UiStyle? style) => style?.TextShadows is not null;

    static bool IsWindowIcon(W.UiNode? node) => node?.Content?.KindCase == W.UiContent.KindOneofCase.WindowAppIcon;

    static bool HoldsStage5Atom(W.UiDecoration? decoration) =>
        decoration is not null && (HoldsStage5Atom(decoration.Space?.Atoms) || HoldsStage5Atom(decoration.RebuildOn?.Atoms));

    static bool HoldsStage5Atom(IEnumerable<W.UiAtom>? atoms) =>
        atoms?.Any(a => a.KindCase == W.UiAtom.KindOneofCase.State && a.State is W.UiStateAtom.Captured or W.UiStateAtom.HasIcon) == true;

    static bool In(W.UiOp op) => op.KindCase switch
    {
        W.UiOp.KindOneofCase.Replace => In(op.Replace),
        W.UiOp.KindOneofCase.UpdateNode => In(op.UpdateNode),
        W.UiOp.KindOneofCase.Insert => In(op.Insert.Node),
        W.UiOp.KindOneofCase.SetStyle => In(op.SetStyle.Style),
        _ => false,
    };

    static IEnumerable<W.UiStyle?> Styles(W.UiNode node) =>
        new[] { node.Style, node.Hover, node.Pressed }.Concat(node.Cases.Select(c => c.Style));

    static bool OfVersion5(W.UiPropertyAnimation animation) => animation.Property == W.UiProperty.TextShadows;

    static bool OfVersion5(W.UiBinding binding) =>
        binding.Target == W.UiBindTarget.TextShadowMix || binding.Component == W.UiInputComponent.Angle
        || binding.Chase is not null || binding.SpinBack is not null || binding.SpinBackMsPerDegree != 0;

    static bool OfVersion5(W.OverviewInput input) =>
        input.OnCase == W.OverviewInput.OnOneofCase.Drop || Sends(input.Action);

    static bool Sends(W.OverviewAction? action) => action?.KindCase == W.OverviewAction.KindOneofCase.SendWindow;

    // Strips the cloned subtree, replacing a window icon with an always absent leaf in decorations.
    static W.UiNode? Strip(W.UiNode? node, bool icons)
    {
        if (node is null) return null;
        if (icons && IsWindowIcon(node) && node is { Id.Value: > 0, Children.Count: 0 })
            return new W.UiNode
            {
                Id = node.Id,
                Content = new W.UiContent { Text = new W.UiText { Literal = "" } },
                Present = new W.UiMask { Bits = NeverPresent },
            };
        foreach (var style in Styles(node)) Strip(style);
        Keep(node.Animations, animation => !OfVersion5(animation));
        Keep(node.Bindings, binding => !OfVersion5(binding));
        for (int i = 0; i < node.Children.Count; i++)
            node.Children[i] = Strip(node.Children[i], icons)!;
        return node;
    }

    static void Strip(W.UiStyle? style)
    {
        if (style is not null) style.TextShadows = null;
    }

    static void Strip(W.UiOp op)
    {
        switch (op.KindCase)
        {
            case W.UiOp.KindOneofCase.Replace:
                op.Replace = Strip(op.Replace, icons: true);
                break;
            case W.UiOp.KindOneofCase.UpdateNode:
                op.UpdateNode = Strip(op.UpdateNode, icons: true);
                break;
            case W.UiOp.KindOneofCase.Insert:
                op.Insert.Node = Strip(op.Insert.Node, icons: true);
                break;
            case W.UiOp.KindOneofCase.SetStyle:
                Strip(op.SetStyle.Style);
                break;
        }
    }

    // Keeps the items of `items` that `kept` holds, in their order.
    static void Keep<T>(Google.Protobuf.Collections.RepeatedField<T> items, Func<T, bool> kept)
    {
        var left = items.Where(kept).ToList();
        items.Clear();
        items.Add(left);
    }
}
