// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry compiles GLSL with the SDK's
// helper (the tests give it a compiler that takes too long).
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Shaders;

public static class CompilesGlslAsItStarts
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        var shader = Shader.FromGlsl("#version 450\nvoid main() {}\n", ShaderKind.WindowPlane);
        return new PolicyBuilder(context).Shaders(shader).Build();
    }
}
