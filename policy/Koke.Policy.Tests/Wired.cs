// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using Koke.Policy.Host;
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// An SDK policy asked and told in the contract's wire messages, through the host's mapping:
/// the tests of the SDK's behavior (bindings, rules, workspaces, the default policy) build their
/// worlds and check their commands as kokeWM sends and receives them.
/// </summary>
static class Wired
{
    // The commands each policy decided along with its latest answer.
    static readonly ConditionalWeakTable<Sdk.IPolicy, IReadOnlyList<Sdk.Command>> Along = new();

    public static W.Reply Decide(this Sdk.IPolicy policy, W.World world, W.Request request)
    {
        var asked = WireMapping.ToSdk(request) ?? throw new ArgumentException("a request of no kind", nameof(request));
        var decision = policy.Decide(WireMapping.ToSdk(world), asked);
        Along.AddOrUpdate(policy, decision.Along);
        return WireMapping.ToWire(decision.Reply);
    }

    public static List<W.Command> Notify(this Sdk.IPolicy policy, W.World world, W.Event e) =>
        [.. policy.Notify(WireMapping.ToSdk(world), WireMapping.ToSdk(e) ?? throw new ArgumentException("an event of no kind", nameof(e)))
            .Select(WireMapping.ToWire)];

    /// <summary>The policy's opening commands (<see cref="Sdk.IPolicy.Connected"/>).</summary>
    public static List<W.Command> Opening(this Sdk.IPolicy policy) => [.. policy.Connected().Select(WireMapping.ToWire)];

    /// <summary>The commands decided along with the latest answer, once.</summary>
    public static List<W.Command> TakeCommands(this Sdk.IPolicy policy)
    {
        if (!Along.TryGetValue(policy, out var along)) return [];
        Along.Remove(policy);
        return [.. along.Select(WireMapping.ToWire)];
    }
}
