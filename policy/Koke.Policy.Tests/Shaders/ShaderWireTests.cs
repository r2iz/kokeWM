// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Effects;
using Koke.Policy.Sdk.Shaders;
using Koke.Policy.Tests.Effects;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests.Shaders;

using Lambda = Koke.Policy.Tests.Effects.Lambda;

/// <summary>
/// The policy's shaders on the wire (stage 4; m7-stage4-freeze 1.1, 1.2, 1.5, 2): an effect names
/// its shader by its key with its static values first and its moving ones after (16 on a plane, 4
/// on a mesh: past them the SDK's error before kokeWM's INVALID), the builder sends each shader
/// once a connection before the declarations that name it and from stage 4 alone, kokeWM's
/// refusals reach the policy as its event, and a session of stage 3 is sent no shader message.
/// </summary>
public class ShaderWireTests
{
    static PolicyContext Stage(uint version, TextWriter? log = null) => new() { ProtocolVersion = version, Log = log ?? TextWriter.Null };

    static Shader Plane() => Shader.FromSpirv(ShaderTests.Words(6), ShaderKind.WindowPlane);

    static Shader Mesh() => Shader.FromSpirv(ShaderTests.Words(7), ShaderKind.WindowMesh);

    // An open effect whose shader has `fixedValues` static values and whose frame gives `moving`.
    static Lambda Shaded(Shader shader, int fixedValues, int moving, EffectInput input = EffectInput.Window, EffectSecond? second = null) =>
        new(EffectKinds.Open, e =>
        {
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
            var spec = new EffectSpec { Values = { alpha }, Opacity = alpha.Current };
            for (int i = 0; i < moving; i++) spec.ShaderParams.Add(alpha.Current * (i + 1));
            return spec;
        })
        {
            Input = input,
            Shader = new EffectShader(shader, [.. Enumerable.Range(0, fixedValues).Select(i => (float)i)]) { Second = second },
        };

    [Fact]
    public void AnEffectNamesItsShaderByItsKeyWithItsStaticValuesAndItsMovingOnesAfter()
    {
        var plane = Plane();
        var body = WireMapping.ToWire(new Command.DeclareEffect(new EffectId(1), EffectDeclaration.Of(Shaded(plane, 2, 3, EffectInput.OldAndNew, EffectSecond.Old)))).DeclareEffect.Body;
        Assert.Equal(ByteString.CopyFrom([.. plane.Key.Bytes]), body.Shader.Key);
        Assert.Equal([0f, 1f], body.Shader.Params);
        Assert.Equal(W.EffectSecond.Old, body.Shader.Second);
        var outputs = Assert.Single(body.Cases).Outputs;
        Assert.Equal([W.EffectOutput.Alpha, W.EffectOutput.ShaderParam, W.EffectOutput.ShaderParam, W.EffectOutput.ShaderParam], outputs);
        var plain = WireMapping.ToWire(new Command.DeclareEffect(new EffectId(1), EffectDeclaration.Of(new Zoom()))).DeclareEffect.Body;
        Assert.Null(plain.Shader);
    }

    /// <summary>J-5563: static and moving values together, 16 on a plane and 4 on a mesh.</summary>
    [Fact]
    public void AnEffectsUserValuesPastItsShadersKindAreTheSdksError()
    {
        Assert.NotNull(EffectDeclaration.Of(Shaded(Plane(), 12, 4)));
        Assert.Throws<EffectException>(() => EffectDeclaration.Of(Shaded(Plane(), 12, 5)));
        Assert.NotNull(EffectDeclaration.Of(Shaded(Mesh(), 3, 1)));
        Assert.Throws<EffectException>(() => EffectDeclaration.Of(Shaded(Mesh(), 3, 2)));
        Assert.Throws<ShaderException>(() => new EffectShader(Mesh(), 1, 2, 3, 4, 5));
        Assert.Throws<ShaderException>(() => new EffectShader(Shader.FromSpirv(ShaderTests.Words(), ShaderKind.UiFill)));
        Assert.Throws<ShaderException>(() => new EffectShader(Plane(), float.PositiveInfinity));
    }

