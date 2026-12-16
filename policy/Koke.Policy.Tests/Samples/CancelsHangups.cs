// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): binds Mod+1 and Mod+2 as Binds does, and
// cancels SIGHUP with a handler of its own, so that a hangup does not end its host; the handler
// makes the file that KOKE_TEST_HUNG_UP names, if it is set, to say it ran.
using System.Runtime.InteropServices;
using Koke.Policy.Sdk;

public static class CancelsHangups
{
    // Held: a registration that is collected is undone.
    static PosixSignalRegistration? s_hangups;

    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        var seen = Environment.GetEnvironmentVariable("KOKE_TEST_HUNG_UP");
        s_hangups ??= PosixSignalRegistration.Create(PosixSignal.SIGHUP, signal =>
        {
            signal.Cancel = true;
            if (seen is not null) File.WriteAllText(seen, "");
        });
        return new PolicyBuilder()
            .Place(Placement.At(12, 34))
            .Bind("Mod+1", c => c.Spawn("one"))
            .Bind("Mod+2", c => c.Spawn("two"))
            .Build();
    }
}
