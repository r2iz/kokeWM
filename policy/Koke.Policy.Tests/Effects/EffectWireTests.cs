// SPDX-License-Identifier: GPL-3.0-or-later
using System.Security.Cryptography;
using System.Text.Json;
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Wire;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Effects;

/// <summary>
/// The policy's effects on the wire (stage 4; m7-stage4-freeze 1.1, 1.2): the host writes the
/// SDK's record as DeclareEffect, a builder declares its effects from stage 4 (ids 1 on), a
/// transition names one, a refusal is read with its id, and the contract's frame of 1 MiB holds
/// the SDK's effects to the byte (the sample commands-frame-edge) while a generation whose
/// effects go past it does not start: the one before goes on.
/// </summary>
public class EffectWireTests(SampleImages images) : IClassFixture<SampleImages>
{
    static PolicyContext Stage(uint version, TextWriter? log = null) => new() { ProtocolVersion = version, Log = log ?? TextWriter.Null };

    [Fact]
    public void ADeclareEffectIsTheSdksRecordOnTheWire()
    {
        var wire = WireMapping.ToWire(new Command.DeclareEffect(new EffectId(3), EffectDeclaration.Of(new Zoom() { Reach = 8 }, new EffectId(2)))).DeclareEffect;
        Assert.Equal(3u, wire.Id.Value);
        Assert.False(wire.DefaultPackage);
        Assert.False(wire.HasStandsFor);
        var body = wire.Body;
        Assert.Equal([W.EffectKind.Open], body.Kinds);
        Assert.Empty(body.Atoms);
        Assert.Equal(W.EffectInput.Window, body.Input);
        Assert.Equal(8f, body.Reach);
        Assert.Equal(2u, body.Fallback.Value);
        var only = Assert.Single(body.Cases);
        Assert.Equal(0u, only.Mask);
        Assert.Equal(
            [new W.EffectChannel { Look = W.EffectLook.Scale }, new W.EffectChannel { Look = W.EffectLook.Alpha }],
            only.Values.Select(v => v.Channel));
        Assert.Equal([W.EffectPrecision.Scale, W.EffectPrecision.Fraction], only.Values.Select(v => v.Precision));
        Assert.All(only.Values, v => Assert.Equal(W.EffectValue.MotionOneofCase.AnimationFromTrigger, v.MotionCase));
        Assert.Equal(300u, only.Values[0].AnimationFromTrigger.Timed.DurationMs);
        Assert.Equal(new W.IrSymbol { Start = W.EffectSymbol.ZoomFrom }, only.Start.Inputs[0]);
        Assert.Equal(
            [W.EffectOutput.DrawnLeft, W.EffectOutput.DrawnTop, W.EffectOutput.DrawnRight, W.EffectOutput.DrawnBottom, W.EffectOutput.Alpha],
            only.Outputs);
        Assert.StartsWith("KIR1", only.Frame.Code.ToStringUtf8()[..4]);
        var forgotten = WireMapping.ToWire(new Command.DeclareEffect(new EffectId(3), null)).DeclareEffect;
        Assert.Equal(new W.DeclareEffect { Id = new W.EffectId { Value = 3 } }, forgotten);
    }

    [Fact]
    public void AContinuingEffectsBindingAndItsSegmentsGoOver()
    {
        var effect = new Lambda(EffectKinds.Move, e =>
        {
            var tilt = new EffectValue(EffectProp.User(2, EffectPrecision.Degrees), 0.0, 0.0)
            {
                Binding = Sdk.Decorations.Interaction.WindowDrag.VelocityX.Map(-2000, 2000, -10, 10),
                Motion = EffectMotion.Segments(new EffectSegment(0.0, TimeSpan.FromMilliseconds(120), Curve.WayfireCircle) { Delay = TimeSpan.FromMilliseconds(30) }),
            };
            return new EffectSpec { Values = { tilt }, Rotation = tilt.Current };
        });
        var body = WireMapping.ToWire(new Command.DeclareEffect(new EffectId(1), EffectDeclaration.Of(effect))).DeclareEffect.Body;
        var binding = Assert.Single(body.Bindings);
        Assert.Equal(new W.EffectChannel { User = 2 }, binding.Channel);
        Assert.Equal(W.UiInteraction.WindowDrag, binding.Source);
        Assert.Equal(W.UiInputComponent.VelocityX, binding.Component);
        Assert.Equal(new W.UiMap { In0 = -2000, In1 = 2000, Out0 = -10, Out1 = 10 }, Assert.Single(binding.Stages).Map);
        var segment = Assert.Single(Assert.Single(Assert.Single(body.Cases).Values).Segments.Segments);
        Assert.Equal((30u, 120u, 0u), (segment.DelayMs, segment.DurationMs, segment.To));
        Assert.Equal(W.Curve.KindOneofCase.Bezier, segment.Curve.KindCase);
    }

