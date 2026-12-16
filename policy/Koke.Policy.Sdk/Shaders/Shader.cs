// SPDX-License-Identifier: MIT
using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text;

namespace Koke.Policy.Sdk.Shaders;

/// <summary>What a shader is for: the built-in vertex stage kokeWM draws it with (m7-plan 4.7).</summary>
public enum ShaderKind
{
    /// <summary>A window effect on a plane (<c>koke/plane.glsl</c>; 16 user values).</summary>
    WindowPlane = 1,
    /// <summary>A window effect on a mesh, the window bent by a simulation (<c>koke/mesh.glsl</c>; 4 user values).</summary>
    WindowMesh = 2,
    /// <summary>A decoration node's fill (<c>koke/ui_fill.glsl</c>; 16 user values).</summary>
    UiFill = 3,
}

/// <summary>The key kokeWM knows a shader by: SHA-256 of its ABI, kind and SPIR-V words, as the contract says.</summary>
public sealed record ShaderKey(UiList<byte> Bytes)
{
    /// <summary>The key in hexadecimal.</summary>
    public override string ToString() => Convert.ToHexStringLower([.. Bytes]);
}

/// <summary>
/// A fragment shader of the policy's (stage 4; ADR-032 decisions 5–9): SPIR-V words of ABI v1
/// for one <see cref="ShaderKind"/>, and the key effects (<see cref="Effects.EffectShader"/>)
/// and UI fills (<see cref="UiFill.Shader"/>) name it by. The SDK sends it to kokeWM once a
/// generation, before the declarations that name it; kokeWM checks it (unrolling its
/// <c>[[unroll]]</c> loops and refusing what is left of loops, calls and the caps) and tells
/// the policy when it refuses it (<see cref="Event.ShaderRejected"/>): the effects that name it
/// run their fallback from their next start. Write GLSL with the headers the SDK ships and compile it with
/// <see cref="FromGlsl"/>, or bring SPIR-V of your own (HLSL through glslang) to
/// <see cref="FromSpirv(ReadOnlySpan{uint}, ShaderKind)"/>. The repository's
/// docs/writing-shaders.md says how, and what kokeWM refuses.
/// </summary>
public sealed class Shader
{
    const string KeyPrefix = "kokewm-shader-v1";
    const uint SpirvMagic = 0x07230203;

    readonly byte[] _spirv;

    Shader(byte[] spirv, ShaderKind kind)
    {
        _spirv = spirv;
        Kind = kind;
        Key = KeyOf(ShaderAbi.Version, kind, spirv);
    }

    /// <summary>The shader of <paramref name="words"/> (SPIR-V) for <paramref name="kind"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">The kind is none of <see cref="ShaderKind"/>.</exception>
    /// <exception cref="ShaderException">The words are no SPIR-V module, or past the contract's 960 KiB.</exception>
    public static Shader FromSpirv(ReadOnlySpan<uint> words, ShaderKind kind)
    {
        var bytes = new byte[words.Length * 4];
        for (int i = 0; i < words.Length; i++) BinaryPrimitives.WriteUInt32LittleEndian(bytes.AsSpan(i * 4), words[i]);
        return Checked(bytes, kind);
    }

    /// <summary>The shader of <paramref name="spirv"/> (SPIR-V words, little-endian, as a <c>.spv</c> file holds them) for <paramref name="kind"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">The kind is none of <see cref="ShaderKind"/>.</exception>
    /// <exception cref="ShaderException">The bytes are not whole words of a SPIR-V module, or past the contract's 960 KiB.</exception>
    public static Shader FromSpirv(ReadOnlySpan<byte> spirv, ShaderKind kind)
    {
        if (spirv.Length % 4 != 0) throw new ShaderException($"{spirv.Length} bytes are not whole SPIR-V words");
        return Checked(spirv.ToArray(), kind);
    }

    /// <summary>
    /// The shader <paramref name="source"/> (GLSL that includes the header of its kind:
    /// <see cref="ShaderAbi.IncludeOf"/>) compiles to, by kokeWM's GLSL helper
    /// (<see cref="GlslCompiler.Default"/>: <c>glslc -O0</c> under its limits). Called in the
    /// policy's entry, it counts toward the host's 1 second for the entry, and fails with
    /// <see cref="GlslFailure.LimitHit"/> when the entry has too little left: a policy of many
    /// shaders precompiles them and uses <see cref="FromSpirv(ReadOnlySpan{byte}, ShaderKind)"/>.
    /// </summary>
    /// <exception cref="GlslCompileException">The helper's tools are missing, it ran past its limits, or the source does not compile.</exception>
    /// <exception cref="ShaderException">What it compiled to is past the contract's 960 KiB.</exception>
    public static Shader FromGlsl(string source, ShaderKind kind) => GlslCompiler.Current.Compile(source, kind);

