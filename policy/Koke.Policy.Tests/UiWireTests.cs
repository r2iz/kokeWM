// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Host;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK's UI declarations as the contract's messages (stage 3; m6-plan 4.3, 4.3a): the
/// enumerations by value, the masks by bit, what the contract leaves out, and the default
/// package's tree of the wire fixtures as the SDK writes it.
/// </summary>
public class UiWireTests
{
    /// <summary>Each of the SDK's enumerations of stage 3, and the contract's it stands for.</summary>
    public static TheoryData<Type, Type> Enumerations() => new()
    {
        { typeof(Sdk.UiRole), typeof(W.UiRole) },
        { typeof(Sdk.UiIcon), typeof(W.UiIcon) },
        { typeof(Sdk.UiStyleState), typeof(W.UiStyleState) },
        { typeof(Sdk.UiDirection), typeof(W.UiDirection) },
        { typeof(Sdk.UiAlign), typeof(W.UiAlign) },
        { typeof(Sdk.UiJustify), typeof(W.UiJustify) },
        { typeof(Sdk.UiGenericFamily), typeof(W.UiGenericFamily) },
        { typeof(Sdk.UiTextAlign), typeof(W.UiTextAlign) },
        { typeof(Sdk.UiOverflow), typeof(W.UiOverflow) },
        { typeof(Sdk.UiAnchor), typeof(W.UiAnchor) },
        { typeof(Sdk.UiFit), typeof(W.UiFit) },
        { typeof(Sdk.UiBlend), typeof(W.UiBlend) },
        { typeof(Sdk.UiTrigger), typeof(W.UiTrigger) },
        { typeof(Sdk.UiProperty), typeof(W.UiProperty) },
        { typeof(Sdk.UiBindTarget), typeof(W.UiBindTarget) },
        { typeof(Sdk.UiInteraction), typeof(W.UiInteraction) },
        { typeof(Sdk.UiInputComponent), typeof(W.UiInputComponent) },
        { typeof(Sdk.UiStateAtom), typeof(W.UiStateAtom) },
        { typeof(Sdk.UiMatchField), typeof(W.UiMatchField) },
        { typeof(Sdk.UiMatchKind), typeof(W.UiMatchKind) },
        { typeof(Sdk.DeclarationRefusal), typeof(W.DeclarationRefusal) },
        { typeof(Sdk.DeclarationKind), typeof(W.DeclarationKind) },
        { typeof(Sdk.HoverCause), typeof(W.HoverCause) },
    };

    /// <summary>
    /// The host writes an enumeration's value as it is: the SDK's members are the contract's, of
    /// the same names and values, all of them but UNSPECIFIED, which the contract never sends
    /// (the SDK has it only where stage 2 had it).
    /// </summary>
    [Theory]
    [MemberData(nameof(Enumerations))]
    public void TheSdksEnumerationsAreTheContractsByValue(Type sdk, Type wire)
    {
        var ours = Enum.GetValues(sdk).Cast<object>().ToDictionary(v => Convert.ToInt32(v), v => v.ToString());
        var theirs = Enum.GetValues(wire).Cast<object>().ToDictionary(v => Convert.ToInt32(v), v => v.ToString());
        if (!ours.ContainsKey(0)) theirs.Remove(0);
        Assert.Equal(theirs.OrderBy(p => p.Key), ours.OrderBy(p => p.Key));
    }

    static W.UiMask Bits(params byte[] first)
    {
        var bits = new byte[32];
        first.CopyTo(bits, 0);
        return new() { Bits = ByteString.CopyFrom(bits) };
    }

    static W.UiNode Written(Sdk.UiNode node) =>
        WireMapping.ToWire(new Sdk.Command.UiPatch(new Sdk.UiSlotId(1), 1, [new Sdk.UiOp.Replace(node)])).UiPatch.Ops[0].Replace;

