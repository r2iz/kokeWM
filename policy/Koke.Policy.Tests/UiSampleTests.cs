// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The runnable UI sample <c>policy/samples/ui-decoration</c> (m6-plan K4, PR-29), as the launcher
/// serves it: it compiles against the SDK alone, starts on a connection of stage 3 or 4 and declares its
/// two decorations, hot-reloads (each save declared whole again on the same connection: new
/// revisions, the same ids), answers a rebuild of its title, runs its click, and its Wayfire
/// decoration is the built-in tree's declaration (m6-stage3-freeze 4's fixture 3, but for ids
/// and the default package's mark).
/// </summary>
public class UiSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Name = "koke-policy-test";

    static string SampleDirectory => Path.Combine(AppContext.BaseDirectory, "samples", "ui-decoration");

    static W.PolicyWindowId Badged => new() { Index = 1, Generation = 1 };

    static W.World WireWorld(string title) => new()
    {
        Serial = 1,
        KeyboardOwnerKind = W.OwnerKind.None,
        Windows = { new W.WindowInfo { Id = Badged, AppId = "kokewm-ui-sample", Title = title, Rect = Worlds.R(0, 0, 400, 300), State = W.WindowState.Normal } },
    };

    sealed class Nothing : IPolicy
    {
        public Decision Decide(World world, Request request) => new(new Reply.Run([]));

        public IReadOnlyList<Command> Notify(World world, Event e) => [];
    }

    async Task<PolicyImage> Compile(TempDir dir, string version, Func<string, string>? edit = null)
    {
        var path = dir.Sub(version);
        Directory.CreateDirectory(path);
        foreach (var file in Directory.GetFiles(SampleDirectory, "*.cs"))
            File.WriteAllText(Path.Combine(path, Path.GetFileName(file)), (edit ?? (t => t))(File.ReadAllText(file)));
        var source = SourceSet.Read(path);
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        return new PolicyImage(source, result.Assembly!);
    }

    static List<W.UiDeclare> Declares(IEnumerable<W.FromPolicy> frames) =>
        [.. frames.SelectMany(f => f.Commands?.Commands_ ?? []).Where(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).Select(c => c.UiDeclare)];

    static List<W.UiNode> Nodes(W.UiNode node) => [node, .. node.Children.SelectMany(Nodes)];

    // The decoration with its ids numbered 1 on, in the order of a walk from the root (the
    // structural ids start from the decoration's class name, which is the default package's in the
    // fixture).
    static W.UiDecoration Numbered(W.UiDecoration decoration)
    {
        var copy = decoration.Clone();
        uint next = 1;
        foreach (var node in Nodes(copy.Root)) node.Id = new W.UiNodeId { Value = next++ };
        return copy;
    }

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    public async Task TheSampleCompilesStartsAndHotReloads(uint stage)
    {
        using var dir = new TempDir();
        var first = await Compile(dir, "first");
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), TextWriter.Null, Name, long.MaxValue);
        serving.See(WireWorld("notes"));
        var opening = Declares(serving.Start(stage, first));
        Assert.Equal([1u, 2u], opening.Select(d => d.Slot.Value));
        Assert.Equal(2, opening.Select(d => d.Revision).Distinct().Count());
        var flagged = opening[0].Decoration;
        Assert.Equal("kokewm-ui-sample", flagged.Match.AppId);
        Assert.True(flagged.RebuildOn.Title);
        Assert.Equal(2, flagged.Space.Atoms.Count);

        // The Wayfire decoration is the built-in tree's.
        var fixture = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier3", "ui-declare-default.json"));
        var frame = System.Text.Json.JsonDocument.Parse(fixture).RootElement.GetProperty("frames")[0];
        var builtin = JsonParser.Default.Parse<W.FromPolicy>(frame.GetRawText()).Commands.Commands_
            .Single(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).UiDeclare.Decoration;
        builtin.DefaultPackage = false;
        Assert.Equal(Numbered(builtin), Numbered(opening[1].Decoration));

        // A click on its close button closes the window; a rebuild of the title answers with its patch.
        var close = Nodes(flagged.Root).Single(n => n.Role == W.UiRole.Custom);
        var clicked = serving.Notify(new W.Event { Ui = new W.UiEvent { Slot = opening[0].Slot, Window = Badged, Node = close.Id, Kind = W.UiEventKind.Click, Button = 272, Revision = opening[0].Revision } });
        Assert.Equal(W.Command.KindOneofCase.Close, Assert.Single(Assert.Single(clicked).Commands.Commands_).KindCase);
        serving.See(WireWorld("[!] the build broke"));
        var answer = Assert.Single(Assert.Single(serving.Notify(new W.Event
        {
            UiState = new W.UiStateNotice { Slot = opening[0].Slot, Window = Badged, Revision = opening[0].Revision, RebuildId = 4 },
        })).Commands.Commands_).UiPatch;
        Assert.Equal(Badged, answer.Window);
        Assert.Equal(4u, answer.RebuildId);
        var badge = Assert.Single(answer.Ops).Insert;
        Assert.Equal("!", badge.Node.Content.Text.Literal);

        // A save: the next generation declares both slots whole again, with new revisions and the same ids.
        var second = await Compile(dir, "second", text => text.Replace("#222222AA", "#112233AA"));
        var reloaded = serving.Swap(second);
        Assert.Equal(W.Command.KindOneofCase.ResetDeclarations, reloaded.Single().Commands.Commands_[0].KindCase);
        var again = Declares(reloaded);
        Assert.Equal([1u, 2u], again.Select(d => d.Slot.Value));
        Assert.Empty(again.Select(d => d.Revision).Intersect(opening.Select(d => d.Revision)));
        Assert.Equal(Nodes(opening[1].Decoration.Root).Select(n => n.Id.Value), Nodes(again[1].Decoration.Root).Select(n => n.Id.Value));
        Assert.Equal(0x112233AAu, again[1].Decoration.Root.Style.Fill.Solid);
        // The first generation's click no longer reaches a callback.
        Assert.Empty(serving.Notify(new W.Event { Ui = new W.UiEvent { Slot = opening[0].Slot, Window = Badged, Node = close.Id, Kind = W.UiEventKind.Click, Button = 272, Revision = opening[0].Revision } }));
    }

    [Fact]
    public async Task BothTitleBarsShowTheWindowIconAtStage5()
    {
        using var dir = new TempDir();
        var image = await Compile(dir, "stage5");
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), TextWriter.Null, Name, long.MaxValue);
        serving.See(WireWorld("notes"));
        var opening = Declares(serving.Start(5, image));
        Assert.Collection(opening,
            flagged => DefaultPackageTests.AssertWindowIconBeforeTitle(flagged.Decoration, Assert.Single(flagged.Decoration.Root.Children, n => n.Role == W.UiRole.Move)),
            wayfire => DefaultPackageTests.AssertWindowIconBeforeTitle(wayfire.Decoration, Assert.Single(wayfire.Decoration.Root.Children, n => n.Role == W.UiRole.Title)));
    }
}
