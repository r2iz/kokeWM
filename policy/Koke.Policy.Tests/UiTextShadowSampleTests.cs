// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The text shadow sample <c>policy/samples/ui-text-shadow</c> (m8-plan 3.1), as the launcher
/// serves it: it compiles against the SDK and the default package; on a connection of stage 5 it
/// declares its title bar (the title's glow, dimmer without the focus, mixed toward gold by the
/// pointer and springing; the app id's outline; no text shadow on the buttons' glyphs) and the
/// default package's last; on one of stage 4 the host sends the same bar without its text
/// shadows, their mix and their spring, saying so once.
/// </summary>
public class UiTextShadowSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Name = "koke-policy-test";

    static string SampleDirectory => Path.Combine(AppContext.BaseDirectory, "samples", "ui-text-shadow");

    static W.World WireWorld => new()
    {
        Serial = 1,
        KeyboardOwnerKind = W.OwnerKind.None,
        Windows = { new W.WindowInfo { Id = new W.PolicyWindowId { Index = 1, Generation = 1 }, AppId = "foot", Title = "notes", Rect = Worlds.R(0, 0, 400, 300), State = W.WindowState.Normal } },
    };

    sealed class Nothing : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Run([]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }

    static List<W.UiNode> Nodes(W.UiNode node) => [node, .. node.Children.SelectMany(Nodes)];

    static IEnumerable<W.UiStyle?> Styles(W.UiNode node) => [node.Style, node.Hover, node.Pressed, .. node.Cases.Select(c => c.Style)];

    static W.UiNode TextOf(List<W.UiNode> nodes, W.UiText.KindOneofCase kind) =>
        Assert.Single(nodes, n => n.Content?.KindCase == W.UiContent.KindOneofCase.Text && n.Content.Text.KindCase == kind);

    /// <summary>The sample's declarations when a kokeWM of stage <paramref name="version"/> starts it, and what the host logged.</summary>
    async Task<(List<W.UiDeclare> Opening, string Log)> Served(uint version)
    {
        var source = SourceSet.Read(SampleDirectory);
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        var log = new StringWriter();
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), log, Name, long.MaxValue);
        serving.See(WireWorld);
        var opening = serving.Start(version, new PolicyImage(source, result.Assembly!))
            .SelectMany(f => f.Commands?.Commands_ ?? []).Where(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).Select(c => c.UiDeclare).ToList();
        return (opening, log.ToString());
    }

    [Fact]
    public async Task TheSampleDeclaresItsGlowingTitleAndTheDefaultPackageLast()
    {
        var (opening, log) = await Served(5);
        Assert.Equal([1u, 2u], opening.Select(d => d.Slot.Value));
        Assert.DoesNotContain("cannot be declared", log);
        Assert.DoesNotContain("parts of version 5", log);
        var bar = opening[0].Decoration;
        Assert.Null(bar.Match);
        Assert.Equal(5u, TierGate.VersionOf(new W.Command { UiDeclare = opening[0] }));
        var nodes = Nodes(bar.Root);

        // The title glows (added light, reaching 8 px), dimmer without the focus (a case of the slot).
        var title = TextOf(nodes, W.UiText.KindOneofCase.WindowTitle);
        var glow = Assert.Single(title.Style.TextShadows.Items);
        Assert.Equal(8f, glow.Radius);
        Assert.Equal(W.UiBlend.Add, glow.Blend);
        Assert.Contains(bar.Space.Atoms, a => a.State == W.UiStateAtom.Focused);
        var unfocused = Assert.Single(title.Cases, c => c.Style.TextShadows is not null);
        Assert.NotEqual(glow.Color, Assert.Single(unfocused.Style.TextShadows.Items).Color);
        // The pointer mixes it toward gold, and its color springs.
        var mix = Assert.Single(title.Bindings);
        Assert.Equal((W.UiBindTarget.TextShadowMix, W.UiInteraction.Pointer, 0xFFC040FFu), (mix.Target, mix.Source, mix.MixTo));
        Assert.Contains(title.Animations, a => a.Property == W.UiProperty.TextShadows);

        // The app id's label has an outline 1 px wide; the buttons' glyphs (minimize, maximize
        // and restore, present apart, close) have no text shadow.
        var label = TextOf(nodes, W.UiText.KindOneofCase.WindowAppId);
        Assert.Equal(new W.UiTextShadow { Color = 0x000000C0, Spread = 1 }, Assert.Single(label.Style.TextShadows.Items));
        var icons = nodes.Where(n => n.Content?.KindCase == W.UiContent.KindOneofCase.Icon).ToList();
        Assert.Equal(4, icons.Count);
        Assert.DoesNotContain(icons.SelectMany(Styles), s => s?.TextShadows is not null);
        Assert.Single(nodes, n => n.Content?.KindCase == W.UiContent.KindOneofCase.ClientArea);

        // The default package's stage 5 decoration comes last.
        var fallback = opening[1].Decoration;
        Assert.True(fallback.DefaultPackage);
        DefaultPackageTests.AssertWindowIconBeforeTitle(fallback, Assert.Single(fallback.Root.Children, n => n.Role == W.UiRole.Title));
    }

    [Fact]
    public async Task OnStage4TheHostSendsTheBarWithoutItsTextShadowsSayingSoOnce()
    {
        var (opening, log) = await Served(4);
        Assert.Equal([1u, 2u], opening.Select(d => d.Slot.Value));
        Assert.Equal(3u, TierGate.VersionOf(new W.Command { UiDeclare = opening[0] }));
        var nodes = Nodes(opening[0].Decoration.Root);
        Assert.DoesNotContain(nodes.SelectMany(Styles), s => s?.TextShadows is not null);
        Assert.DoesNotContain(nodes.SelectMany(n => n.Bindings), b => b.Target == W.UiBindTarget.TextShadowMix);
        Assert.DoesNotContain(nodes.SelectMany(n => n.Animations), a => a.Property == W.UiProperty.TextShadows);
        // The rest of the bar is there: the title, its focus case, the buttons' hover.
        var title = TextOf(nodes, W.UiText.KindOneofCase.WindowTitle);
        Assert.NotEmpty(title.Cases);
        Assert.Equal(3, nodes.Count(n => n.Hover is not null));
        Assert.Single(log.Split('\n'), l => l.Contains("parts of version 5"));
        Assert.Equal(DefaultPackageTests.FixtureDeclaration().UiDeclare.Decoration, opening[1].Decoration);
    }
}
