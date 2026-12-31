// SPDX-License-Identifier: GPL-3.0-or-later
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>
/// What a host sends kokeWM in a session of one version of the contract (ADR-022 decisions 2,
/// 16; m7-stage4-freeze 2, m8-stage5-freeze 2): only what that version has. A command of a
/// later version is dropped, and a later version's part of a command or an answer (a
/// transition, a group; a rule of version 4's triggers, a spec's user_effect, whose built-in
/// effect stands in, a shader fill; version 5's parts, <see cref="Version5Parts"/>; a new
/// window's tiled edges, version 6's) is left
/// out, and so is a later version's message of its own (an image of the UI, version 3); each
/// kind is warned of once, in the log (kokeWM would refuse it, or drop the whole message it is
/// in). Version 7 adds nothing a host sends, only what it hears (<see cref="Hears"/>); version 8
/// adds the overlays and the user's messages.
/// </summary>
sealed class TierGate(uint version, TextWriter log, string name)
{
    readonly HashSet<string> _warned = [];

    /// <summary>The version of the contract that has <paramref name="command"/>.</summary>
    public static uint VersionOf(W.Command command) => Version5Parts.In(command) ? 5u : command.KindCase switch
    {
        W.Command.KindOneofCase.ShowOverlay => 8u,
        W.Command.KindOneofCase.WarpCursor or W.Command.KindOneofCase.SetTiled => 6u,
        W.Command.KindOneofCase.Place => TransitionVersion(command.Place.Transition, 1u),
        W.Command.KindOneofCase.SetState => TransitionVersion(command.SetState.Transition, 1u),
        W.Command.KindOneofCase.SetMinimized => TransitionVersion(command.SetMinimized.Transition, 1u),
        W.Command.KindOneofCase.ActivateGroup => TransitionVersion(command.ActivateGroup.Transition, 2u),
        W.Command.KindOneofCase.SetAnimationRules =>
            command.SetAnimationRules.Rules.Select(RuleVersion).DefaultIfEmpty(2u).Max(),
        W.Command.KindOneofCase.DeclareSnapZones =>
            command.DeclareSnapZones.Zones.Select(z => TransitionVersion(z.Transition, 2u)).DefaultIfEmpty(2u).Max(),
        W.Command.KindOneofCase.ResetDeclarations
            or W.Command.KindOneofCase.DeclareGroups
            or W.Command.KindOneofCase.SetGroup => 2u,
        W.Command.KindOneofCase.UiDeclare => ShaderFilled(command.UiDeclare.Decoration?.Root) ? 4u : 3u,
        W.Command.KindOneofCase.UiPatch => command.UiPatch.Ops.Any(ShaderFilled) ? 4u : 3u,
        W.Command.KindOneofCase.DeclareCursor => ShaderFilled(command.DeclareCursor.Look?.Tree) ? 4u : 3u,
        W.Command.KindOneofCase.DeclareEffect
            or W.Command.KindOneofCase.DeclareSimulation
            or W.Command.KindOneofCase.SetSimulationRules
            or W.Command.KindOneofCase.DeclareOverview
            or W.Command.KindOneofCase.Overview => 4u,
        _ => 1u,
    };

    // Whether `node` or a node under it is filled by a shader (version 4's UiFill.shader_fill).
    static bool ShaderFilled(W.UiNode? node) =>
        node is not null
        && (ShaderFilled(node.Style) || ShaderFilled(node.Hover) || ShaderFilled(node.Pressed)
            || node.Cases.Any(c => ShaderFilled(c.Style)) || node.Children.Any(ShaderFilled));

    static bool ShaderFilled(W.UiStyle? style) => style?.Fill?.KindCase == W.UiFill.KindOneofCase.ShaderFill;

