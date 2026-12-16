// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its binding's callback throws, its
// placement answers.
using Koke.Policy.Sdk;

public static class ThrowsOnBindings
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder()
        .Bind("Mod+T", _ => throw new InvalidOperationException("the sample's callback throws"))
        .Build();
}