    [Fact]
    public void AWindowAppIconAndItsStateRoundTrip()
    {
        var icon = new Sdk.UiNode
        {
            Id = new Sdk.UiNodeId(2),
            Content = new Sdk.UiContent.WindowAppIcon(),
            Present = Sdk.UiMask.Of(1),
        };
        var declaration = new Sdk.Command.UiDeclare(new Sdk.UiSlotId(1), 1, new Sdk.UiDecoration
        {
            Root = new Sdk.UiNode
            {
                Id = new Sdk.UiNodeId(1),
                Children = [icon, new Sdk.UiNode { Id = new Sdk.UiNodeId(3), Content = new Sdk.UiContent.ClientArea() }],
            },
            Space = new Sdk.UiStateSpace([new Sdk.UiAtom.State(Sdk.UiStateAtom.HasIcon)]),
        });
        var wire = WireMapping.ToWire(declaration);
        var decoded = W.Command.Parser.ParseFrom(wire.ToByteArray());
        Assert.Equal(W.UiStateAtom.HasIcon, Assert.Single(decoded.UiDeclare.Decoration.Space.Atoms).State);
        Assert.Equal(W.UiContent.KindOneofCase.WindowAppIcon, decoded.UiDeclare.Decoration.Root.Children[0].Content.KindCase);
        Assert.Equal(declaration, UiWireReading.ToSdk(decoded));
    }

    /// <summary>Bit i of a mask is bit i % 8 of byte i / 8, in 32 bytes.</summary>
    [Fact]
    public void AMaskIsThirtyTwoBytesLeastSignificantBitFirst()
    {
        var node = Written(new Sdk.UiNode { Id = new Sdk.UiNodeId(1), Present = Sdk.UiMask.Of(0, 9, 255) });
        var expected = new byte[32];
        (expected[0], expected[1], expected[31]) = (0x01, 0x02, 0x80);
        Assert.Equal(expected, node.Present.Bits.ToByteArray());
        Assert.Equal(Bits(), Written(new Sdk.UiNode { Id = new Sdk.UiNodeId(1), Present = default(Sdk.UiMask) }).Present);
        Assert.Equal([0, 9, 255], Sdk.UiMask.Of(255, 9, 0, 9).Members());
        Assert.Throws<ArgumentOutOfRangeException>(() => Sdk.UiMask.Of(256));
    }

    /// <summary>What the SDK leaves null the contract leaves out: a box has no content, a style no field it does not set.</summary>
    [Fact]
    public void WhatIsNotSetIsNotSent()
    {
        Assert.Equal(new W.UiNode { Id = new W.UiNodeId { Value = 3 } }, Written(new Sdk.UiNode { Id = new Sdk.UiNodeId(3) }));
        var styled = Written(new Sdk.UiNode { Id = new Sdk.UiNodeId(3), Style = new Sdk.UiStyle(), Hover = new Sdk.UiStyle { Opacity = 0 } });
        Assert.Equal(new W.UiStyle(), styled.Style);
        Assert.True(styled.Hover.HasOpacity);
        Assert.Equal(0f, styled.Hover.Opacity);
        Assert.False(styled.Hover.HasColor);
        var noShadow = Written(new Sdk.UiNode { Id = new Sdk.UiNodeId(3), Style = new Sdk.UiStyle { Shadows = [] } });
        Assert.NotNull(noShadow.Style.Shadows);
        Assert.Empty(noShadow.Style.Shadows.Items);
    }