    [Fact]
    public void ATransitionNamesAnEffectOfThePolicysByItsId()
    {
        var spec = WireMapping.ToWire(Transition.Zoom(TimeSpan.FromMilliseconds(250)) with { UserEffect = new EffectId(2) })!;
        Assert.Equal((W.Effect.Zoom, 2u), (spec.Effect, spec.UserEffect.Value));
        Assert.Null(WireMapping.ToWire(Transition.Fade(TimeSpan.FromMilliseconds(250)))!.UserEffect);
        var rules = WireMapping.ToWire(new Command.SetAnimationRules([new AnimationRule(AnimationTrigger.Open, Transition.None), new AnimationRule(AnimationTrigger.Restore, Transition.None)]));
        Assert.Equal([W.AnimationTrigger.Open, W.AnimationTrigger.Restore], rules.SetAnimationRules.Rules.Select(r => r.Trigger));
        Assert.Equal(W.AnimationTrigger.GroupSwitch, (W.AnimationTrigger)AnimationTrigger.GroupSwitch);
    }

    [Fact]
    public void ARefusalOfAnEffectIsReadWithItsId()
    {
        var json = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "declarations-refused-tier4.json")));
        var message = JsonParser.Default.Parse<W.ToPolicy>(json.RootElement.GetProperty("frames")[0].GetRawText());
        var refused = Assert.IsType<Event.DeclarationsRefused>(WireMapping.ToSdk(message.Event));
        Assert.Equal(
            [(DeclarationKind.Effect, DeclarationRefusal.Invalid, 7u), (DeclarationKind.AnimationRule, DeclarationRefusal.UnknownEffect, 9u)],
            refused.Declarations.Select(r => (r.Kind, r.Reason!.Value, r.DeclaredId!.Value)));
    }

    [Fact]
    public void ABuilderDeclaresItsEffectsFromStage4IdsOneOn()
    {
        var zoom = new Zoom();
        var fade = new Fade() { Fallback = zoom };
        var policy = new PolicyBuilder(Stage(4)).Effects(zoom, fade).Build();
        var declared = policy.Connected(new World()).OfType<Command.DeclareEffect>().ToList();
        Assert.Equal([1u, 2u], declared.Select(d => d.Id.Value));
        Assert.Null(declared[0].Effect!.Fallback);
        Assert.Equal(new EffectId(1), declared[1].Effect!.Fallback);
        var log = new StringWriter();
        var three = new PolicyBuilder(Stage(3, log)).Effects(new Zoom()).Build();
        Assert.Empty(three.Connected(new World()).OfType<Command.DeclareEffect>());
        Assert.Equal("the policy's effects need stage 4 of the contract; kokeWM chose stage 3: they are not declared", log.ToString().Trim());
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).Effects(new Zoom() { Fallback = new Fade() }));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).Effects(zoom, zoom));
        Assert.Throws<ArgumentException>(() => new PolicyBuilder(Stage(4)).Effects([.. Enumerable.Range(0, 65).Select(_ => new Zoom())]));
        Assert.Throws<InvalidOperationException>(() => new PolicyBuilder(Stage(4)).Effects(new Zoom()).Effects(new Fade()));
        Assert.Throws<EffectException>(() => new PolicyBuilder(Stage(4)).Effects(new Lambda(_ => throw new InvalidOperationException())));
    }

    [Fact]
    public void ABuilderLogsKokeWmsRefusalsOfItsEffects()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(Stage(4, log)).Effects(new Zoom()).Build();
        policy.Notify(new World(), new Event.DeclarationsRefused([new RefusedDeclaration(DeclarationKind.Effect, 2, "its reach is not finite") { Reason = DeclarationRefusal.Invalid, DeclaredId = 1 }]));
        Assert.Equal("kokeWM refused effect 1 of the policy's (command 2 of its batch): its reach is not finite", log.ToString().Trim());
    }

    // commands-frame-edge.json's batch as the SDK's declarations: effect n an empty start
    // program and a frame program of `code` zero bytes (`last` for the last).
    static W.FromPolicy Edge(int effects, int code, int last) => new()
    {
        Commands = new W.Commands
        {
            Commands_ =
            {
                Enumerable.Range(1, effects).Select(n => WireMapping.ToWire(new Command.DeclareEffect(
                    new EffectId((uint)n),
                    new EffectDeclaration(
                        new EffectBodyDecl(
                            [EffectKinds.Open],
                            [],
                            [new EffectCaseDecl(0, new IrProgramDecl([], []), [], new IrProgramDecl(UiList.Create<byte>(new byte[n == effects ? last : code]), []), [])],
                            EffectInput.Window,
                            0,
                            []),
                        null)))),
            },
        },
    };

    /// <summary>The sample commands-frame-edge (CX3-10) made of the SDK's declarations: the same bytes as koke-policy's, exactly 1 MiB taken and one byte more refused by the writer.</summary>
    [Fact]
    public async Task TheSdksEffectsMakeTheFrameEdgesBytes()
    {
        var fixture = JsonDocument.Parse(File.ReadAllText(Path.Combine(AppContext.BaseDirectory, "tier4", "commands-frame-edge.json"))).RootElement;
        var recipe = fixture.GetProperty("recipe");
        var expects = fixture.GetProperty("expect").EnumerateArray().ToList();
        var lengths = recipe.GetProperty("last_code_bytes").EnumerateArray().Select(l => l.GetInt32()).ToList();
        for (int n = 0; n < lengths.Count; n++)
        {
            var message = Edge(recipe.GetProperty("effects").GetInt32(), recipe.GetProperty("code_bytes").GetInt32(), lengths[n]);
            var body = message.ToByteArray();
            Assert.Equal(expects[n].GetProperty("sha256").GetString(), Convert.ToHexStringLower(SHA256.HashData(body)));
            var write = new FrameWriter(new MemoryStream()).WriteFrameAsync(message).AsTask();
            if (expects[n].GetProperty("read").GetBoolean()) await write;
            else Assert.Equal(WireError.FrameTooLarge, (await Assert.ThrowsAsync<WireException>(() => write)).Error);
        }
    }

    static IEnumerable<W.Command> Commands(IEnumerable<W.FromPolicy> frames) =>
        frames.Where(f => f.MsgCase == W.FromPolicy.MsgOneofCase.Commands).SelectMany(f => f.Commands.Commands_);

    /// <summary>
    /// A hot reload whose effects make its opening batch past the contract's frame (ADR-022
    /// decision 3) is not sent: the generation does not start and the one before goes on (the
    /// host's frame check, GenerationalPolicy's); a batch under the frame is sent whole.
    /// </summary>
    [Fact]
    public void AGenerationWhoseEffectsArePastTheFrameDoesNotStartAndTheOneBeforeGoesOn()
    {
        var log = new StringWriter();
        var policy = new GenerationalPolicy(_ => new PolicyBuilder().Build(), new GenerationLoader(), null, new ManualClock(), log, "koke-policy-test", long.MaxValue);
        policy.Start(4, images.Of("Binds"));
        var first = policy.Active;
        var within = policy.Swap(images.Of("DeclaresEffects"));
        Assert.All(within, f => Assert.True(f.CalculateSize() <= Frames.DefaultMaxFrame));
        Assert.Equal(15, Commands(within).Count(c => c.KindCase == W.Command.KindOneofCase.DeclareEffect));
        var declaring = policy.Active;
        Assert.NotSame(first, declaring);
        Assert.Empty(policy.Swap(images.Of("DeclaresTooManyEffectBytes")));
        Assert.Same(declaring, policy.Active);
        Assert.Contains($"past the contract's {Frames.DefaultMaxFrame}-byte frame", log.ToString());
    }

    /// <summary>
    /// CX6-1 as the host serves it: a hot reload whose policy leaves no room in the 64 for the
    /// default package's effects does not load (its Build throws, saying how to fit), the one
    /// before goes on, and its source is not put aside (a save that fits is tried).
    /// </summary>
    [Fact]
    public void AGenerationWithNoRoomForTheDefaultPackageDoesNotLoadAndTheOneBeforeGoesOn()
    {
        using var dir = new TempDir();
        var markers = PolicyMarkers.Open(dir.Sub("state"));
        var log = new StringWriter();
        var policy = new GenerationalPolicy(
            _ => new PolicyBuilder().Build(), new GenerationLoader(), markers, new ManualClock(), log, "koke-policy-test", long.MaxValue,
            defaultPackage: Koke.Policy.Defaults.DefaultEffects.Package);
        var binds = images.Of("Binds");
        policy.Start(4, binds);
        var first = policy.Active;
        var tooMany = images.Of("DeclaresTooManyEffects");
        Assert.Empty(policy.Swap(tooMany));
        Assert.Same(first, policy.Active);
        Assert.Contains("does not load", log.ToString());
        Assert.Contains("WithoutDefaultPackage()", log.ToString());
        Assert.DoesNotContain(tooMany.Source.Hash, markers.State.Quarantined);
        Assert.Equal(binds.Source.Hash, markers.State.Pending);
    }
}
