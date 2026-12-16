// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): hands the runtime a handler of its own
// and then throws as it is built, so that its generation never loads but stays held.
using Koke.Policy.Sdk;

public static class HoldsItselfAndThrows
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context)
    {
        AppDomain.CurrentDomain.ProcessExit += (_, _) => { };
        throw new InvalidOperationException("the sample throws after it hooked itself");
    }
}