    static Shader Checked(byte[] spirv, ShaderKind kind)
    {
        if (!Enum.IsDefined(kind)) throw new ArgumentOutOfRangeException(nameof(kind), kind, "no kind of a shader");
        if (spirv.Length < 20 || BinaryPrimitives.ReadUInt32LittleEndian(spirv) != SpirvMagic)
            throw new ShaderException("the words are no SPIR-V module (no header with its magic number)");
        if (spirv.Length > ShaderAbi.MaxSpirvBytes)
            throw new ShaderException($"{spirv.Length} bytes of SPIR-V are past the contract's {ShaderAbi.MaxSpirvBytes} (960 KiB)");
        return new Shader(spirv, kind);
    }

    /// <summary>What it is for.</summary>
    public ShaderKind Kind { get; }

    /// <summary>Its ABI version (<see cref="ShaderAbi.Version"/>).</summary>
    public uint Abi => ShaderAbi.Version;

    /// <summary>Its SPIR-V words, little-endian.</summary>
    public ReadOnlyMemory<byte> Spirv => _spirv;

    /// <summary>Its key: SHA-256 of <c>"kokewm-shader-v1"</c>, the ABI and the kind (each a little-endian u32), then the words.</summary>
    public ShaderKey Key { get; }

    /// <summary>The user values its kind takes: 16, or 4 on a mesh (<see cref="ShaderAbi.ParamsOf"/>).</summary>
    public int MaxParams => ShaderAbi.ParamsOf(Kind);

    /// <summary>
    /// A fill of a decoration node drawn by this shader (<see cref="ShaderKind.UiFill"/>) with
    /// <paramref name="parameters"/> (at most 16), every frame while the node shows when
    /// <paramref name="animated"/>. Made in a decoration's <c>Build</c>, the SDK sends the shader
    /// with the declaration (stage 4: once a generation, before the declarations that name it);
    /// <see cref="PolicyBuilder.Shaders"/> sends it up front.
    /// </summary>
    /// <exception cref="ShaderException">The shader is not of kind <see cref="ShaderKind.UiFill"/>, or the values are more than 16 or not finite.</exception>
    public UiFill.Shader Fill(float[]? parameters = null, bool animated = false)
    {
        if (Kind != ShaderKind.UiFill) throw new ShaderException($"a node's fill is drawn by a shader of kind {ShaderKind.UiFill}, not {Kind}");
        parameters ??= [];
        ShaderAbi.CheckParams(parameters, ShaderAbi.ParamsOf(Kind), "a shader fill");
        Decorations.Evaluation.Current?.Uses(this);
        return new UiFill.Shader(Key) { Params = [.. parameters], Animated = animated };
    }

    static ShaderKey KeyOf(uint abi, ShaderKind kind, byte[] spirv)
    {
        using var sha = IncrementalHash.CreateHash(HashAlgorithmName.SHA256);
        sha.AppendData(Encoding.ASCII.GetBytes(KeyPrefix));
        Span<byte> word = stackalloc byte[4];
        foreach (uint value in (ReadOnlySpan<uint>)[abi, (uint)kind])
        {
            BinaryPrimitives.WriteUInt32LittleEndian(word, value);
            sha.AppendData(word);
        }
        sha.AppendData(spirv);
        return new ShaderKey([.. sha.GetHashAndReset()]);
    }
}

/// <summary>Why the SDK cannot make or use a shader: what kokeWM would refuse on the wire, said before it is sent.</summary>
public sealed class ShaderException(string message, Exception? inner = null) : Exception(message, inner);

/// <summary>Why kokeWM refused a shader (<see cref="Event.ShaderRejected"/>; m7-stage4-freeze 1.5).</summary>
public enum ShaderRejection
{
    /// <summary>Its form before kokeWM's tools: version, capabilities, extensions, imports, execution modes, specialization constants, entry point, the type walk's caps.</summary>
    Form = 1,
    /// <summary>spirv-opt or spirv-val refused it.</summary>
    Invalid = 2,
    /// <summary>A loop, a branch back or a call is left after kokeWM's unrolling.</summary>
    Loop = 3,
    /// <summary>Past the instructions (4096), samples (16) or id bound after the unrolling.</summary>
    Limit = 4,
    /// <summary>Its push block, bindings, input or output do not match the ABI of its kind.</summary>
    Interface = 5,
    /// <summary>kokeWM's checker ran out of its time or memory (an unroll too large).</summary>
    UnrollBudget = 6,
    /// <summary>Making its pipeline ran out of kokeWM's helper's time or memory.</summary>
    CompileBudget = 7,
    /// <summary>kokeWM's runtime SPIRV-Tools are not installed.</summary>
    NoTools = 8,
    /// <summary>kokeWM's helper that makes its pipeline died.</summary>
    Driver = 9,
    /// <summary>It was on trial when the GPU was lost or kokeWM went down.</summary>
    Quarantined = 10,
}
