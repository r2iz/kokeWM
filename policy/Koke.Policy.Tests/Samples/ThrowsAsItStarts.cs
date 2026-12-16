// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): its entry throws.
using Koke.Policy.Sdk;

public static class ThrowsAsItStarts
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => throw new InvalidOperationException("the sample throws as it starts");
}
