// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Default;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using static Koke.Policy.Tests.Decorated;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// Text shadows in the SDK (m8-plan 3.1, the contract's stage 5): the helpers, a node's text
/// shadows with their hover override, focus cases and spring, the mix, the SDK's check of 4,
/// the style's fields, the wire both ways, the host's strip for a session below version 5,
/// and the default package, which declares none (the plan's Q1, recommendation (a)).
/// </summary>
public class TextShadowTests
{
    static readonly UiColor Ink = Colour.FromHex("#00000066"), White = Colour.White, Gold = Colour.FromHex("#FFC04080");

    static readonly UiList<UiTextShadow> Drop = TextShadow.Of(TextShadow.Drop(Ink, 3, offsetY: 1));
    static readonly UiList<UiTextShadow> Glow = TextShadow.Of(TextShadow.Glow(White, 8));

    static Node Plain(params Node[] above) => new Column { Children = [.. above, new ClientArea { Grow = 1 }] };

    static UiNode Title(UiDecoration decoration) => Only(decoration, n => n.Content is UiContent.Text { Value: UiText.WindowTitle });

    [Fact]
    public void TheHelpersMakeDropsGlowsAndOutlines()
    {
        Assert.Equal(new UiTextShadow { Color = Ink, Radius = 3, OffsetX = 1, OffsetY = 2 }, TextShadow.Drop(Ink, 3, 1, 2));
        Assert.Equal(new UiTextShadow { Color = Ink, Radius = 3, OffsetY = 1, Spread = 1 }, TextShadow.Drop(Ink, 3, offsetY: 1, spread: 1));
        Assert.Equal(new UiTextShadow { Color = White, Radius = 8, Spread = 2, Blend = UiBlend.Add }, TextShadow.Glow(White, 8, spread: 2));
        Assert.Equal(new UiTextShadow { Color = Gold, Radius = 0, Spread = 1.5f }, TextShadow.Outline(Gold, 1.5f));
        Assert.Equal([TextShadow.Outline(Gold, 1), TextShadow.Glow(White, 8)], TextShadow.Of(TextShadow.Outline(Gold, 1), TextShadow.Glow(White, 8)));
        Assert.Empty(TextShadow.Of());
    }

    [Fact]
    public void ATitlesTextShadowsFollowItsHoverAndSpring()
    {
        var decoration = Declared(new Lambda(_ => Plain(new WindowTitle
        {
            TextShadows = Prop.Look(n => n.Hovered ? Glow : Drop),
            Animations = { [Prop.TextShadows] = Spring.Smooth },
        })));
        var title = Title(decoration);
        Assert.Equal(new UiStyle { TextShadows = Drop }, title.Style);
        Assert.Equal(new UiStyle { TextShadows = Glow }, title.Hover);
        Assert.Null(title.Pressed);
        Assert.Equal([new UiPropertyAnimation(UiProperty.TextShadows, Spring.Smooth)], title.Animations);
    }

    /// <summary>
    /// The SDK declares text shadows where they are written: kokeWM gives a node without them its
    /// parent's (a title row's reach its labels), and an empty list stops them.
    /// </summary>
    [Fact]
    public void TextShadowsAreDeclaredWhereTheyAreWrittenAndAnEmptyListCancelsThem()
    {
        var decoration = Declared(new Lambda(_ => Plain(new Row
        {
            Role = UiRole.Title,
            TextShadows = Glow,
            Children = [new WindowTitle(), new Text("label") { TextShadows = TextShadow.Of() }],
        })));
        Assert.Equal(Glow, Only(decoration, n => n.Role == UiRole.Title).Style!.TextShadows);
        Assert.Null(Title(decoration).Style);
        var label = Text(decoration, "label").Style!.TextShadows;
        Assert.NotNull(label);
        Assert.Empty(label);
    }

