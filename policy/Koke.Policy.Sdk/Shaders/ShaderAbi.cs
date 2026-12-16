// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Shaders;

/// <summary>
/// kokeWM's user shader ABI v1 (m7-plan 4.7; m7-stage4-freeze 1.5): the push block, bindings,
/// input and output a shader of each kind declares, as the GLSL headers the SDK ships have them
/// (<c>koke/plane.glsl</c>, <c>koke/mesh.glsl</c>, <c>koke/ui_fill.glsl</c>; <see cref="Header"/>),
/// and the contract's caps the SDK checks before it sends a shader or a declaration that names one.
/// </summary>
/// <remarks>
/// <list type="table">
/// <listheader><term>Kind</term><description>Push block (256 bytes), bindings, user values</description></listheader>
/// <item><term>WindowPlane</term><description>0–151 plane.vert's head, 152–159 padding, 160 <c>koke_tpsx</c> (time, 0, scale, 0), 176 <c>koke_size</c> (physical and logical size of the layer), 192 <c>p[4]</c>; binding 0 the window, binding 1 optional; 16 values</description></item>
/// <item><term>WindowMesh</term><description>0–239 mesh.vert's, 240 <c>p0</c>; binding 0 the window, binding 1 optional; 4 values</description></item>
/// <item><term>UiFill</term><description>0–79 plane.vert's, 80 <c>koke_size</c>, 96 <c>koke_tsx</c> (time, scale, 0, 0), 112 <c>koke_state</c> (version 1, the state bits, 0, 0), 128 <c>p[4]</c>, 192–255 reserved; no binding 0, binding 1 the backdrop, optional; 16 values</description></item>
/// </list>
/// Every kind reads <c>v_local</c> at location 0 and writes a premultiplied <c>vec4</c> at location 0.
/// </remarks>
public static class ShaderAbi
{
    /// <summary>The ABI version.</summary>
    public const uint Version = 1;

    /// <summary>The bytes of one shader's SPIR-V words the contract takes (960 KiB).</summary>
    public const int MaxSpirvBytes = 960 * 1024;

    /// <summary>The user values of a plane effect's shader and of a UI fill (<c>p[4]</c>).</summary>
    public const int MaxPlaneParams = 16;

    /// <summary>The user values of a mesh effect's shader (<c>p0</c>).</summary>
    public const int MaxMeshParams = 4;

    /// <summary>The user values <paramref name="kind"/> takes: static params and animated values together.</summary>
    public static int ParamsOf(ShaderKind kind) => kind == ShaderKind.WindowMesh ? MaxMeshParams : MaxPlaneParams;

    /// <summary>The name a shader of <paramref name="kind"/> includes its header by (<c>#include "koke/plane.glsl"</c>).</summary>
    public static string IncludeOf(ShaderKind kind) => kind switch
    {
        ShaderKind.WindowPlane => "koke/plane.glsl",
        ShaderKind.WindowMesh => "koke/mesh.glsl",
        ShaderKind.UiFill => "koke/ui_fill.glsl",
        _ => throw new ArgumentOutOfRangeException(nameof(kind), kind, "no kind of a shader"),
    };

    /// <summary>The GLSL header of <paramref name="kind"/>, as the SDK ships it.</summary>
    public static string Header(ShaderKind kind)
    {
        string name = $"Koke.Policy.Sdk.Shaders.glsl.{IncludeOf(kind)["koke/".Length..]}";
        using var stream = typeof(ShaderAbi).Assembly.GetManifestResourceStream(name)
            ?? throw new InvalidOperationException($"the SDK ships no {name}");
        using var reader = new StreamReader(stream);
        return reader.ReadToEnd();
    }

    internal static void CheckParams(IReadOnlyCollection<float> parameters, int max, string what)
    {
        if (parameters.Count > max) throw new ShaderException($"{what} has {parameters.Count} user values; its shader's kind takes {max}");
        if (parameters.Any(p => !float.IsFinite(p))) throw new ShaderException($"a user value of {what} is not finite");
    }
}