    static bool ShaderFilled(W.UiOp op) => op.KindCase switch
    {
        W.UiOp.KindOneofCase.Replace => ShaderFilled(op.Replace),
        W.UiOp.KindOneofCase.UpdateNode => ShaderFilled(op.UpdateNode),
        W.UiOp.KindOneofCase.Insert => ShaderFilled(op.Insert.Node),
        W.UiOp.KindOneofCase.SetStyle => ShaderFilled(op.SetStyle.Style),
        _ => false,
    };

    // `node` (a copy) without its shader fills: a style filled by a shader has no fill.
    static W.UiNode WithoutShaderFills(W.UiNode node)
    {
        var copy = node.Clone();
        Strip(copy);
        return copy;

        static void Strip(W.UiNode node)
        {
            foreach (var style in new[] { node.Style, node.Hover, node.Pressed }.Concat(node.Cases.Select(c => c.Style))) StripStyle(style);
            foreach (var child in node.Children) Strip(child);
        }
    }

    static void StripStyle(W.UiStyle? style)
    {
        if (ShaderFilled(style)) style!.Fill = null;
    }

    static W.UiPatch PatchWithoutShaderFills(W.UiPatch patch)
    {
        var copy = new W.UiPatch(patch);
        copy.Ops.Clear();
        copy.Ops.Add(patch.Ops.Select(WithoutShaderFills));
        return copy;
    }

    static W.UiOp WithoutShaderFills(W.UiOp op)
    {
        var copy = op.Clone();
        switch (copy.KindCase)
        {
            case W.UiOp.KindOneofCase.Replace:
                copy.Replace = WithoutShaderFills(copy.Replace);
                break;
            case W.UiOp.KindOneofCase.UpdateNode:
                copy.UpdateNode = WithoutShaderFills(copy.UpdateNode);
                break;
            case W.UiOp.KindOneofCase.Insert:
                copy.Insert.Node = WithoutShaderFills(copy.Insert.Node);
                break;
            case W.UiOp.KindOneofCase.SetStyle:
                StripStyle(copy.SetStyle.Style);
                break;
        }
        return copy;
    }

    // A transition's version: version 2's, version 4's when it names a declared effect; none, `none`.
    static uint TransitionVersion(W.AnimationSpec? spec, uint none) => spec switch
    {
        null => none,
        { UserEffect: not null } => 4u,
        _ => 2u,
    };

    // A rule's version: version 4's for its trigger or its spec's user_effect, else version 2's.
    static uint RuleVersion(W.AnimationRule rule) =>
        OfVersion4(rule.Trigger) ? 4u : TransitionVersion(rule.Spec, 2u);

    static bool OfVersion4(W.AnimationTrigger trigger) =>
        trigger is W.AnimationTrigger.Open or W.AnimationTrigger.GroupSwitch or W.AnimationTrigger.Restore;

    // `spec` without its user_effect (the built-in effect stands in), or itself without one.
    static W.AnimationSpec? WithoutUserEffect(W.AnimationSpec? spec) =>
        spec?.UserEffect is null ? spec : new W.AnimationSpec(spec) { UserEffect = null };

    /// <summary>Whether answers carry the commands decided along with them (version 2), instead of their own Commands before them.</summary>
    public bool Along => version >= 2;

    /// <summary>Whether the opening of each generation is a Reset with its declarations (version 2), instead of its bindings alone.</summary>
    public bool Resets => version >= 2;

    /// <summary>The <paramref name="commands"/> the session's version has.</summary>
    public List<W.Command> Commands(IEnumerable<W.Command> commands)
    {
        List<W.Command> sent = [];
        foreach (var command in commands)
        {
            if (Fitted(command) is { } fitted)
            {
                sent.Add(fitted);
                continue;
            }
            switch (command.KindCase)
            {
                case W.Command.KindOneofCase.Place:
                    Warn("Place.transition");
                    sent.Add(new W.Command { Place = new W.Place(command.Place) { Transition = null } });
                    break;
                case W.Command.KindOneofCase.SetState:
                    Warn("SetState.transition");
                    sent.Add(new W.Command { SetState = new W.SetState(command.SetState) { Transition = null } });
                    break;
                case W.Command.KindOneofCase.SetMinimized:
                    Warn("SetMinimized.transition");
                    sent.Add(new W.Command { SetMinimized = new W.SetMinimized(command.SetMinimized) { Transition = null } });
                    break;
                default:
                    Warn(command.KindCase.ToString());
                    break;
            }
        }
        return sent;
    }

