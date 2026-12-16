// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.Tests.Shaders;

/// <summary>
/// A shader of the policy's as the SDK makes it (stage 4; m7-stage4-freeze 1.5): its key is the
/// contract's hash of its ABI, kind and words, and what kokeWM would refuse on the wire (no SPIR-V,
/// past 960 KiB, more user values than the kind takes) is the SDK's error first.
/// </summary>
public class ShaderTests
{
    // The smallest words with SPIR-V's header (kokeWM's checker refuses them; the wire takes them).
    internal static uint[] Words(int count = 5)
    {
        var words = new uint[count];
        words[0] = 0x07230203;
        for (int i = 1; i < count; i++) words[i] = (uint)i;
        return words;
    }

    static byte[] Expected(uint abi, uint kind, byte[] spirv)
    {
        byte[] preimage = [.. Encoding.ASCII.GetBytes("kokewm-shader-v1"), .. new byte[8], .. spirv];
        BinaryPrimitives.WriteUInt32LittleEndian(preimage.AsSpan(16), abi);
        BinaryPrimitives.WriteUInt32LittleEndian(preimage.AsSpan(20), kind);
        return SHA256.HashData(preimage);
    }

    [Fact]
    public void AShadersKeyIsTheContractsHashOfItsAbiKindAndWords()
    {
        var shader = Shader.FromSpirv(Words(), ShaderKind.WindowMesh);
        byte[] spirv = shader.Spirv.ToArray();
        Assert.Equal(20, spirv.Length);
        Assert.Equal(1u, BinaryPrimitives.ReadUInt32LittleEndian(spirv.AsSpan(4)));
        Assert.Equal(Expected(1, 2, spirv), shader.Key.Bytes);
        Assert.Equal(shader.Key, Shader.FromSpirv(spirv, ShaderKind.WindowMesh).Key);
        Assert.NotEqual(shader.Key, Shader.FromSpirv(Words(), ShaderKind.WindowPlane).Key);
        Assert.Equal((1u, 4), (shader.Abi, shader.MaxParams));
        Assert.Equal(64, shader.Key.ToString().Length);
    }

    [Fact]
    public void WhatTheWireRefusesIsTheSdksErrorFirst()
    {
        Assert.Throws<ShaderException>(() => Shader.FromSpirv([1u, 2u, 3u, 4u, 5u], ShaderKind.WindowPlane));
        Assert.Throws<ShaderException>(() => Shader.FromSpirv(new byte[21], ShaderKind.WindowPlane));
        var over = Words(ShaderAbi.MaxSpirvBytes / 4 + 1);
        Assert.Throws<ShaderException>(() => Shader.FromSpirv(over, ShaderKind.WindowPlane));
        Assert.Equal(ShaderAbi.MaxSpirvBytes, Shader.FromSpirv(Words(ShaderAbi.MaxSpirvBytes / 4), ShaderKind.UiFill).Spirv.Length);
        Assert.Throws<ArgumentOutOfRangeException>(() => Shader.FromSpirv(Words(), (ShaderKind)7));
    }

    [Fact]
    public void AUiFillTakesSixteenFiniteValuesOfAShaderOfItsKind()
    {
        var fill = Shader.FromSpirv(Words(), ShaderKind.UiFill);
        var made = fill.Fill([1, 2, 3], animated: true);
        Assert.Equal(fill.Key, made.Key);
        Assert.Equal([1f, 2f, 3f], made.Params);
        Assert.True(made.Animated);
        Assert.Throws<ShaderException>(() => fill.Fill(new float[17]));
        Assert.Throws<ShaderException>(() => fill.Fill([float.NaN]));
        Assert.Throws<ShaderException>(() => Shader.FromSpirv(Words(), ShaderKind.WindowPlane).Fill());
    }

    /// <summary>The ABI v1 headers the SDK ships (m7-plan 4.7): one a kind, each its push block's layout.</summary>
    [Fact]
    public void TheSdkShipsTheAbiHeaderOfEachKind()
    {
        var plane = ShaderAbi.Header(ShaderKind.WindowPlane);
        Assert.Contains("layout(offset = 160) vec4 koke_tpsx;", plane);
        Assert.Contains("vec4 p[4];", plane);
        Assert.Contains("layout(set = 0, binding = 0) uniform sampler2D koke_window;", plane);
        var mesh = ShaderAbi.Header(ShaderKind.WindowMesh);
        Assert.Contains("vec4 p0;", mesh);
        var fill = ShaderAbi.Header(ShaderKind.UiFill);
        Assert.Contains("uvec4 koke_state;", fill);
        Assert.DoesNotContain("binding = 0", fill);
        Assert.Equal(["koke/plane.glsl", "koke/mesh.glsl", "koke/ui_fill.glsl"], Enum.GetValues<ShaderKind>().Select(ShaderAbi.IncludeOf));
        Assert.Equal([16, 4, 16], Enum.GetValues<ShaderKind>().Select(ShaderAbi.ParamsOf));
    }
}
