// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): holds 400 MiB, more than a host may grow
// to, kept reachable through the runtime, and then throws as it is built.
using Koke.Policy.Sdk;

public static class HogsAndThrows
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        var held = new byte[400 << 20];
        for (int i = 0; i < held.Length; i += 4096) held[i] = 1;
        AppDomain.CurrentDomain.ProcessExit += (_, _) => GC.KeepAlive(held);
        throw new InvalidOperationException("the sample throws after it took 400 MiB");
    }
}