    [Fact]
    public void MovingValuesWithoutAShaderAndTheOldContentWithoutItAreTheSdksError()
    {
        var unshaded = new Lambda(EffectKinds.Open, e =>
        {
            var alpha = new EffectValue(EffectProp.Opacity, 0.0, 1.0);
            return new EffectSpec { Values = { alpha }, ShaderParams = { alpha.Current } };
        });
        Assert.Throws<EffectException>(() => EffectDeclaration.Of(unshaded));
        Assert.Throws<EffectException>(() => EffectDeclaration.Of(Shaded(Plane(), 0, 0, EffectInput.Window, EffectSecond.Old)));
        Assert.NotNull(EffectDeclaration.Of(Shaded(Plane(), 0, 0, EffectInput.Window, EffectSecond.Backdrop)));
    }

    /// <summary>
    /// The final freeze's A2 (J-7498): kokeWM forgets at each ResetDeclarations the shaders the
    /// declarations do not name, so each generation sends its shaders again (a key kokeWM holds
    /// is answered with nothing); a version a save named before and one after names again is not
    /// refused UNKNOWN_SHADER.
    /// </summary>
    [Fact]
    public void TheBuilderSendsItsShadersAtEachOpeningBeforeTheDeclarationsThatNameThem()
    {
        var context = Stage(4);
        var plane = Plane();
        var fill = Shader.FromSpirv(ShaderTests.Words(9), ShaderKind.UiFill);
        IPolicy Built() => new PolicyBuilder(context).Shaders(fill, plane).Effects(Shaded(plane, 1, 0)).Build();
        var opening = Built().Connected(new World());
        Assert.Equal([new Command.DeclareShader(fill), new Command.DeclareShader(plane)], opening.Take(2));
        Assert.IsType<Command.DeclareEffect>(opening[2]);
        // The next generation on the same connection sends them again.
        Assert.Equal([new Command.DeclareShader(fill), new Command.DeclareShader(plane)], Built().Connected(new World()).OfType<Command.DeclareShader>());
        // Marked sent: a decoration's fill of the same key is not sent twice in the generation.
        Assert.False(context.Ui.ToSendShader(fill.Key));
    }

    [Fact]
    public void BeforeStage4NoShaderIsSent()
    {
        var log = new StringWriter();
        var policy = new PolicyBuilder(Stage(3, log)).Shaders(Plane()).Build();
        Assert.Empty(policy.Connected(new World()).OfType<Command.DeclareShader>());
        Assert.Contains("stage 4", log.ToString());
    }

    [Fact]
    public void AShaderGoesAsItsOwnMessageToASessionOfStage4Alone()
    {
        var plane = Plane();
        var wire = WireMapping.ToWire(plane);
        Assert.Equal((1u, W.ShaderKind.WindowPlane), (wire.Abi, wire.Kind));
        Assert.Equal(plane.Spirv.ToArray(), wire.Spirv.ToByteArray());
        Assert.Equal([.. plane.Key.Bytes], wire.Key.ToByteArray());
        Assert.Same(wire, new TierGate(4, TextWriter.Null, "host").Shader(wire));
        var log = new StringWriter();
        var three = new TierGate(3, log, "host");
        Assert.Null(three.Shader(wire));
        Assert.Null(three.Shader(wire));
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
    }

    [Fact]
    public void KokeWmsRefusalOfAShaderIsThePolicysEvent()
    {
        var key = Plane().Key;
        var e = new W.Event { ShaderRejected = new W.ShaderRejected { Key = ByteString.CopyFrom([.. key.Bytes]), Reason = W.ShaderRejection.Loop, Log = "a loop is left" } };
        Assert.Equal(new Event.ShaderRejected(key, ShaderRejection.Loop, "a loop is left"), WireMapping.ToSdk(e));
        Assert.Null(WireMapping.ToSdk(new W.Event { ShaderRejected = new W.ShaderRejected { Reason = (W.ShaderRejection)99 } }));
        Assert.True(new TierGate(4, TextWriter.Null, "host").Hears(e));
        Assert.False(new TierGate(3, TextWriter.Null, "host").Hears(e));
        var refused = WireMapping.ToSdk(new W.Event
        {
            DeclarationsRefused = new W.DeclarationsRefused
            {
                Declarations = { new W.RefusedDeclaration { Kind = W.DeclarationKind.Shader, Reason = W.DeclarationRefusal.UnknownShader, Shader = ByteString.CopyFrom([.. key.Bytes]) } },
            },
        });
        var told = Assert.Single(Assert.IsType<Event.DeclarationsRefused>(refused).Declarations);
        Assert.Equal((DeclarationKind.Shader, DeclarationRefusal.UnknownShader, key), (told.Kind, told.Reason, told.Shader));
    }

