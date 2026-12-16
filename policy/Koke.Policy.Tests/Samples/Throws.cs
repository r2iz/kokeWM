// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): every decision and event throws.
using Koke.Policy.Sdk;

public sealed class Throws : IPolicy
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new Throws();

    public Decision Decide(World world, Request request) => throw new InvalidOperationException("the sample throws in Decide");

    public IReadOnlyList<Command> Notify(World world, Event e) => throw new InvalidOperationException("the sample throws in Notify");

    public IReadOnlyList<Command> Connected() =>
        [new Command.SetBindings([new BindingDecl("Mod+T", new BindingAction.Callback(1), null)])];
}
