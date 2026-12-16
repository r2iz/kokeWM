// SPDX-License-Identifier: GPL-3.0-or-later
using Google.Protobuf;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

// Stage 4's shaders (m7-stage4-freeze 1.5): a shader as the message that sends it, the shader an
// effect or a UI fill names, and kokeWM's refusal of one as the SDK's event.
static partial class WireMapping
{
    /// <summary>A shader of the policy's as the message that sends it (stage 4).</summary>
    public static W.DeclareShader ToWire(Sdk.Shaders.Shader shader) => new()
    {
        Key = ToWire(shader.Key),
        Abi = shader.Abi,
        Kind = (W.ShaderKind)shader.Kind,
        Spirv = ByteString.CopyFrom(shader.Spirv.Span),
    };

    static ByteString ToWire(Sdk.Shaders.ShaderKey key) => ByteString.CopyFrom(key.Bytes.ToArray());

    static Sdk.Shaders.ShaderKey ToSdkShaderKey(ByteString key) => new([.. key.Span]);

    static W.EffectShader ToWire(Sdk.Effects.EffectShaderDecl shader)
    {
        var wire = new W.EffectShader { Key = ToWire(shader.Key), Params = { shader.Params } };
        if (shader.Second is { } second) wire.Second = (W.EffectSecond)second;
        return wire;
    }

    static W.UiShaderFill ToWire(Sdk.UiFill.Shader fill) => new()
    {
        Key = ToWire(fill.Key),
        Params = { fill.Params },
        Animated = fill.Animated,
    };

    // kokeWM's refusal of a shader; null for a reason this host does not know (dropped, as an
    // unknown kind of event is).
    static Sdk.Event? ToSdk(W.ShaderRejected rejected) =>
        Enum.IsDefined((Sdk.Shaders.ShaderRejection)rejected.Reason)
            ? new Sdk.Event.ShaderRejected(ToSdkShaderKey(rejected.Key), (Sdk.Shaders.ShaderRejection)rejected.Reason, rejected.Log)
            : null;
}
