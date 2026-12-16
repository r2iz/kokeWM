// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Wire.V1;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>
/// m8-stage5-freeze 2 (J-8419, J-8438): a part of version 5 in a command of version 3 or 4 (a
/// UI tree's text shadows, a TEXT_SHADOWS animation, a TEXT_SHADOW_MIX or ANGLE binding, a
/// binding's chase or spin back; a cursor's live; an overview mode's drop inputs and sends)
/// makes the command version 5's, as
/// koke-policy's Command::version reads it, and a session of a lower version gets the command
/// without those parts when they can go safely (each kind warned of once). The parts go from the
/// top version down, and the command's version is judged again after them.
/// </summary>
public class TierGateVersion5Tests
{
    static UiNodeId Id(uint value) => new() { Value = value };

    static UiTextShadows Shadows(params uint[] colors) =>
        new() { Items = { colors.Select(c => new UiTextShadow { Color = c, Radius = 3, OffsetY = 1 }) } };

    static UiBinding Bound(UiBindTarget target, UiInputComponent component) =>
        new() { Target = target, Source = UiInteraction.Pointer, Component = component, Stages = { new UiStage { Map = new UiMap { In1 = 1, Out1 = 1 } } } };

    // A binding of a PRESS's `component` driving `target`, with what `part` gives it of a
    // binding's chase and spin back (stage 5; judgment-log 132.2).
    static UiBinding Turning(UiBindTarget target, UiInputComponent component, Action<UiBinding> part)
    {
        var binding = new UiBinding { Target = target, Source = UiInteraction.Press, Component = component };
        part(binding);
        return binding;
    }

    static UiBinding Turning(Action<UiBinding> part) => Turning(UiBindTarget.OffsetX, UiInputComponent.X, part);

    static UiAnimation Chase => new() { Spring = new UiSpring { Response = 0.3f, DampingFraction = 1 } };

    static AnimationSpec SpinBack => new() { DurationMs = 200 };

    static UiPropertyAnimation Animated(UiProperty property) =>
        new() { Property = property, Animation = new UiAnimation { Spring = new UiSpring { Response = 0.3f, DampingFraction = 1 } } };

    static UiFill Shaded => new() { ShaderFill = new UiShaderFill { Key = ByteString.CopyFrom(new byte[32]), Params = { 0.5f } } };

    static UiMask Focused => new() { Bits = ByteString.CopyFrom(1) };

    // A text node, with what `part` gives it.
    static UiNode Text(Action<UiNode>? part = null)
    {
        var node = new UiNode { Id = Id(2), Content = new UiContent { Text = new UiText { Literal = "x" } } };
        part?.Invoke(node);
        return node;
    }

    // A box around `child`, filled by a shader when `shaded`.
    static UiNode Box(UiNode child, bool shaded = false) => new()
    {
        Id = Id(1),
        Style = shaded ? new UiStyle { Fill = Shaded } : null,
        Children = { child },
    };

    static Command Declare(UiNode? root) => new()
    {
        UiDeclare = new UiDeclare
        {
            Slot = new UiSlotId { Value = 1 },
            Revision = 1,
            Decoration = root is null ? null : new UiDecoration { Insets = new UiInsets { Top = 28 }, Root = root },
        },
    };

    static Command Patch(params UiOp[] ops) => new() { UiPatch = new UiPatch { Slot = new UiSlotId { Value = 1 }, Revision = 2, Ops = { ops } } };

    static UiOp SetStyle(UiStyle style) => new() { SetStyle = new UiSetStyle { Id = Id(2), State = UiStyleState.Hover, Style = style } };

    static Command Cursor(CursorLook? look, CursorLive? live = null) => new()
    {
        DeclareCursor = new DeclareCursor
        {
            Id = new CursorId { Value = 1 },
            Look = look,
            Hotspot = look is null ? null : new Point { X = 12, Y = 12 },
            Scope = look is null ? null : new CursorScope { Everywhere = new Empty() },
            Form = look is null ? CursorForm.Unspecified : CursorForm.Decorate,
            Live = live,
        },
    };

    static CursorLook Tree(UiNode root) => new() { Tree = root };

    static CursorLook Image => new() { Image = ByteString.CopyFrom(new byte[32]) };

