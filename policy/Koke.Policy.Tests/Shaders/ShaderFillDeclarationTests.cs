// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.Tests.Shaders;

using static Koke.Policy.Tests.Decorated;

/// <summary>
/// G6: the shaders a decoration's fills draw with (<see cref="Shader.Fill"/> in its <c>Build</c>)
/// are declared by the SDK, as an effect's are: once a generation (stage 4), before the
/// declaration that names them; again, with the declaration, after kokeWM's UNKNOWN_SHADER; never
/// to a session before stage 4.
/// </summary>
public class ShaderFillDeclarationTests
{
    static PolicyContext Stage4(UiSession? session = null) => new() { ProtocolVersion = 4, Log = TextWriter.Null, Ui = session ?? new UiSession() };

    static Shader Fill() => Shader.FromSpirv(ShaderTests.Words(11), ShaderKind.UiFill);

    sealed class Shaded(Shader shader) : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column
        {
            Children = [new Box { Key = "bar", Fill = shader.Fill([0.5f]) }, new ClientArea()],
        };
    }

    [Fact]
    public void AFillsShaderIsSentOnceAConnectionBeforeTheDeclarationThatNamesIt()
    {
        var shader = Fill();
        var session = new UiSession();
        var opening = Set(Stage4(session), new Shaded(shader)).Open(World());
        Assert.Equal(2, opening.Count);
        Assert.Equal(new Command.DeclareShader(shader), opening[0]);
        Assert.IsType<Command.UiDeclare>(opening[1]);
        // The set alone, on the same session, sends it once (a policy's opening forgets the marks first).
        Assert.IsType<Command.UiDeclare>(Assert.Single(Set(Stage4(session), new Shaded(shader)).Open(World())));
        // Before stage 4 nothing of it is sent (the host leaves the fill out too).
        Assert.Empty(Set(Stage3(), new Shaded(shader)).Open(World()).OfType<Command.DeclareShader>());
    }

    sealed class ByTitle(Shader slots, Shader editors) : DecorationComponent
    {
        protected override Node Build(DecorationState state) => new Column
        {
            Children = [new Box { Key = "bar", Fill = (state.Title.StartsWith("vim") ? editors : slots).Fill([0.5f]) }, new ClientArea()],
        };
    }

    /// <summary>
    /// The final freeze's A2 (J-7498): kokeWM forgets at each ResetDeclarations the shaders the
    /// declarations do not name, a fill only a window's patch names among them (a window's patch
    /// is not refused for an unknown key: it draws its fallback). So each generation of the
    /// connection sends a window's fill shader again, before the patch that names it.
    /// </summary>
    [Fact]
    public void AWindowsFillShaderIsSentAgainInEachGeneration()
    {
        var (slots, editors) = (Shader.FromSpirv(ShaderTests.Words(12), ShaderKind.UiFill), Shader.FromSpirv(ShaderTests.Words(13), ShaderKind.UiFill));
        var session = new UiSession();
        var world = World(title: "vim notes");
        List<int> sent = [];
        for (int generation = 0; generation < 2; generation++)
        {
            var policy = new PolicyBuilder(Stage4(session)).Decorate(new ByTitle(slots, editors)).Build();
            var declared = Declare(policy.Connected(world));
            var answer = policy.Notify(world, new Event.UiStateNotice(declared.Slot, Window1, [], declared.Revision, 1));
            Assert.Equal(Window1, Assert.IsType<Command.UiPatch>(answer[^1]).Window);
            sent.Add(answer.Count(c => c == new Command.DeclareShader(editors)));
        }
        Assert.Equal([1, 1], sent);
    }

    [Fact]
    public void AnUnknownShaderSendsTheShaderAndTheDeclarationAgainOnce()
    {
        var shader = Fill();
        var set = Set(Stage4(), new Shaded(shader));
        var declared = Declare(set.Open(World()));
        var refused = new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Ui, 1, "a shader not declared on this connection")
        {
            Reason = DeclarationRefusal.UnknownShader,
            Shader = shader.Key,
            Slot = declared.Slot,
        }]);
        var again = Handle(set, refused);
        Assert.Equal(new Command.DeclareShader(shader), again[0]);
        Assert.Equal(declared.Slot, Assert.IsType<Command.UiDeclare>(again[1]).Slot);
        Assert.Empty(Handle(set, refused));
    }
    /// <summary>
    /// CX18-4: a policy whose only shaders are its decorations' fills (no <c>Shaders(...)</c>, no
    /// effect's shader) still logs kokeWM's refusals of them, as every policy's shaders are.
    /// </summary>
    [Fact]
    public void KokeWmsRefusalsOfAFillsShaderAreLoggedWithoutDeclaredShaders()
    {
        var shader = Fill();
        var log = new StringWriter();
        var policy = new PolicyBuilder(new PolicyContext { ProtocolVersion = 4, Log = log, Ui = new UiSession() })
            .Decorate(new Shaded(shader))
            .Build();
        policy.Notify(World(), new Event.ShaderRejected(shader.Key, ShaderRejection.Limit, "past 4096 instructions\nmore"));
        string line = Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries), l => l.Contains("rejected shader"));
        Assert.Contains(shader.Key.ToString()[..12], line);
        Assert.Contains("Limit", line);
        policy.Notify(World(), new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Shader, 0, "past the budget")
        {
            Reason = DeclarationRefusal.Budget,
            Shader = shader.Key,
        }]));
        Assert.Contains(log.ToString().Split('\n'), l => l.Contains("refused shader") && l.Contains(shader.Key.ToString()[..12]) && l.Contains("Budget"));
    }
}