    /// <summary>Text shadows that differ by the window's focus are the slot's cases, as any style field.</summary>
    [Fact]
    public void TextShadowsByFocusAreTheSlotsCases()
    {
        var decoration = Declared(new Lambda(s => Plain(new WindowTitle { TextShadows = s.Focused ? Glow : Drop })));
        Assert.Equal([State(UiStateAtom.Focused)], decoration.Space!.Atoms);
        var title = Title(decoration);
        Assert.Equal(new UiStyle { TextShadows = Glow }, title.Style);
        var unfocused = Assert.Single(title.Cases);
        Assert.Equal(UiMask.Of(0), unfocused.When);
        Assert.Equal(new UiStyle { TextShadows = Drop }, unfocused.Style);
    }

    /// <summary>Every property of a style is a field of the array the combinations are merged by, and comes back from it.</summary>
    [Fact]
    public void EveryStylePropertyIsAFieldOfTheStylesArray()
    {
        var properties = typeof(UiStyle).GetProperties(System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance).Select(p => p.Name).Order(StringComparer.Ordinal);
        Assert.Equal(properties, Enum.GetNames<StyleField>().Order(StringComparer.Ordinal));
        Assert.Equal(StyleFields.Count, Enum.GetValues<StyleField>().Length);
        var fields = StyleFields.Empty();
        fields[(int)StyleField.TextShadows] = Drop;
        Assert.Equal(new UiStyle { TextShadows = Drop }, StyleFields.Style(fields));
    }

    [Fact]
    public void AnInteractionMixesTheTextShadowsColors()
    {
        var decoration = Declared(new Lambda(_ => Plain(new WindowTitle
        {
            TextShadows = Glow,
            MixTextShadows = Interaction.Pointer.X.Map(-1, 1, 0.8, 1).Mix(Gold),
        })));
        Assert.Equal(
            [new UiBinding(UiBindTarget.TextShadowMix, UiInteraction.Pointer, UiInputComponent.X, [new UiStage.Map(-1, 1, 0.8f, 1)]) { MixTo = Gold }],
            Title(decoration).Bindings);
    }