    static CursorLive LeftAndRight => new() { Buttons = 3 };

    static OverviewInput Key(string key, OverviewAction action) => new() { Key = key, Action = action };

    static OverviewAction Close => new() { Close = new Empty() };

    static OverviewAction Step(int step) => new() { Step = step };

    static OverviewAction Send(OverviewSend send) => new() { SendWindow = send };

    static OverviewInput Drop => new()
    {
        Drop = 0,
        Action = Send(new OverviewSend { Dragged = new Empty(), ToUnderPointer = new Empty() }),
    };

    static OverviewInput SendKey => Key("Shift+1", Send(new OverviewSend { UnderPointer = new Empty(), ToNumber = 1 }));

    static OverviewInput SendLeftKey => Key("Shift+Left", Send(new OverviewSend { UnderPointer = new Empty(), ToDirection = SnapEdge.Left, Follow = true }));

    static Command Overview(OverviewDrag? drag, params OverviewInput[] inputs) => new()
    {
        DeclareOverview = new DeclareOverview
        {
            Id = new OverviewModeId { Value = 1 },
            Revision = 7,
            Body = new OverviewBody
            {
                Entry = new OverviewEntry { Key = "Super+E" },
                Source = OverviewSource.GroupGrid,
                Nodes = { new OverviewNode { View = OverviewView.Group, ForEach = true } },
                Inputs = { inputs },
                Drag = drag,
            },
        },
    };

    static OverviewDrag Released(OverviewAction action) => new() { ScaleX = 1, OnRelease = action };

