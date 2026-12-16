// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry makes the file that
// KOKE_TEST_IN_CALL names, to say it runs, and never returns.
using Koke.Policy.Sdk;

public static class SaysItHangsAsItStarts
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        File.WriteAllText(Environment.GetEnvironmentVariable("KOKE_TEST_IN_CALL") ?? throw new InvalidOperationException("KOKE_TEST_IN_CALL is not set"), "");
        Thread.Sleep(Timeout.Infinite);
        throw new InvalidOperationException("never");
    }
}
