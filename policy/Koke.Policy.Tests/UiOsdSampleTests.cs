// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The on-screen display sample <c>policy/samples/ui-osd</c> (ADR-047), as the launcher serves it:
/// it compiles against the SDK alone, opens with no overlay, and shows the level a message says; what
/// it shows is the frame <c>testdata/tier8/osd-sample.frames</c>, which koke-policy takes
/// (tests/tier8.rs).
/// </summary>
public class UiOsdSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    sealed class Nothing : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Run([]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }

    async Task<PolicyImage> Compile()
    {
        var source = SourceSet.Read(Path.Combine(AppContext.BaseDirectory, "samples", "ui-osd"));
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        return new PolicyImage(source, result.Assembly!);
    }

    static readonly W.World World = new() { Serial = 1, KeyboardOwnerKind = W.OwnerKind.None };

    async Task<GenerationalPolicy> Serving(uint version)
    {
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), TextWriter.Null, "host", long.MaxValue);
        serving.See(World);
        Assert.Empty(Shown(serving.Start(version, await Compile())));
        return serving;
    }

    static List<W.ShowOverlay> Shown(IEnumerable<W.FromPolicy> frames) =>
        [.. frames.SelectMany(f => f.Commands?.Commands_ ?? []).Where(c => c.KindCase == W.Command.KindOneofCase.ShowOverlay).Select(c => c.ShowOverlay)];

    static List<W.ShowOverlay> Told(GenerationalPolicy serving, string name, string body) =>
        Shown(serving.Notify(new W.Event { Message = new W.PolicyMessage { Name = name, Body = body } }));

    static IEnumerable<W.UiNode> Nodes(W.UiNode node) => [node, .. node.Children.SelectMany(Nodes)];

    static List<string> Texts(W.ShowOverlay shown) => [.. Nodes(shown.Tree).Where(n => n.Content?.Text is not null).Select(n => n.Content.Text.Literal)];

    static W.UiNode Bar(W.ShowOverlay shown) => Assert.Single(Nodes(shown.Tree), n => n.Animation is not null);

    static string Fixture([CallerFilePath] string here = "") =>
        Path.Combine(Path.GetDirectoryName(here)!, "..", "..", "proto", "kokewm", "policy", "v1", "testdata", "tier8", "osd-sample.frames");

    [Fact]
    public async Task AMessageShowsItsLevelWhereTheLastOneWas()
    {
        var serving = await Serving(8);
        var quiet = Assert.Single(Told(serving, "volume", "42"));
        var muted = Assert.Single(Told(serving, "volume", "57 [MUTED]"));
        var loud = Assert.Single(Told(serving, "volume", "130%"));
        var light = Assert.Single(Told(serving, "brightness", "80%\n"));
        W.ShowOverlay[] all = [quiet, muted, loud, light];
        Assert.All(all, s => Assert.Equal((1u, W.OverlayAnchor.Bottom, 0u), (s.Id.Value, s.Anchor, s.DurationMs)));
        Assert.Equal([["音量", "42%"], ["音量", "消音"], ["音量", "130%"], ["明るさ", "80%"]], all.Select(Texts));
        Assert.Equal([0.42f, 0.57f, 1f, 0.8f], all.Select(s => Bar(s).Style.Width.Fraction));
        Assert.Equal(Bar(quiet).Id, Bar(loud).Id);
        Assert.NotEqual(Bar(quiet).Id, Bar(light).Id);

        var frames = FrameBytes.Of([.. all.Select(s => new W.FromPolicy { Commands = new W.Commands { Commands_ = { new W.Command { ShowOverlay = s } } } })]);
        if (Environment.GetEnvironmentVariable("KOKE_REGEN") == "1") File.WriteAllBytes(Fixture(), frames);
        else Assert.Equal(File.ReadAllBytes(Path.Combine(AppContext.BaseDirectory, "tier8", "osd-sample.frames")), frames);
    }

    [Theory]
    [InlineData("volume", "")]
    [InlineData("volume", "loud")]
    [InlineData("volume", "NaN")]
    [InlineData("volume", "42 43")]
    [InlineData("volume", "42 muted now")]
    [InlineData("note", "42")]
    public async Task WhatIsNoLevelShowsNothing(string name, string body)
    {
        Assert.Empty(Told(await Serving(8), name, body));
    }

    [Fact]
    public async Task OnAConnectionOfStage7TheSampleShowsNothing()
    {
        Assert.Empty(Told(await Serving(7), "volume", "42"));
    }
}