    // Each part of version 5 alone in each place a command holds one, beside commands of the
    // same kinds without one, and the version of each (as koke-policy's Command::version).
    static IEnumerable<(string Name, Command Command, uint Version)> Versions() =>
    [
        ("a base style's text shadows", Declare(Box(Text(n => n.Style = new UiStyle { TextShadows = Shadows(1) }))), 5),
        ("text shadows present and empty", Declare(Box(Text(n => n.Style = new UiStyle { TextShadows = new UiTextShadows() }))), 5),
        ("a hover style's text shadows", Declare(Box(Text(n => n.Hover = new UiStyle { TextShadows = Shadows(1) }))), 5),
        ("a pressed style's text shadows", Declare(Box(Text(n => n.Pressed = new UiStyle { TextShadows = Shadows(1) }))), 5),
        ("a case's text shadows", Declare(Box(Text(n => n.Cases.Add(new UiCase { When = Focused, Style = new UiStyle { TextShadows = Shadows(1) } })))), 5),
        ("the root's text shadows", Declare(new UiNode { Id = Id(1), Style = new UiStyle { TextShadows = Shadows(1) } }), 5),
        ("a TEXT_SHADOWS animation", Declare(Box(Text(n => n.Animations.Add(Animated(UiProperty.TextShadows))))), 5),
        ("a TEXT_SHADOW_MIX binding", Declare(Box(Text(n => n.Bindings.Add(Bound(UiBindTarget.TextShadowMix, UiInputComponent.X))))), 5),
        ("an ANGLE binding", Declare(Box(Text(n => n.Bindings.Add(Bound(UiBindTarget.Rotation, UiInputComponent.Angle))))), 5),
        ("text shadows beside a shader fill", Declare(Box(Text(n => n.Style = new UiStyle { TextShadows = Shadows(1) }), shaded: true)), 5),
        ("a binding's chase", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.Chase = Chase))))), 5),
        ("a binding's spin back", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.SpinBack = SpinBack))))), 5),
        ("a binding's milliseconds per degree", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.SpinBackMsPerDegree = 0.5f))))), 5),
        ("a binding's NaN milliseconds per degree", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.SpinBackMsPerDegree = float.NaN))))), 5),
        ("a binding's chase of none", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.Chase = new UiAnimation { None = new Empty() }))))), 5),
        ("a binding's negative milliseconds per degree", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.SpinBackMsPerDegree = -0.5f))))), 5),
        ("a binding's -0 milliseconds per degree (0)", Declare(Box(Text(n => n.Bindings.Add(Turning(b => b.SpinBackMsPerDegree = -0f))))), 3),
        ("a shader fill", Declare(Box(Text(), shaded: true)), 4),
        ("version 3's animation and binding", Declare(Box(Text(n =>
        {
            n.Animations.Add(Animated(UiProperty.Color));
            n.Bindings.Add(Bound(UiBindTarget.ColorMix, UiInputComponent.X));
        }))), 3),
        ("no decoration", Declare(null), 3),
        ("a replaced node's", Patch(new UiOp { Replace = Text(n => n.Style = new UiStyle { TextShadows = Shadows(1) }) }), 5),
        ("an updated node's", Patch(new UiOp { UpdateNode = Text(n => n.Bindings.Add(Bound(UiBindTarget.TextShadowMix, UiInputComponent.X))) }), 5),
        ("an inserted node's", Patch(new UiOp { Insert = new UiInsert { Parent = Id(1), Node = Text(n => n.Animations.Add(Animated(UiProperty.TextShadows))) } }), 5),
        ("an updated node's binding's spin back", Patch(new UiOp { UpdateNode = Text(n => n.Bindings.Add(Turning(b => b.SpinBack = SpinBack))) }), 5),
        ("a set style's", Patch(new UiOp { SetText = new UiSetText { Id = Id(2) } }, SetStyle(new UiStyle { TextShadows = Shadows(1) })), 5),
        ("a set style's shader fill", Patch(SetStyle(new UiStyle { Fill = Shaded })), 4),
        ("a patch of version 3", Patch(SetStyle(new UiStyle { Color = 1 }), new UiOp { Remove = Id(2) }, new UiOp { SetMotion = new UiSetMotion { Id = Id(2) } }), 3),
        ("a live tree cursor", Cursor(Tree(Box(Text())), LeftAndRight), 5),
        ("a live image cursor (refused by kokeWM)", Cursor(Image, LeftAndRight), 5),
        ("a live forgotten cursor (live unread)", Cursor(null, LeftAndRight), 3),
        ("a cursor tree's ANGLE binding", Cursor(Tree(Box(Text(n => n.Bindings.Add(Bound(UiBindTarget.Rotation, UiInputComponent.Angle)))))), 5),
        ("a cursor tree's text shadows", Cursor(Tree(Box(Text(n => n.Style = new UiStyle { TextShadows = Shadows(1) })))), 5),
        ("a cursor at rest's binding's chase", Cursor(Tree(Box(Text(n => n.Bindings.Add(Turning(b => b.Chase = Chase)))))), 5),
        ("a shader-filled cursor tree", Cursor(Tree(Box(Text(), shaded: true))), 4),
        ("an image cursor", Cursor(Image), 3),
        ("a drop", Overview(null, Key("Escape", Close), Drop), 5),
        ("a drop that does not send (refused by kokeWM)", Overview(null, new OverviewInput { Drop = 0, Action = Close }), 5),
        ("a key's send", Overview(null, SendKey), 5),
        ("a drag's release's send", Overview(Released(Send(new OverviewSend { UnderPointer = new Empty(), ToChosen = new Empty() }))), 5),
        ("a drag's release's step", Overview(Released(Step(1)), Key("Escape", Close)), 4),
        ("a mode without a body", new Command { DeclareOverview = new DeclareOverview { Id = new OverviewModeId { Value = 1 } } }, 4),
    ];

    /// <summary>
    /// A declaration with a version 5 atom in its space or rebuild inputs is itself version 5.
    /// Earlier sessions drop it with one warning because the masks and rebuild inputs depend on the ordered atoms.
    /// </summary>
    [Theory]
    [InlineData(UiStateAtom.Captured)]
    [InlineData(UiStateAtom.HasIcon)]
    public void ADeclarationWithAStage5AtomIsDroppedBelow(UiStateAtom state)
    {
        static UiAtom Atom(UiStateAtom state) => new() { State = state };
        Command Spaced(UiNode title, params UiStateAtom[] atoms)
        {
            var command = Declare(Decorated(title, new UiStyle { Direction = UiDirection.Column }));
            command.UiDeclare.Decoration.Space = new UiStateSpace { Atoms = { atoms.Select(Atom) } };
            return command;
        }
        var rebuilt = Spaced(Text(), UiStateAtom.Focused);
        rebuilt.UiDeclare.Decoration.RebuildOn = new UiRebuildInputs { Atoms = { Atom(state) }, Title = true };
        Command[] stage5 = [Spaced(Text(), UiStateAtom.Focused, state), rebuilt, Spaced(Title, state)];
        var plain = Spaced(Text(), UiStateAtom.Focused);
        Assert.All(stage5, c => Assert.Equal(5u, TierGate.VersionOf(c)));
        Assert.Equal(3u, TierGate.VersionOf(plain));
        foreach (uint session in new uint[] { 3, 4 })
        {
            var log = new StringWriter();
            Assert.Equal([plain, plain], new TierGate(session, log, "host").Commands([.. stage5, plain, .. stage5, plain]));
            Assert.Equal($"host: version {session} of the contract has no UiDeclare; the policy's is not sent (warned once)", Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries)).TrimEnd());
        }
        var all = new StringWriter();
        Assert.Equal([.. stage5, plain], new TierGate(5, all, "host").Commands([.. stage5, plain]));
        Assert.Equal("", all.ToString());
    }

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    [InlineData(5u)]
    public void AWindowIconDowngradesWithoutChangingPatchTargetsOrPositions(uint version)
    {
        var icon = new UiNode
        {
            Id = Id(3),
            Content = new UiContent { WindowAppIcon = new Empty() },
            Style = new UiStyle { Margin = new UiEdges { Right = 5 } },
            Role = UiRole.Custom,
        };
        var absent = new UiNode
        {
            Id = Id(3),
            Content = new UiContent { Text = new UiText { Literal = "" } },
            Present = new UiMask { Bits = ByteString.CopyFrom(new byte[32]) },
        };
        Command[] Commands(UiNode child)
        {
            var root = Decorated(child, new UiStyle { Direction = UiDirection.Column });
            root.Children.Insert(0, Text());
            var commands = new[]
            {
                Declare(root),
                Patch(new UiOp { Replace = root.Clone() }),
                Patch(new UiOp { Replace = child }, new UiOp { UpdateNode = child }),
                Patch(new UiOp { Remove = Id(3) }, new UiOp { Insert = new UiInsert { Parent = Id(1), Index = 1, Node = child } },
                    new UiOp { Insert = new UiInsert { Parent = Id(1), Index = 2, Node = Text(n => n.Id = Id(5)) } }),
                Patch(new UiOp { Remove = Id(3) }),
            };
            foreach (var patch in commands.Skip(1)) patch.UiPatch.Revision = commands[0].UiDeclare.Revision;
            return commands;
        }
        var original = Commands(icon);
        var originalBytes = original.Select(c => c.ToByteString()).ToArray();
        Assert.Equal([5u, 5u, 5u, 5u, 3u], original.Select(TierGate.VersionOf));
        var log = new StringWriter();
        var sent = new TierGate(version, log, "host").Commands(original);
        Assert.Equal(version == 5 ? originalBytes : Commands(absent).Select(c => c.ToByteString()), sent.Select(c => c.ToByteString()));
        Assert.Equal(originalBytes, original.Select(c => c.ToByteString()));
        Assert.All(sent, c => Assert.True(TierGate.VersionOf(c) <= version));
        Assert.Equal(version == 5 ? 0 : 2, log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries).Length);

        var declaration = (Sdk.Command.UiDeclare)UiWireReading.ToSdk(sent[0]);
        var applied = declaration.Decoration!.Root;
        foreach (var command in sent.Skip(1).SkipLast(1))
            applied = DecorationContractTests.Applied(applied, ((Sdk.Command.UiPatch)UiWireReading.ToSdk(command)).Ops);
        Assert.Equal([2u, 3u, 5u, 4u], applied.Children.Select(n => n.Id.Value));
        applied = DecorationContractTests.Applied(applied, ((Sdk.Command.UiPatch)UiWireReading.ToSdk(sent[^1])).Ops);
        Assert.Equal([2u, 5u, 4u], applied.Children.Select(n => n.Id.Value));
    }

    [Fact]
    public void APartOfVersion5MakesItsCommandVersion5s()
    {
        foreach (var (name, command, version) in Versions())
            Assert.True(TierGate.VersionOf(command) == version, $"{name}: version {TierGate.VersionOf(command)}, not {version}");
    }

    // A title with every part of version 5 a node holds, beside parts of version 3 of the same
    // kinds (text shadows in each style; an animation; a binding of each).
    static UiNode Title => Text(n =>
    {
        n.Style = new UiStyle { Color = 0xFFFFFFFF, TextShadows = Shadows(0x66, 0xFF) };
        n.Hover = new UiStyle { TextShadows = Shadows(0xFFFFFFFF) };
        n.Pressed = new UiStyle { Opacity = 0.5f, TextShadows = new UiTextShadows() };
        n.Cases.Add(new UiCase { When = Focused, Style = new UiStyle { Color = 0x808080FF, TextShadows = Shadows(1) } });
        n.Animations.Add(Animated(UiProperty.Color));
        n.Animations.Add(Animated(UiProperty.TextShadows));
        n.Animations.Add(Animated(UiProperty.Transform));
        n.Bindings.Add(Bound(UiBindTarget.ColorMix, UiInputComponent.X));
        n.Bindings.Add(Bound(UiBindTarget.TextShadowMix, UiInputComponent.X));
        n.Bindings.Add(Bound(UiBindTarget.Rotation, UiInputComponent.Angle));
        n.Bindings.Add(Bound(UiBindTarget.Rotation, UiInputComponent.VelocityX));
    });

    // Title as a session of version 3 or 4 gets it: its styles stay, emptied of their text shadows.
    static UiNode TitleWithoutVersion5 => Text(n =>
    {
        n.Style = new UiStyle { Color = 0xFFFFFFFF };
        n.Hover = new UiStyle();
        n.Pressed = new UiStyle { Opacity = 0.5f };
        n.Cases.Add(new UiCase { When = Focused, Style = new UiStyle { Color = 0x808080FF } });
        n.Animations.Add(Animated(UiProperty.Color));
        n.Animations.Add(Animated(UiProperty.Transform));
        n.Bindings.Add(Bound(UiBindTarget.ColorMix, UiInputComponent.X));
        n.Bindings.Add(Bound(UiBindTarget.Rotation, UiInputComponent.VelocityX));
    });

    static UiNode Decorated(UiNode title, UiStyle rootStyle) => new()
    {
        Id = Id(1),
        Style = rootStyle,
        Children = { title, new UiNode { Id = Id(4), Content = new UiContent { ClientArea = new Empty() } } },
    };

    // Each kind of command of a part of version 5, and the same as a session of version 4 gets it.
    static (Command[] Version5s, Command[] Version4Gets) EachKind()
    {
        var root = Decorated(Title, new UiStyle { Direction = UiDirection.Column, TextShadows = Shadows(0xFFFFFF80) });
        var rootOf4 = Decorated(TitleWithoutVersion5, new UiStyle { Direction = UiDirection.Column });
        var ring = new UiNode
        {
            Id = Id(1),
            Style = new UiStyle { BorderWidth = 2 },
            Pressed = new UiStyle { Scale = new UiVec2 { X = 0.85f, Y = 0.85f } },
            Motion = new UiMotion { Tracks = { new UiTrack { Trigger = UiTrigger.Press, Segments = { new UiSegment { DurationMs = 120, Value = new UiMotionValue { Opacity = 0.6f } } } } } },
            Bindings = { Bound(UiBindTarget.Rotation, UiInputComponent.Angle) },
        };
        var ringOf4 = ring.Clone();
        ringOf4.Bindings.Clear();
        Command[] version5s =
        [
            Declare(root),
            Patch(new UiOp { Replace = Title }, new UiOp { UpdateNode = Title }, new UiOp { Insert = new UiInsert { Parent = Id(1), Index = 1, Node = Title } },
                SetStyle(new UiStyle { Color = 1, TextShadows = Shadows(2) }), new UiOp { SetText = new UiSetText { Id = Id(2) } }),
            Cursor(Tree(ring), LeftAndRight),
            Cursor(Image, new CursorLive()),
            Overview(Released(Send(new OverviewSend { UnderPointer = new Empty(), ToChosen = new Empty() })),
                Key("Escape", Close), Drop, SendKey, Key("Right", Step(1)), SendLeftKey),
        ];
        Command[] version4Gets =
        [
            Declare(rootOf4),
            Patch(new UiOp { Replace = TitleWithoutVersion5 }, new UiOp { UpdateNode = TitleWithoutVersion5 },
                new UiOp { Insert = new UiInsert { Parent = Id(1), Index = 1, Node = TitleWithoutVersion5 } },
                SetStyle(new UiStyle { Color = 1 }), new UiOp { SetText = new UiSetText { Id = Id(2) } }),
            Cursor(Tree(ringOf4)),
            Cursor(Image),
            Overview(new OverviewDrag { ScaleX = 1 }, Key("Escape", Close), Key("Right", Step(1))),
        ];
        return (version5s, version4Gets);
    }

    /// <summary>
    /// A session of version 4 gets each command without its parts of version 5 alone: the styles
    /// stay without their text shadows, the other animations and bindings stay, a cursor stays
    /// (at rest), an overview mode stays with its other inputs and its drag (its release doing
    /// nothing); the policy's commands are not changed; each kind is warned of once.
    /// </summary>
    [Fact]
    public void AVersion4SessionGetsEachCommandWithoutItsPartsOfVersion5()
    {
        var (version5s, version4Gets) = EachKind();
        Assert.All(version5s, c => Assert.Equal(5u, TierGate.VersionOf(c)));
        var log = new StringWriter();
        var sent = new TierGate(4, log, "host").Commands([.. version5s, .. version5s]);
        Assert.Equal([.. version4Gets, .. version4Gets], sent);
        Assert.Equal([3u, 3u, 3u, 3u, 4u], version4Gets.Select(TierGate.VersionOf));
        Assert.Equal(EachKind().Version5s, version5s);
        var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        Assert.Equal(4, warnings.Length);
        foreach (var kind in new[] { "UiDeclare", "UiPatch", "DeclareCursor", "DeclareOverview" })
            Assert.Single(warnings, w => w.Contains($"version 4 of the contract has no {kind}'s parts of version 5"));
    }

    [Fact]
    public void AVersion5SessionSendsThemAll()
    {
        var (version5s, _) = EachKind();
        var log = new StringWriter();
        Assert.Equal(version5s, new TierGate(5, log, "host").Commands(version5s));
        Assert.Equal("", log.ToString());
    }

    /// <summary>
    /// m8-stage5-freeze 1.5, 2 (judgment-log 132.2): a binding with a chase, a spin back or
    /// milliseconds per degree (not 0: NaN too) is of version 5, as koke-policy's
    /// <c>UiBinding::needs</c> reads it, and a session of version 4 gets its command without that
    /// binding, whole (the binding's other parts go with it), the node's other bindings and the
    /// command kept: a decoration, a patch, a live cursor's angle and a cursor at rest.
    /// </summary>
    [Fact]
    public void ABindingWithAChaseOrSpinBackIsOfVersion5AndStrippedBelow()
    {
        UiBinding Plain() => Bound(UiBindTarget.ColorMix, UiInputComponent.X);
        UiNode Title(bool turning) => Text(n =>
        {
            n.Bindings.Add(Plain());
            if (!turning) return;
            n.Bindings.Add(Turning(UiBindTarget.OffsetX, UiInputComponent.X, b => b.Chase = Chase));
            n.Bindings.Add(Turning(UiBindTarget.OffsetY, UiInputComponent.Length, b => b.SpinBack = SpinBack));
            n.Bindings.Add(Turning(UiBindTarget.Scale, UiInputComponent.Speed, b => b.SpinBackMsPerDegree = float.NaN));
        });
        UiNode Ring(bool turning) => new()
        {
            Id = Id(1),
            Style = new UiStyle { BorderWidth = 2 },
            Bindings = { Plain() },
            Children = { turning ? Text(n => n.Bindings.Add(Turning(UiBindTarget.Rotation, UiInputComponent.Angle, b => { b.Chase = Chase; b.SpinBack = SpinBack; b.SpinBackMsPerDegree = 0.5f; }))) : Text() },
        };
        Command[] Commands(bool turning) =>
        [
            Declare(Decorated(Title(turning), new UiStyle { Direction = UiDirection.Column })),
            Patch(new UiOp { UpdateNode = Title(turning) }),
            Cursor(Tree(Ring(turning)), turning ? LeftAndRight : null),
            Cursor(Tree(Box(Title(turning)))),
        ];
        var turned = Commands(turning: true);
        Assert.All(turned, c => Assert.Equal(5u, TierGate.VersionOf(c)));
        var plain = Commands(turning: false);
        Assert.All(plain, c => Assert.Equal(3u, TierGate.VersionOf(c)));
        var log = new StringWriter();
        Assert.Equal(plain, new TierGate(4, log, "host").Commands(turned));
        Assert.Equal(Commands(turning: true), turned);
        Assert.Equal(turned, new TierGate(5, TextWriter.Null, "host").Commands(turned));
    }

    // Commands of parts of both version 4 and version 5 (m8-stage5-freeze 4's mixed-tier4-tier5):
    // a decoration filled by a shader with text shadows, a live cursor whose ring a shader fills,
    // and a command of version 4 alone with a part of version 5 (an expo with a drop); and a
    // decoration of version 3 but for its text shadows.
    static Command[] Mixed =>
    [
        Declare(Box(Text(n => n.Style = new UiStyle { Color = 1, TextShadows = Shadows(1) }), shaded: true)),
        Cursor(Tree(new UiNode { Id = Id(1), Style = new UiStyle { Fill = Shaded }, Bindings = { Bound(UiBindTarget.Rotation, UiInputComponent.Angle) } }), LeftAndRight),
        Overview(null, Key("Escape", Close), Drop),
        Declare(Box(Text(n => n.Hover = new UiStyle { Color = 2, TextShadows = Shadows(3) }))),
    ];

    static Command ShadowlessDeclare => Declare(Box(Text(n => n.Hover = new UiStyle { Color = 2 })));

    // Mixed as a session of version 4 gets it: the shader fills stay, the parts of version 5 go.
    static Command[] MixedWithoutVersion5 =>
    [
        Declare(Box(Text(n => n.Style = new UiStyle { Color = 1 }), shaded: true)),
        Cursor(Tree(new UiNode { Id = Id(1), Style = new UiStyle { Fill = Shaded } })),
        Overview(null, Key("Escape", Close)),
        ShadowlessDeclare,
    ];

    // Mixed as a session of version 3 gets it: the shader fills go too, and so does the expo.
    static Command[] MixedOfVersion3 =>
    [
        Declare(new UiNode { Id = Id(1), Style = new UiStyle(), Children = { Text(n => n.Style = new UiStyle { Color = 1 }) } }),
        Cursor(Tree(new UiNode { Id = Id(1), Style = new UiStyle() })),
        ShadowlessDeclare,
    ];

    public static TheoryData<uint> Sessions() => [1, 2, 3, 4, 5];

    /// <summary>
    /// The version matrix of m8-stage5-freeze 2 (J-8438): the parts go from the top version
    /// down, then the version is judged again. Version 5 gets all of it; version 4 the fills
    /// without the parts of version 5; version 3 neither (and no overview mode, version 4's);
    /// versions 2 and 1 no UI command at all (version 3's). Each kind is warned of once for each
    /// version's parts it went without, or once when it went whole.
    /// </summary>
    [Theory]
    [MemberData(nameof(Sessions))]
    public void TheStagesPartsGoFromTheTopDownAndTheVersionIsJudgedAgain(uint session)
    {
        var log = new StringWriter();
        var sent = new TierGate(session, log, "host").Commands([.. Mixed, .. Mixed]);
        Command[] expected = session switch
        {
            5 => Mixed,
            4 => MixedWithoutVersion5,
            3 => MixedOfVersion3,
            _ => [],
        };
        Assert.Equal([.. expected, .. expected], sent);
        Assert.All(sent, c => Assert.True(TierGate.VersionOf(c) <= session));
        var warnings = log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries);
        string[] warned = session switch
        {
            5 => [],
            4 => ["UiDeclare's parts of version 5", "DeclareCursor's parts of version 5", "DeclareOverview's parts of version 5"],
            3 => ["UiDeclare's parts of version 5", "DeclareCursor's parts of version 5", "UiDeclare's parts of version 4", "DeclareCursor's parts of version 4", "no DeclareOverview;"],
            _ => ["no UiDeclare;", "no DeclareCursor;", "no DeclareOverview;"],
        };
        Assert.Equal(warned.Length, warnings.Length);
        foreach (var w in warned) Assert.Single(warnings, line => line.Contains(w));
    }
}
