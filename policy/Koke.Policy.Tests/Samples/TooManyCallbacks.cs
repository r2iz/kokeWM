// SPDX-License-Identifier: GPL-3.0-or-later
// A sample policy source (not compiled into the tests): declares callback 65536, over a
// generation's 65535.
using Koke.Policy.Sdk;

public sealed class TooManyCallbacks : IPolicy
{
    [PolicyEntry]
    public static IPolicy Create(PolicyContext context) => new TooManyCallbacks();

    public Decision Decide(World world, Request request) => new(new Reply.Run([]));

    public IReadOnlyList<Command> Notify(World world, Event e) => [];

    public IReadOnlyList<Command> Connected() =>
        [new Command.SetBindings([new BindingDecl("Mod+X", new BindingAction.Callback(65536), null)])];
}
