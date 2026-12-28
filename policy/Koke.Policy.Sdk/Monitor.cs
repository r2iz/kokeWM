// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>
/// A monitor, whichever output shows it: told apart by its serial when it has one (on any
/// connector), else by its connector. A monitor that goes and comes back is the same one.
/// </summary>
readonly record struct Monitor(string Make, string Model, string Serial, string Connector)
{
    /// <summary>The monitor <paramref name="head"/> names.</summary>
    public static Monitor Of(HeadIdentity head) =>
        head.Serial.Length > 0
            ? new(head.Make, head.Model, head.Serial, "")
            : new(head.Make, head.Model, "", head.Connector);

    /// <summary>The monitor output <paramref name="id"/> of <paramref name="world"/> shows, if the world has that output.</summary>
    public static Monitor? On(World world, OutputId? id) =>
        world.Output(id) is { } output ? Of(output.Identity) : null;

    /// <summary>
    /// Whether this is no monitor but a virtual output, which kokeWM makes anew each time: once it went, it does not
    /// come back.
    /// </summary>
    public bool IsVirtual => this is { Make: "kokeWM", Model: "Virtual" };

    /// <summary>
    /// A short name of the monitor that is the same in every process (64-bit FNV-1a of its fields,
    /// in hex), for tags that outlive the policy.
    /// </summary>
    public string Fingerprint()
    {
        ulong hash = 14695981039346656037;
        foreach (byte b in System.Text.Encoding.UTF8.GetBytes($"{Make}\n{Model}\n{Serial}\n{Connector}"))
            hash = (hash ^ b) * 1099511628211;
        return hash.ToString("x16", System.Globalization.CultureInfo.InvariantCulture);
    }
}
