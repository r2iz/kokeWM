// SPDX-License-Identifier: GPL-3.0-or-later
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Default;
using Koke.Policy.Defaults;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// kokeWM's default package (m6-plan K6, C-49; ADR-031 decision 41): its decoration is the tree of
/// m6-plan 4.5 written with Build, which the SDK declares byte for byte as the wire fixture
/// ui-declare-default (the declaration kokeWM's tests read without .NET), marked as the default
/// package's and matching every window; the default policy declares it as its one decoration from
/// stage 3 on, and nothing before.
/// </summary>
public class DefaultPackageTests
{
    // A connection of its own each (its revisions start at 1).
    static PolicyContext Stage3 => new() { ProtocolVersion = 3, Log = TextWriter.Null };

    /// <summary>The fixture's declaration command (after its ResetDeclarations).</summary>
    internal static W.Command FixtureDeclaration()
    {
        var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier3", "ui-declare-default.json"))).RootElement;
        var frame = JsonParser.Default.Parse<W.FromPolicy>(fixture.GetProperty("frames")[0].GetRawText());
        return frame.Commands.Commands_.Single(c => c.KindCase == W.Command.KindOneofCase.UiDeclare);
    }

    static Command.UiDeclare Declared(IPolicy policy) =>
        Assert.Single(policy.Connected(Tier2SdkTests.TwoOutputs()).OfType<Command.UiDeclare>());

    [Fact]
    public void TheDefaultDecorationIsTheFixturesDeclarationByteForByte()
    {
        var declared = Declared(new PolicyBuilder(Stage3).Decorate(new DefaultDecoration()).Build());
        var written = WireMapping.ToWire(declared);
        var expected = FixtureDeclaration();
        Assert.Equal(expected, written);
        Assert.Equal(expected.ToByteArray(), written.ToByteArray());
    }

    [Fact]
    public void TheDefaultDecorationAddsTheWindowIconAtStage5()
    {
        var stage4 = new PolicyContext { ProtocolVersion = 4, Log = TextWriter.Null };
        Assert.Equal(FixtureDeclaration().ToByteArray(), WireMapping.ToWire(Declared(DefaultPolicy.Create(stage4))).ToByteArray());

        var stage5 = new PolicyContext { ProtocolVersion = 5, Log = TextWriter.Null };
        var command = WireMapping.ToWire(Declared(DefaultPolicy.Create(stage5)));
        var decoration = command.UiDeclare.Decoration;
        Assert.Equal(5u, TierGate.VersionOf(command));
        Assert.Null(decoration.RebuildOn);
        var bar = Assert.Single(decoration.Root.Children, n => n.Role == W.UiRole.Title);
        var icon = AssertWindowIconBeforeTitle(decoration, bar);
        Assert.Equal(16, icon.Style.Width.Px);
        Assert.Equal(16, icon.Style.Height.Px);
        Assert.True(icon.Style.Margin.Right > 0);
    }

    internal static W.UiNode AssertWindowIconBeforeTitle(W.UiDecoration decoration, W.UiNode bar)
    {
        var icon = bar.Children[0];
        Assert.Equal(W.UiContent.KindOneofCase.WindowAppIcon, icon.Content?.KindCase);
        Assert.Empty(icon.Children);
        Assert.Equal(W.UiText.KindOneofCase.WindowTitle, bar.Children[1].Content?.Text?.KindCase);
        var atoms = decoration.Space.Atoms;
        int iconBit = 1 << atoms.IndexOf(Assert.Single(atoms, a => a.State == W.UiStateAtom.HasIcon));
        var present = icon.Present.Bits;
        Assert.Equal(32, present.Length);
        for (int combination = 0; combination < 1 << atoms.Count; combination++)
            Assert.Equal((combination & iconBit) != 0, (present[combination / 8] & (1 << (combination % 8))) != 0);
        return icon;
    }

    [Fact]
    public void TheDefaultDecorationIsTheDefaultPackagesAndMatchesEveryWindow()
    {
        var decoration = new DefaultDecoration();
        Assert.True(decoration.DefaultPackage);
        Assert.Null(decoration.Match);
        var declared = Declared(new PolicyBuilder(Stage3).Decorate(decoration).Build()).Decoration!;
        Assert.True(declared.DefaultPackage);
        Assert.Null(declared.Match);
    }

    /// <summary>The default policy of stage 3 declares the default package's decoration, as its one (and so last) slot.</summary>
    [Fact]
    public void TheDefaultPolicyOfStage3DeclaresTheDefaultPackage()
    {
        var declared = Declared(DefaultPolicy.Create(Stage3));
        Assert.Equal(new UiSlotId(1), declared.Slot);
        Assert.Equal(FixtureDeclaration().UiDeclare.Decoration, WireMapping.ToWire(declared).UiDeclare.Decoration);
    }

    /// <summary>Before stage 3 the default policy declares no decoration, and says nothing of it.</summary>
    [Theory]
    [InlineData(1u)]
    [InlineData(2u)]
    public void BeforeStage3TheDefaultPolicyDeclaresNoDecoration(uint stage)
    {
        var log = new StringWriter();
        var policy = DefaultPolicy.Create(new PolicyContext { ProtocolVersion = stage, Log = log });
        Assert.Empty(policy.Connected(Tier2SdkTests.TwoOutputs()).OfType<Command.UiDeclare>());
        Assert.DoesNotContain("decorations", log.ToString());
    }
}