    // `command` without the parts of the versions above the session's, from the top one down,
    // when what is left is of the session's version (m8-stage5-freeze 2, J-8438: judged again
    // after each version's parts went, so that a session of version 4 keeps version 4's parts
    // and gets none of version 5's), warned of once a kind; else null. A part of version 5 that
    // cannot go (such as a stage 5 atom a decoration's masks depend on) leaves nothing to fit.
    W.Command? Fitted(W.Command command)
    {
        var fitted = command;
        bool withoutVersion5 = version < 5 && Version5Parts.In(fitted);
        if (withoutVersion5) fitted = Version5Parts.Without(fitted);
        if (withoutVersion5 && Version5Parts.In(fitted)) return null;
        if (version < 4 && VersionOf(fitted) >= 4) fitted = version >= 2 ? WithoutVersion4(fitted) : null;
        if (fitted is null || VersionOf(fitted) > version) return null;
        if (withoutVersion5) Warn($"{command.KindCase}'s parts of version 5");
        return fitted;
    }

    // `command` of version 2 or 3 without version 4's parts (warned of once a kind), or null for
    // a command of version 4 alone.
    W.Command? WithoutVersion4(W.Command command)
    {
        W.Command? older = command.KindCase switch
        {
            W.Command.KindOneofCase.SetAnimationRules => new W.Command
            {
                SetAnimationRules = new W.SetAnimationRules
                {
                    Rules =
                    {
                        command.SetAnimationRules.Rules
                            .Where(r => !OfVersion4(r.Trigger))
                            .Select(r => new W.AnimationRule(r) { Spec = WithoutUserEffect(r.Spec) }),
                    },
                },
            },
            W.Command.KindOneofCase.Place => new W.Command
            {
                Place = new W.Place(command.Place) { Transition = WithoutUserEffect(command.Place.Transition) },
            },
            W.Command.KindOneofCase.SetState => new W.Command
            {
                SetState = new W.SetState(command.SetState) { Transition = WithoutUserEffect(command.SetState.Transition) },
            },
            W.Command.KindOneofCase.SetMinimized => new W.Command
            {
                SetMinimized = new W.SetMinimized(command.SetMinimized) { Transition = WithoutUserEffect(command.SetMinimized.Transition) },
            },
            W.Command.KindOneofCase.ActivateGroup => new W.Command
            {
                ActivateGroup = new W.ActivateGroup(command.ActivateGroup) { Transition = WithoutUserEffect(command.ActivateGroup.Transition) },
            },
            W.Command.KindOneofCase.DeclareSnapZones => new W.Command
            {
                DeclareSnapZones = new W.DeclareSnapZones
                {
                    Zones = { command.DeclareSnapZones.Zones.Select(z => new W.SnapZone(z) { Transition = WithoutUserEffect(z.Transition) }) },
                },
            },
            // A shader fill is drawn from version 4: a session of version 3 takes the UI without it.
            W.Command.KindOneofCase.UiDeclare when version >= 3 => new W.Command
            {
                UiDeclare = new W.UiDeclare(command.UiDeclare)
                {
                    Decoration = command.UiDeclare.Decoration is { } decoration
                        ? new W.UiDecoration(decoration) { Root = decoration.Root is { } root ? WithoutShaderFills(root) : null }
                        : null,
                },
            },
            W.Command.KindOneofCase.UiPatch when version >= 3 => new W.Command
            {
                UiPatch = PatchWithoutShaderFills(command.UiPatch),
            },
            W.Command.KindOneofCase.DeclareCursor when version >= 3 => new W.Command
            {
                DeclareCursor = new W.DeclareCursor(command.DeclareCursor)
                {
                    Look = new W.CursorLook { Tree = WithoutShaderFills(command.DeclareCursor.Look.Tree) },
                },
            },
            _ => null,
        };
        if (older is not null) Warn($"{command.KindCase}'s parts of version 4");
        return older;
    }