    [Fact]
    public void TheSdkChecksTheTextShadowsCount()
    {
        static UiTextShadow S(int radius) => TextShadow.Drop(Ink, radius);
        // Four text shadows and four box shadows are a node's own each.
        Declared(new Lambda(_ => Plain(new WindowTitle
        {
            TextShadows = TextShadow.Of(S(1), S(2), S(3), S(4)),
            Shadows = Shadow.Of(Shadow.Drop(Ink, 1), Shadow.Drop(Ink, 2), Shadow.Drop(Ink, 3), Shadow.Drop(Ink, 4)),
        })));
        var e = Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new WindowTitle { TextShadows = TextShadow.Of(S(1), S(2), S(3), S(4), S(5)) }))));
        Assert.Contains("4 text shadows", e.Message);
        // An override is checked too.
        Assert.Throws<DecorationException>(() => Declared(new Lambda(_ => Plain(new WindowTitle
        {
            TextShadows = Prop.Look(n => n.Pressed ? TextShadow.Of(S(1), S(2), S(3), S(4), S(5)) : TextShadow.Of()),
        }))));
    }

    static W.UiNode Written(UiNode node) =>
        WireMapping.ToWire(new Command.UiPatch(new UiSlotId(1), 1, [new UiOp.Replace(node)])).UiPatch.Ops[0].Replace;

    [Fact]
    public void TheWireCarriesTextShadowsPresentAndEmpty()
    {
        var node = Written(new UiNode
        {
            Id = new UiNodeId(2),
            Content = new UiContent.Text(new UiText.WindowTitle()),
            Style = new UiStyle { TextShadows = TextShadow.Of(TextShadow.Drop(Ink, 3, 1, 2, 0.5f), TextShadow.Glow(White, 8)) },
            Hover = new UiStyle { TextShadows = TextShadow.Of() },
        });
        Assert.Equal(
            new W.UiTextShadows
            {
                Items =
                {
                    new W.UiTextShadow { Color = Ink.Rgba, Radius = 3, OffsetX = 1, OffsetY = 2, Spread = 0.5f },
                    new W.UiTextShadow { Color = White.Rgba, Radius = 8, Blend = W.UiBlend.Add },
                },
            },
            node.Style.TextShadows);
        Assert.False(node.Style.TextShadows.Items[0].HasBlend);
        Assert.NotNull(node.Hover.TextShadows);
        Assert.Empty(node.Hover.TextShadows.Items);
        Assert.Null(Written(new UiNode { Id = new UiNodeId(3), Style = new UiStyle { Opacity = 1 } }).Style.TextShadows);
    }

    /// <summary>The text-shadows fixture's commands (m8-stage5-freeze 4) are the SDK's to write: read as the SDK's, they are written back as they were.</summary>
    [Fact]
    public void TheTextShadowFixturesUiCommandsAreTheSdksToWrite()
    {
        var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier5", "text-shadows.json"))).RootElement;
        var commands = fixture.GetProperty("frames").EnumerateArray()
            .SelectMany(f => JsonParser.Default.Parse<W.FromPolicy>(f.GetRawText()).Commands.Commands_)
            .ToList();
        Assert.Equal(2, commands.Count);
        foreach (var command in commands)
        {
            Assert.Equal(5u, TierGate.VersionOf(command));
            Assert.Equal(command, WireMapping.ToWire(UiWireReading.ToSdk(command)));
        }
    }

    /// <summary>
    /// A session of version 4 gets a decoration with text shadows without them (its other
    /// parts as they are: a hover, an animation of another property), the host warning once.
    /// </summary>
    [Fact]
    public void ASessionBelowVersion5GetsTheDecorationWithoutItsTextShadowsWarnedOnce()
    {
        var declared = Declare(Set(Stage3(), new Lambda(_ => Plain(new WindowTitle
        {
            Colour = Look(n => n.Hovered ? White : Ink),
            TextShadows = Prop.Look(n => n.Hovered ? Glow : Drop),
            MixTextShadows = Interaction.Pointer.X.Mix(Gold),
            Animations = { [Prop.TextShadows] = Spring.Smooth, [Prop.Colour] = Spring.Snappy },
        }))).Open(World()));
        var wire = WireMapping.ToWire(declared);
        Assert.Equal(5u, TierGate.VersionOf(wire));
        var log = new StringWriter();
        var gate = new TierGate(4, log, "host");
        var sent = Assert.Single(gate.Commands([wire]));
        Assert.Equal(3u, TierGate.VersionOf(sent));
        var title = sent.UiDeclare.Decoration.Root.Children[0];
        Assert.Null(title.Style?.TextShadows);
        Assert.Null(title.Hover.TextShadows);
        Assert.True(title.Hover.HasColor);
        Assert.Equal([W.UiProperty.Color], title.Animations.Select(a => a.Property));
        Assert.Empty(title.Bindings);
        Assert.Single(gate.Commands([wire]));
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        Assert.Equal([wire], new TierGate(5, TextWriter.Null, "host").Commands([wire]));
    }

    static Prop<T> Look<T>(Func<NodeState, T> look) => Prop.Look(look);

    static IEnumerable<UiStyle?> Styles(UiNode node) => [node.Style, node.Hover, node.Pressed, .. node.Cases.Select(c => c.Style)];

    /// <summary>
    /// The default package declares no text shadow (the plan's Q1, recommendation (a)).
    /// </summary>
    [Fact]
    public void TheDefaultPackageDeclaresNoTextShadow()
    {
        var context = new PolicyContext { ProtocolVersion = 5, Log = TextWriter.Null };
        var declared = Declare(new PolicyBuilder(context).Decorate(new DefaultDecoration()).Build().Connected(Tier2SdkTests.TwoOutputs()));
        Assert.DoesNotContain(Nodes(declared.Decoration!.Root).SelectMany(Styles), s => s?.TextShadows is not null);
        var policy = Declare(DefaultPolicy.Create(new PolicyContext { ProtocolVersion = 5, Log = TextWriter.Null }).Connected(Tier2SdkTests.TwoOutputs()));
        Assert.Equal(declared.Decoration, policy.Decoration);
    }
}
