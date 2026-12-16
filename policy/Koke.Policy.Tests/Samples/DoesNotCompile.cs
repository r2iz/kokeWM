// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): line 9 names a method there is not.
using Koke.Policy.Sdk;

public static class DoesNotCompile
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) =>
        new PolicyBuilder().Bind("Mod+Q", FocusedWindow.Clos()).Build();
}