    /// <summary><paramref name="shader"/> when the session's version has shaders (version 4), else null.</summary>
    public W.DeclareShader? Shader(W.DeclareShader shader)
    {
        if (version >= 4) return shader;
        Warn("DeclareShader");
        return null;
    }

    /// <summary>
    /// Whether the session's version has <paramref name="e"/>: kokeWM sends a session of a lower
    /// version no event of a later one (a ShaderRejected before version 4, a PointerHover before
    /// version 5, a Bell before version 7, a Message before version 8), and the host reads none. The host takes an event's
    /// pointer before it asks (<c>WireMapping.PointerOf</c>), so a PointerHover sent below version 5
    /// would still move the world's pointer; kokeWM sends none there.
    /// </summary>
    public bool Hears(W.Event e)
    {
        uint since = e.KindCase switch
        {
            W.Event.KindOneofCase.ShaderRejected => 4u,
            W.Event.KindOneofCase.PointerHover => 5u,
            W.Event.KindOneofCase.Bell => 7u,
            W.Event.KindOneofCase.Message => 8u,
            _ => 1u,
        };
        if (version >= since) return true;
        Warn($"{e.KindCase} (from kokeWM)");
        return false;
    }

    /// <summary><paramref name="image"/> when the session's version has images (version 3), else null.</summary>
    public W.DeclareImage? Image(W.DeclareImage image)
    {
        if (version >= 3) return image;
        Warn("DeclareImage");
        return null;
    }

    /// <summary><paramref name="reply"/> without what the session's version does not have.</summary>
    public W.Reply Reply(W.Reply reply)
    {
        if (version < 6 && reply.KindCase == W.Reply.KindOneofCase.Manage && reply.Manage.Tiled is not null)
        {
            Warn("ManageReply.tiled");
            reply = new W.Reply { Manage = new W.ManageReply(reply.Manage) { Tiled = null } };
        }
        // A reply's own commands (a callback's Reply.Run) are gated in every version, as the
        // commands along with it are.
        if (reply.KindCase == W.Reply.KindOneofCase.Commands)
            return new W.Reply { Commands = new W.Commands { Commands_ = { Commands(reply.Commands.Commands_) } } };
        if (version >= 4) return reply;
        if (version >= 2)
        {
            switch (reply.KindCase)
            {
                case W.Reply.KindOneofCase.Manage when reply.Manage.Open?.UserEffect is not null:
                    Warn("ManageReply.open's user_effect");
                    return new W.Reply { Manage = new W.ManageReply(reply.Manage) { Open = WithoutUserEffect(reply.Manage.Open) } };
                case W.Reply.KindOneofCase.ActivateGroup when reply.ActivateGroup.Transition?.UserEffect is not null:
                    Warn("ActivateGroupReply's user_effect");
                    return new W.Reply { ActivateGroup = new W.ActivateGroupReply(reply.ActivateGroup) { Transition = WithoutUserEffect(reply.ActivateGroup.Transition) } };
                default:
                    return reply;
            }
        }
        switch (reply.KindCase)
        {
            case W.Reply.KindOneofCase.Manage when reply.Manage.Open is not null || reply.Manage.Group is not null:
                Warn("ManageReply.open and group");
                return new W.Reply { Manage = new W.ManageReply(reply.Manage) { Open = null, Group = null } };
            case W.Reply.KindOneofCase.ActivateGroup:
                Warn("ActivateGroupReply");
                return new W.Reply { Commands = new W.Commands() };
            default:
                return reply;
        }
    }

    void Warn(string kind)
    {
        if (_warned.Add(kind))
            log.WriteLine($"{name}: version {version} of the contract has no {kind}; the policy's is not sent (warned once)");
    }
}
