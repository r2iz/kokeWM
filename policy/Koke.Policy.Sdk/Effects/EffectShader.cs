// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// The shader an effect draws the window with (<see cref="WindowEffect.Shader"/>; stage 4,
/// m7-stage4-freeze 1.2, 1.5): a <see cref="Shaders.Shader"/> of kind
/// <see cref="ShaderKind.WindowPlane"/> or <see cref="ShaderKind.WindowMesh"/>, the user values
/// that do not move (first in the push block's <c>p[]</c>, or <c>p0</c> on a mesh), and what
/// binding 1 reads. The values that move follow them: the frame's
/// <see cref="EffectSpec.ShaderParams"/>. The SDK declares the shader with the effect. An effect
/// that starts while kokeWM cannot draw the shader (not checked yet, its pipeline not built,
/// refused, quarantined, sent back by the GPU watch) runs its <see cref="WindowEffect.Fallback"/>
/// instead (none: the change is at once); one that started with it and loses it while it runs
/// (a frame over the shared budget, a quarantine, the watch) is drawn without the shader.
/// </summary>
public sealed class EffectShader
{
    /// <summary>The effect draws with <paramref name="shader"/>, its static user values <paramref name="parameters"/>.</summary>
    /// <exception cref="ShaderException">The shader is a UI fill's, or a value is not finite, or they are more than the shader's kind takes.</exception>
    public EffectShader(Shader shader, params float[] parameters)
    {
        ArgumentNullException.ThrowIfNull(shader);
        ArgumentNullException.ThrowIfNull(parameters);
        if (shader.Kind == ShaderKind.UiFill) throw new ShaderException($"an effect draws with a shader of kind {ShaderKind.WindowPlane} or {ShaderKind.WindowMesh}, not {shader.Kind}");
        ShaderAbi.CheckParams(parameters, shader.MaxParams, "an effect's shader");
        Shader = shader;
        Params = [.. parameters];
    }

    /// <summary>The shader.</summary>
    public Shader Shader { get; }

    /// <summary>The user values that do not move, in order.</summary>
    public IReadOnlyList<float> Params { get; }

    /// <summary>What binding 1 reads; null: nothing.</summary>
    public EffectSecond? Second { get; init; }
}

/// <summary>What an effect's shader reads at binding 1.</summary>
public enum EffectSecond
{
    /// <summary>The old content (an effect of input <see cref="EffectInput.OldAndNew"/>).</summary>
    /// <remarks>A rounded window's old content is cut at its corners first. When kokeWM cannot
    /// cut it (its offscreen memory is short), it draws that crossfade itself, without the
    /// shader.</remarks>
    Old = 1,
    /// <summary>The copy of what is behind the window (a transparent 1×1 on a bent or offscreen layer).</summary>
    Backdrop = 2,
}
