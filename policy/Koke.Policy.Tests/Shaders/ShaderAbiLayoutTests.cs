// SPDX-License-Identifier: GPL-3.0-or-later
using System.Buffers.Binary;
using System.Text;
using Koke.Policy.Sdk.Shaders;

namespace Koke.Policy.Tests.Shaders;

/// <summary>
/// The ABI v1 headers the SDK ships, byte for byte against m7-plan 4.7 and m7-stage4-freeze 1.5:
/// each header compiled by the SDK's helper (glslc -O0 under its limits), and the push block's
/// member offsets, the bindings and the locations read back from the SPIR-V.
/// </summary>
public class ShaderAbiLayoutTests
{
    const ushort OpName = 5, OpMemberName = 6, OpTypePointer = 32, OpVariable = 59, OpDecorate = 71, OpMemberDecorate = 72;
    const uint DecorationLocation = 30, DecorationBinding = 33, DecorationDescriptorSet = 34, DecorationOffset = 35, DecorationArrayStride = 6;
    const uint StorageInput = 1, StorageOutput = 3, StoragePushConstant = 9, StorageUniformConstant = 0;

    sealed class Module
    {
        public readonly Dictionary<uint, string> Names = [];
        public readonly Dictionary<(uint Type, uint Member), string> MemberNames = [];
        public readonly Dictionary<(uint Type, uint Member), uint> Offsets = [];
        public readonly Dictionary<(uint Target, uint Decoration), uint> Decorations = [];
        public readonly Dictionary<uint, (uint Storage, uint Pointee)> Pointers = [];
        public readonly List<(uint Type, uint Id, uint Storage)> Variables = [];

        public Module(byte[] bytes)
        {
            uint Word(int i) => BinaryPrimitives.ReadUInt32LittleEndian(bytes.AsSpan(i * 4));
            string Text(int from, int to)
            {
                var raw = bytes.AsSpan((from * 4)..(to * 4));
                int end = raw.IndexOf((byte)0);
                return Encoding.UTF8.GetString(end < 0 ? raw : raw[..end]);
            }
            for (int at = 5; at < bytes.Length / 4;)
            {
                uint head = Word(at);
                int count = (int)(head >> 16);
                ushort op = (ushort)(head & 0xFFFF);
                switch (op)
                {
                    case OpName: Names[Word(at + 1)] = Text(at + 2, at + count); break;
                    case OpMemberName: MemberNames[(Word(at + 1), Word(at + 2))] = Text(at + 3, at + count); break;
                    case OpTypePointer: Pointers[Word(at + 1)] = (Word(at + 2), Word(at + 3)); break;
                    case OpVariable: Variables.Add((Word(at + 1), Word(at + 2), Word(at + 3))); break;
                    case OpDecorate when count >= 4: Decorations[(Word(at + 1), Word(at + 2))] = Word(at + 3); break;
                    case OpMemberDecorate when count >= 5 && Word(at + 3) == DecorationOffset:
                        Offsets[(Word(at + 1), Word(at + 2))] = Word(at + 4);
                        break;
                }
                at += Math.Max(count, 1);
            }
        }

        /// <summary>The push block's members by name, with their offsets, in order.</summary>
        public List<(string Name, uint Offset)> PushBlock()
        {
            var (type, _, _) = Assert.Single(Variables, v => v.Storage == StoragePushConstant);
            uint block = Pointers[type].Pointee;
            return [.. MemberNames.Where(m => m.Key.Type == block).OrderBy(m => m.Key.Member).Select(m => (m.Value, Offsets[(block, m.Key.Member)]))];
        }

        /// <summary>The variables of a storage class by name, with a decoration of each.</summary>
        public Dictionary<string, uint?> Of(uint storage, uint decoration) =>
            Variables.Where(v => v.Storage == storage && Names.ContainsKey(v.Id))
                .ToDictionary(v => Names[v.Id], v => Decorations.TryGetValue((v.Id, decoration), out var d) ? d : (uint?)null);
    }

    static Module Compiled(ShaderKind kind, string body, string defines = "") =>
        new(Shader.FromGlsl(
            $"#version 450\n#extension GL_GOOGLE_include_directive : require\n{defines}#include \"{ShaderAbi.IncludeOf(kind)}\"\nvoid main() {{ {body} }}\n",
            kind).Spirv.ToArray());