    [Fact]
    public void ThePolicyHearsKokeWmsRefusalsOfItsShaders()
    {
        var log = new StringWriter();
        Event.ShaderRejected? heard = null;
        var plane = Plane();
        var policy = new PolicyBuilder(Stage(4, log)).Shaders(plane).OnShaderRejected((_, e) => heard = e).Build();
        policy.Notify(new World(), new Event.ShaderRejected(plane.Key, ShaderRejection.Limit, "past 4096 instructions\nmore"));
        Assert.Equal(ShaderRejection.Limit, heard?.Reason);
        Assert.Contains("Limit", log.ToString());
        Assert.DoesNotContain("more", log.ToString());
    }

    static W.Command FilledDeclare(W.UiFill fill) => new()
    {
        UiDeclare = new W.UiDeclare
        {
            Slot = new W.UiSlotId { Value = 1 },
            Revision = 1,
            Decoration = new W.UiDecoration
            {
                Root = new W.UiNode
                {
                    Id = new W.UiNodeId { Value = 1 },
                    Children = { new W.UiNode { Id = new W.UiNodeId { Value = 2 }, Style = new W.UiStyle { Fill = fill } } },
                },
            },
        },
    };

    /// <summary>m7-stage4-freeze 2: a shader fill is version 4's; a session of stage 3 takes the UI without it (warned once).</summary>
    [Fact]
    public void AShaderFillIsLeftOutOfTheUiOfASessionOfStage3()
    {
        var fill = Shader.FromSpirv(ShaderTests.Words(), ShaderKind.UiFill).Fill([0.5f]);
        var wire = new W.UiFill { ShaderFill = new W.UiShaderFill { Key = ByteString.CopyFrom([.. fill.Key.Bytes]), Params = { 0.5f } } };
        var declare = FilledDeclare(wire);
        Assert.Equal(4u, TierGate.VersionOf(declare));
        Assert.Equal(3u, TierGate.VersionOf(FilledDeclare(new W.UiFill { Solid = 0xFF0000FF })));
        var log = new StringWriter();
        var sent = Assert.Single(new TierGate(3, log, "host").Commands([declare]));
        Assert.Null(sent.UiDeclare.Decoration.Root.Children[0].Style.Fill);
        Assert.NotNull(declare.UiDeclare.Decoration.Root.Children[0].Style.Fill);
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        Assert.Equal(declare, Assert.Single(new TierGate(4, TextWriter.Null, "host").Commands([declare])));
    }

    static W.Command FilledCursor(W.UiFill fill) => new()
    {
        DeclareCursor = new W.DeclareCursor
        {
            Id = new W.CursorId { Value = 1 },
            Look = new W.CursorLook
            {
                Tree = new W.UiNode
                {
                    Id = new W.UiNodeId { Value = 1 },
                    Children = { new W.UiNode { Id = new W.UiNodeId { Value = 2 }, Style = new W.UiStyle { Fill = fill } } },
                },
            },
        },
    };

    /// <summary>A cursor's tree is UI of version 3's types too: its shader fills are left out for a session of stage 3, as a decoration's are.</summary>
    [Fact]
    public void AShaderFillIsLeftOutOfACursorTreeOfASessionOfStage3()
    {
        var fill = Shader.FromSpirv(ShaderTests.Words(), ShaderKind.UiFill).Fill([0.5f]);
        var wire = new W.UiFill { ShaderFill = new W.UiShaderFill { Key = ByteString.CopyFrom([.. fill.Key.Bytes]), Params = { 0.5f } } };
        var cursor = FilledCursor(wire);
        Assert.Equal(4u, TierGate.VersionOf(cursor));
        Assert.Equal(3u, TierGate.VersionOf(FilledCursor(new W.UiFill { Solid = 0xFF0000FF })));
        Assert.Equal(3u, TierGate.VersionOf(new W.Command { DeclareCursor = new W.DeclareCursor { Id = new W.CursorId { Value = 1 } } }));
        var log = new StringWriter();
        var sent = Assert.Single(new TierGate(3, log, "host").Commands([cursor]));
        Assert.Null(sent.DeclareCursor.Look.Tree.Children[0].Style.Fill);
        Assert.NotNull(cursor.DeclareCursor.Look.Tree.Children[0].Style.Fill);
        Assert.Single(log.ToString().Split('\n', StringSplitOptions.RemoveEmptyEntries));
        Assert.Equal(cursor, Assert.Single(new TierGate(4, TextWriter.Null, "host").Commands([cursor])));
    }
}
