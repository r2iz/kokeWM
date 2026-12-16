// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): binds no key, places at (56, 78).
using Koke.Policy.Sdk;

public static class BindsNothing
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new PolicyBuilder().Place(Placement.At(56, 78)).Build();
}