    [Fact]
    public void ThePlaneHeadersPushBlockIsPlaneVertsHeadThenTimeSizeAndSixteenValues()
    {
        var module = Compiled(ShaderKind.WindowPlane, "koke_out = texture(koke_second, koke_uv(v_local)) * p[3] * koke_tpsx * koke_size;", "#define KOKE_SECOND\n");
        Assert.Equal(
            [("koke_corner", 0u), ("koke_drawn", 64u), ("koke_plane", 80u), ("koke_radii", 96u), ("koke_tint", 112u),
             ("koke_uv_origin", 128u), ("koke_uv_s", 136u), ("koke_uv_t", 144u), ("koke_tpsx", 160u), ("koke_size", 176u), ("p", 192u)],
            module.PushBlock());
        Assert.Equal(new Dictionary<string, uint?> { ["koke_window"] = 0, ["koke_second"] = 1 }, module.Of(StorageUniformConstant, DecorationBinding));
        Assert.Equal(new Dictionary<string, uint?> { ["koke_window"] = 0, ["koke_second"] = 0 }, module.Of(StorageUniformConstant, DecorationDescriptorSet));
        Assert.Equal(new Dictionary<string, uint?> { ["v_local"] = 0 }, module.Of(StorageInput, DecorationLocation));
        Assert.Equal(new Dictionary<string, uint?> { ["koke_out"] = 0 }, module.Of(StorageOutput, DecorationLocation));
        Assert.Equal([16u], module.Decorations.Where(d => d.Key.Decoration == DecorationArrayStride).Select(d => d.Value).Distinct());
    }

    [Fact]
    public void TheMeshHeadersPushBlockIsMeshVertsThenFourValues()
    {
        var module = Compiled(ShaderKind.WindowMesh, "koke_out = texture(koke_window, koke_uv(v_local)) * p0;");
        Assert.Equal(
            [("koke_points_a", 0u), ("koke_ndc", 64u), ("koke_plane", 80u), ("koke_radii", 96u), ("koke_tint", 112u),
             ("koke_uv_origin", 128u), ("koke_uv_s", 136u), ("koke_uv_t", 144u), ("koke_points_b", 160u),
             ("koke_mesh_kind", 224u), ("koke_mesh_t", 228u), ("koke_margin", 232u), ("koke_cells", 236u), ("p0", 240u)],
            module.PushBlock());
        Assert.Equal(new Dictionary<string, uint?> { ["koke_window"] = 0 }, module.Of(StorageUniformConstant, DecorationBinding));
        Assert.Equal(new Dictionary<string, uint?> { ["v_local"] = 0 }, module.Of(StorageInput, DecorationLocation));
        Assert.Equal(new Dictionary<string, uint?> { ["koke_out"] = 0 }, module.Of(StorageOutput, DecorationLocation));
    }

    [Fact]
    public void TheUiFillHeadersPushBlockIsTheUiFillAbiWithBindingOneAlone()
    {
        var module = Compiled(ShaderKind.UiFill, "koke_out = texture(koke_backdrop, v_local) * p[3] * koke_size * koke_tsx * float(koke_state.y);", "#define KOKE_BACKDROP\n");
        Assert.Equal(
            [("koke_corner", 0u), ("koke_drawn", 64u), ("koke_size", 80u), ("koke_tsx", 96u), ("koke_state", 112u), ("p", 128u)],
            module.PushBlock());
        Assert.Equal(new Dictionary<string, uint?> { ["koke_backdrop"] = 1 }, module.Of(StorageUniformConstant, DecorationBinding));
        Assert.Equal(new Dictionary<string, uint?> { ["v_local"] = 0 }, module.Of(StorageInput, DecorationLocation));
        Assert.Equal(new Dictionary<string, uint?> { ["koke_out"] = 0 }, module.Of(StorageOutput, DecorationLocation));
        Assert.Empty(Compiled(ShaderKind.UiFill, "koke_out = p[0];").Of(StorageUniformConstant, DecorationBinding));
    }
}
