// SPDX-License-Identifier: GPL-3.0-or-later
using System.Runtime.CompilerServices;
using Koke.Policy.Compiler;
using Koke.Policy.Default;
using Koke.Policy.Defaults;
using Koke.Policy.Host;

// kokeWM's policy host for a policy's source (m3-plan 3.29–3.32, 4.5, H5): the places come from
// kokeWM in the environment, and the host looks for none itself. Without them the built-in
// default policy runs alone, and Roslyn is not loaded. KOKE_POLICY_STATUS names the status file
// (with or without a source), KOKE_POLICY_WATCH=0 builds the source at the start only,
// KOKE_POLICY_NOTIFY=1 makes each problem a desktop notification too ([policy] watch, notify), and
// KOKE_POLICY_RETRY=1, which kokeWM sets when the user restarted the policy, tries a source put
// aside after it failed again.
const string Name = "koke-policy";
string? source = Place("KOKE_POLICY_SOURCE"), state = Place("KOKE_POLICY_STATE"), cache = Place("KOKE_POLICY_CACHE");
var setup = new HostSetup(Name, DefaultPolicy.Create)
{
    StatusPath = Place("KOKE_POLICY_STATUS"),
    Watch = Environment.GetEnvironmentVariable("KOKE_POLICY_WATCH") != "0",
    Retry = Environment.GetEnvironmentVariable("KOKE_POLICY_RETRY") == "1",
    Notify = Environment.GetEnvironmentVariable("KOKE_POLICY_NOTIFY") == "1",
    // Every policy built with the SDK declares it on a connection of stage 4 unless it opts out.
    DefaultPackage = DefaultEffects.Package,
};
if (source is null || state is null || cache is null)
{
    Console.Error.WriteLine($"{Name}: KOKE_POLICY_SOURCE, KOKE_POLICY_STATE and KOKE_POLICY_CACHE are not all set; " +
        "the built-in default policy runs alone");
}
else
{
    setup = setup with { SourceDirectory = source, StateDirectory = state, Generations = () => Compiled(cache) };
}
return await PolicyHost.RunAsync(setup);

// An absolute path from the environment, or null.
static string? Place(string variable) =>
    Environment.GetEnvironmentVariable(variable) is { Length: > 0 } path && Path.IsPathFullyQualified(path) ? path : null;

// In a method of its own, so that Roslyn loads only when a source is built.
[MethodImpl(MethodImplOptions.NoInlining)]
static IGenerationSource Compiled(string cache) => CompiledGenerations.Open(cache, Console.Error);