    /// <summary>A timed animation is stage 2's duration and curve, its effect left unspecified.</summary>
    [Fact]
    public void ATimedAnimationIsADurationAndACurve()
    {
        var node = Written(new Sdk.UiNode
        {
            Id = new Sdk.UiNodeId(1),
            Animation = new Sdk.UiAnimation.Timed(TimeSpan.FromMilliseconds(250), Sdk.Curve.WayfireCircle),
            Animations = [new(Sdk.UiProperty.Layout, new Sdk.UiAnimation.Spring(0.5f, 0.85f)), new(Sdk.UiProperty.Color, new Sdk.UiAnimation.None())],
        });
        Assert.Equal(new W.AnimationSpec { DurationMs = 250, Curve = new W.Curve { Bezier = new W.CubicBezier { X1 = 0, Y1 = 0.544, X2 = 0.44, Y2 = 1 } } }, node.Animation.Timed);
        Assert.Equal(new W.UiSpring { Response = 0.5f, DampingFraction = 0.85f }, node.Animations[0].Animation.Spring);
        Assert.Equal(W.UiAnimation.KindOneofCase.None_, node.Animations[1].Animation.KindCase);
    }

    static readonly Sdk.UiStyle Button = new()
    {
        Width = new Sdk.UiLength.Px(17.5f),
        Height = new Sdk.UiLength.Px(17.5f),
        Margin = new Sdk.UiEdges(4, 4, 4, 4),
        BorderWidth = 1,
        BorderColor = new Sdk.UiColor(0x00000045),
        CornerRadius = 8.75f,
        Color = new Sdk.UiColor(0x00000022),
        Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0x9999A15C)),
    };

    // Wayfire's window shadow (m6-plan U6): #00000070, radius 60, 5 down.
    static readonly Sdk.UiList<Sdk.UiShadow> WindowShadow = [new Sdk.UiShadow { Color = new Sdk.UiColor(0x00000070), Radius = 60, OffsetY = 5 }];

    static Sdk.UiNode Glyph(uint id, Sdk.UiRole role, Sdk.UiIcon icon, Sdk.UiMask? present = null) => new()
    {
        Id = new Sdk.UiNodeId(id),
        Role = role,
        Content = new Sdk.UiContent.Icon(icon),
        Style = Button,
        Hover = new Sdk.UiStyle { Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0xBBBBC27A)) },
        Pressed = new Sdk.UiStyle { Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0x66666C7A)) },
        Present = present,
    };

    /// <summary>
    /// The tree of the wire fixture ui-declare-default (m6-plan 4.5, the default package's), in
    /// the SDK's types, with the SDK's structural ids of the default package's decoration. Its
    /// atoms are focused (bit 0) and maximized (bit 1).
    /// </summary>
    static Sdk.Command.UiDeclare DefaultTree => new(new Sdk.UiSlotId(1), 1, new Sdk.UiDecoration
    {
        Insets = new Sdk.UiInsets(28, 3, 3, 3),
        Space = new Sdk.UiStateSpace([new Sdk.UiAtom.State(Sdk.UiStateAtom.Focused), new Sdk.UiAtom.State(Sdk.UiStateAtom.Maximized)]),
        DefaultPackage = true,
        Root = new Sdk.UiNode
        {
            Id = new Sdk.UiNodeId(2642597665),
            Role = Sdk.UiRole.ResizeEdge,
            Style = new Sdk.UiStyle { Direction = Sdk.UiDirection.Column, Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0x222222AA)), Shadows = [] },
            Cases =
            [
                new Sdk.UiCase(Sdk.UiMask.Of(0), new Sdk.UiStyle { Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0x333333DD)), Shadows = WindowShadow }),
                new Sdk.UiCase(Sdk.UiMask.Of(1), new Sdk.UiStyle { Shadows = WindowShadow }),
                new Sdk.UiCase(Sdk.UiMask.Of(2), new Sdk.UiStyle { Fill = new Sdk.UiFill.Solid(new Sdk.UiColor(0x333333DD)) }),
            ],
            Animation = new Sdk.UiAnimation.Timed(TimeSpan.FromMilliseconds(100), null),
            Children =
            [
                new Sdk.UiNode
                {
                    Id = new Sdk.UiNodeId(2175086861),
                    Role = Sdk.UiRole.Title,
                    Style = new Sdk.UiStyle
                    {
                        Direction = Sdk.UiDirection.Row,
                        Height = new Sdk.UiLength.Px(25),
                        Margin = new Sdk.UiEdges(3, 3, 0, 3),
                        Padding = new Sdk.UiEdges(0, 4, 0, 4),
                        AlignItems = Sdk.UiAlign.Center,
                    },
                    Children =
                    [
                        new Sdk.UiNode
                        {
                            Id = new Sdk.UiNodeId(3790483703),
                            Content = new Sdk.UiContent.Text(new Sdk.UiText.WindowTitle()),
                            Style = new Sdk.UiStyle
                            {
                                Grow = 1,
                                Shrink = 64,
                                FontFamily = new Sdk.UiFontFamily.Generic(Sdk.UiGenericFamily.SansSerif),
                                FontSize = 20,
                                Color = new Sdk.UiColor(0xFFFFFFFF),
                                Overflow = Sdk.UiOverflow.Ellipsis,
                            },
                        },
                        Glyph(1667655456, Sdk.UiRole.Minimize, Sdk.UiIcon.Minimize),
                        Glyph(193749637, Sdk.UiRole.Maximize, Sdk.UiIcon.Maximize, Sdk.UiMask.Of(0, 1)),
                        Glyph(176972018, Sdk.UiRole.Maximize, Sdk.UiIcon.Restore, Sdk.UiMask.Of(2, 3)),
                        Glyph(1701210694, Sdk.UiRole.Close, Sdk.UiIcon.Close),
                    ],
                },
                new Sdk.UiNode { Id = new Sdk.UiNodeId(1906057067), Content = new Sdk.UiContent.ClientArea() },
            ],
        },
    });

    /// <summary>The SDK writes the fixture's default tree byte for byte as koke-policy wrote it (C-49's start; DefaultPackageTests builds it from the default package).</summary>
    [Fact]
    public void TheSdkWritesTheDefaultTreeOfTheFixturesAsKokePolicyDid()
    {
        var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier3", "ui-declare-default.json"))).RootElement;
        var frame = JsonParser.Default.Parse<W.FromPolicy>(fixture.GetProperty("frames")[0].GetRawText());
        var expected = frame.Commands.Commands_[1];
        var written = WireMapping.ToWire(DefaultTree);
        Assert.Equal(expected, written);
        Assert.Equal(expected.ToByteArray(), written.ToByteArray());
        // Two equal declarations are equal in the SDK's types too: the lists compare by their items.
        Assert.Equal(DefaultTree, DefaultTree);
        Assert.NotEqual(DefaultTree, DefaultTree with { Revision = 2 });
    }

    /// <summary>A refusal of stage 3 says why, and names the image or the slot.</summary>
    [Fact]
    public void ARefusalOfStage3IsReadWithItsReasonImageAndSlot()
    {
        var e = new W.Event
        {
            DeclarationsRefused = new W.DeclarationsRefused
            {
                Declarations =
                {
                    new W.RefusedDeclaration { Kind = W.DeclarationKind.Ui, Index = 2, Detail = "d", Reason = W.DeclarationRefusal.UnknownImage, Image = ByteString.CopyFrom(1, 2), Slot = new W.UiSlotId { Value = 4 } },
                    new W.RefusedDeclaration { Kind = W.DeclarationKind.Group, Index = 1, Detail = "g" },
                },
            },
        };
        var refused = Assert.IsType<Sdk.Event.DeclarationsRefused>(WireMapping.ToSdk(e)).Declarations;
        Assert.Equal(new Sdk.RefusedDeclaration(Sdk.DeclarationKind.Ui, 2, "d")
        {
            Reason = Sdk.DeclarationRefusal.UnknownImage,
            Image = new Sdk.UiImageKey([1, 2]),
            Slot = new Sdk.UiSlotId(4),
        }, refused[0]);
        Assert.Equal(new Sdk.RefusedDeclaration(Sdk.DeclarationKind.Group, 1, "g"), refused[1]);
    }
}
