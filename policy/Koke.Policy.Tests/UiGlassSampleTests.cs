// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The glass sample <c>policy/samples/ui-decoration-glass</c> (m6-plan K6, s11-glass), as the
/// launcher serves it: it compiles against the SDK and the default package, starts on a connection
/// of stage 3, and declares its glass decoration for every window (glass under the client, springs,
/// insets by the window's state, a button driven by the pointer) and the default package's last.
/// </summary>
public class UiGlassSampleTests(CompilerFixture shared) : IClassFixture<CompilerFixture>
{
    const string Name = "koke-policy-test";

    static string SampleDirectory => Path.Combine(AppContext.BaseDirectory, "samples", "ui-decoration-glass");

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

    [Theory]
    [InlineData(3u)]
    [InlineData(4u)]
    [InlineData(5u)]
    public async Task TheGlassSampleDeclaresItsGlassAndTheDefaultPackageLast(uint stage)
    {
        var file = Path.Combine(SampleDirectory, "UiDecorationGlass.cs");
        Assert.True(File.Exists(file), $"the glass sample is {file}");
        var text = File.ReadAllText(file);
        Assert.Contains("namespace Koke.Samples.UiDecorationGlass;", text);
        Assert.Contains("public sealed class Glass : DecorationComponent", text);
        using var dir = new TempDir();
        var source = SourceSet.Read(SampleDirectory);
        var result = await shared.Compiler.CompileAsync(source);
        Assert.Empty(result.Diagnostics);
        var log = new StringWriter();
        var serving = new GenerationalPolicy(_ => new Nothing(), new GenerationLoader(), null, new ManualClock(), log, Name, long.MaxValue);
        serving.See(WireWorld);
        var opening = serving.Start(stage, new PolicyImage(source, result.Assembly!))
            .SelectMany(f => f.Commands?.Commands_ ?? []).Where(c => c.KindCase == W.Command.KindOneofCase.UiDeclare).Select(c => c.UiDeclare).ToList();
        Assert.Equal([1u, 2u], opening.Select(d => d.Slot.Value));
        Assert.DoesNotContain("cannot be declared", log.ToString());

        // The glass: every window's, under the client, blurred and tinted, springing between states.
        var glass = opening[0].Decoration;
        Assert.Null(glass.Match);
        Assert.False(glass.DefaultPackage);
        var root = glass.Root;
        Assert.True(root.Style.Backdrop.BlurRadius > 0);
        Assert.False(root.Style.Backdrop.HasUnderClient);
        Assert.Equal(W.UiAnimation.KindOneofCase.Spring, root.Animation.KindCase);
        // Its frame follows the focus without a rebuild, and its insets the maximized and snapped states.
        Assert.Contains(glass.Space.Atoms, a => a.State == W.UiStateAtom.Focused);
        Assert.NotEmpty(root.Cases);
        Assert.NotEmpty(glass.InsetsCases);
        Assert.Contains(glass.Space.Atoms, a => a.State == W.UiStateAtom.Maximized);
        // A button the pointer drives (springing back after), and one that glows on hover.
        var nodes = Nodes(root);
        Assert.Contains(nodes, n => n.Bindings.Count > 0);
        Assert.Contains(nodes, n => n.Hover?.Shadows is not null);
        Assert.Single(nodes, n => n.Content?.KindCase == W.UiContent.KindOneofCase.ClientArea);

        // The default package's, last, as the fixture has it.
        var fallback = opening[1].Decoration;
        Assert.True(fallback.DefaultPackage);
        if (stage < 5)
        {
            Assert.DoesNotContain(nodes, n => n.Content?.KindCase == W.UiContent.KindOneofCase.WindowAppIcon);
            Assert.Equal(DefaultPackageTests.FixtureDeclaration().UiDeclare.Decoration, fallback);
        }
        else
            foreach (var decoration in new[] { glass, fallback })
                DefaultPackageTests.AssertWindowIconBeforeTitle(decoration, Assert.Single(decoration.Root.Children, n => n.Role == W.UiRole.Title));
    }
}
