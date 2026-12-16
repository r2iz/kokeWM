// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Sdk = Koke.Policy.Sdk;

namespace Koke.Policy.Tests;

/// <summary>The host's parts around a policy, for the tests that serve one.</summary>
static class Hosts
{
    /// <summary>What a session serves when <paramref name="policy"/> is its built-in policy.</summary>
    public static GenerationalPolicy Serving(Sdk.IPolicy policy, string name = "koke-policy-test", TextWriter? log = null) =>
        new(_ => policy, new GenerationLoader(), null, TimeProvider.System, log ?? TextWriter.Null, name, long.MaxValue);

    /// <summary>A host of <paramref name="policy"/> alone.</summary>
    public static HostSetup Setup(Sdk.IPolicy policy, string name) => new(name, _ => policy);
}
