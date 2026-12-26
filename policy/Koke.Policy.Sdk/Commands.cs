// SPDX-License-Identifier: MIT
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk;

/// <summary>
/// What the policy has kokeWM do. kokeWM checks every command before it applies it, and drops
/// one that names a window or output that is not in the world. <see cref="Changes"/> builds them
/// from the world they change.
/// </summary>
public abstract record Command
{
    private protected Command()
    {
    }

    /// <summary>Gives window <paramref name="Id"/> the rectangle <paramref name="Rect"/>.</summary>
    public sealed record Place(WindowId Id, Rect Rect) : Command
    {
        /// <summary>How it goes there (stage 2); null: not specified.</summary>
        public Transition? Transition { get; init; }
    }

    /// <summary>
    /// Moves the pointer to a finite position in global logical pixels (stage 6).
    /// kokeWM clamps the last valid target in a batch to the nearest output. It skips
    /// warps while locked, grabbed, constrained, outside the desktop or in a pointer mode.
    /// The warp runs before any pending client resize completes.
    /// A change of window under the pointer is reported as <see cref="HoverCause.Scene"/>.
    /// </summary>
    public sealed record WarpCursor(Point Position) : Command;

    /// <summary>
    /// Tells window <paramref name="Id"/>'s client that it is tiled at <paramref name="Edges"/>
    /// (stage 6; xdg-shell's tiled states: it draws them without shadows or rounded corners and
    /// takes the size it is given), until the policy says other edges. kokeWM tells none while
    /// the window is maximized or fullscreen, and a snap zone's edges while a drop snaps it; it
    /// tells these again when the window leaves them. The edges go out with the configure of a
    /// <see cref="Place"/> or <see cref="SetState"/> of the window in the same batch, whatever
    /// their order, or in one of their own; none goes out when they do not change.
    /// </summary>
    public sealed record SetTiled(WindowId Id, TiledEdges Edges) : Command;

    /// <summary>Gives window <paramref name="Id"/> the focus.</summary>
    public sealed record Focus(WindowId Id) : Command;

    /// <summary>Puts window <paramref name="Id"/> in front of the others, with its dialogs and its parent.</summary>
    public sealed record Raise(WindowId Id) : Command;

    /// <summary>Puts window <paramref name="Id"/> behind the others, or a dialog right in front of its parent.</summary>
    public sealed record Lower(WindowId Id) : Command;

    /// <summary>Shows window <paramref name="Id"/>, or hides it (a workspace not shown, say).</summary>
    public sealed record SetVisible(WindowId Id, bool Visible) : Command;

    /// <summary>Puts window <paramref name="Id"/> in <paramref name="State"/>. Normal on a fullscreen window takes it out of fullscreen to the state it had before (a maximized window is maximized again).</summary>
    public sealed record SetState(WindowId Id, WindowState State) : Command
    {
        /// <summary>How it changes (stage 2); null: not specified.</summary>
        public Transition? Transition { get; init; }
    }

    /// <summary>Minimizes window <paramref name="Id"/>, or takes it out of being minimized.</summary>
    public sealed record SetMinimized(WindowId Id, bool Minimized) : Command
    {
        /// <summary>How it goes (stage 2); null: not specified.</summary>
        public Transition? Transition { get; init; }
    }

    /// <summary>Asks window <paramref name="Id"/>'s client to close it.</summary>
    public sealed record Close(WindowId Id) : Command;

    /// <summary>Ends the move or resize of window <paramref name="Id"/> that the user is making, where it is.</summary>
    public sealed record CancelInteractive(WindowId Id) : Command;

    /// <summary>Starts program <paramref name="Argv"/>[0] with the rest as its arguments.</summary>
    public sealed record Spawn(IReadOnlyList<string> Argv) : Command
    {
        /// <summary>Whether <paramref name="other"/> starts the same program with the same arguments.</summary>
        public bool Equals(Spawn? other) => other is not null && Argv.SequenceEqual(other.Argv);

        /// <inheritdoc/>
        public override int GetHashCode() => Argv.Count;
    }

    /// <summary>Declares the policy's key bindings, in place of the ones kokeWM has from it.</summary>
    public sealed record SetBindings(IReadOnlyList<BindingDecl> Bindings) : Command
    {
        /// <summary>Whether <paramref name="other"/> declares the same bindings in the same order.</summary>
        public bool Equals(SetBindings? other) => other is not null && Bindings.SequenceEqual(other.Bindings);

        /// <inheritdoc/>
        public override int GetHashCode() => Bindings.Count;
    }

    /// <summary>Tags window <paramref name="Id"/> with <paramref name="Tag"/> (empty takes the tag off).</summary>
    public sealed record SetTag(WindowId Id, string Tag) : Command;

    /// <summary>
    /// Declares the policy's groups in place of the ones before (stage 2): a window of a group no
    /// longer declared goes into the group its output shows.
    /// </summary>
    public sealed record DeclareGroups(IReadOnlyList<GroupDecl> Groups) : Command
    {
        /// <summary>Whether <paramref name="other"/> declares the same groups in the same order.</summary>
        public bool Equals(DeclareGroups? other) => other is not null && Groups.SequenceEqual(other.Groups);

        /// <inheritdoc/>
        public override int GetHashCode() => Groups.Count;
    }

    /// <summary>Puts window <paramref name="Id"/> into <paramref name="Group"/> (null: none) (stage 2).</summary>
    public sealed record SetGroup(WindowId Id, GroupId? Group) : Command;

    /// <summary>Output <paramref name="Output"/> shows <paramref name="Group"/> (stage 2).</summary>
    public sealed record ActivateGroup(OutputId Output, GroupId Group) : Command
    {
        /// <summary>How the switch goes; null: not specified (kokeWM's configuration).</summary>
        public Transition? Transition { get; init; }
    }

    /// <summary>Declares how kokeWM animates what it does on its own (stage 2): the first rule that matches applies.</summary>
    public sealed record SetAnimationRules(IReadOnlyList<AnimationRule> Rules) : Command
    {
        /// <summary>Whether <paramref name="other"/> declares the same rules in the same order.</summary>
        public bool Equals(SetAnimationRules? other) => other is not null && Rules.SequenceEqual(other.Rules);

        /// <inheritdoc/>
        public override int GetHashCode() => Rules.Count;
    }

    /// <summary>Declares where a move's drop snaps a window (stage 2); none: no snapping.</summary>
    public sealed record DeclareSnapZones(IReadOnlyList<SnapZone> Zones) : Command
    {
        /// <summary>Whether <paramref name="other"/> declares the same zones in the same order.</summary>
        public bool Equals(DeclareSnapZones? other) => other is not null && Zones.SequenceEqual(other.Zones);

        /// <inheritdoc/>
        public override int GetHashCode() => Zones.Count;
    }

    /// <summary>
    /// Declares slot <paramref name="Slot"/> whole, in place of what it had (stage 3): the
    /// <paramref name="Decoration"/> of the windows that match, or (null) nothing, which forgets the
    /// slot and gives its windows the next decoration that matches. <paramref name="Revision"/>
    /// (not 0) is this declaration's, another for each declaration of the slot; its patches,
    /// kokeWM's notices and events name it.
    /// </summary>
    public sealed record UiDeclare(UiSlotId Slot, uint Revision, UiDecoration? Decoration) : Command;

    /// <summary>
    /// Changes slot <paramref name="Slot"/>'s tree by <paramref name="Ops"/> (at most 1024), in
    /// order, all or none (stage 3), if the slot's declaration is still <paramref name="Revision"/>
    /// (else kokeWM refuses it as stale).
    /// </summary>
    public sealed record UiPatch(UiSlotId Slot, uint Revision, UiList<UiOp> Ops) : Command
    {
        /// <summary>
        /// A window's whole difference from the slot's tree, in place of the one before; null: the
        /// slot's own patch. kokeWM drops a window's patch for another declaration than the slot's.
        /// </summary>
        public WindowId? Window { get; init; }

        /// <summary>The <see cref="Event.UiStateNotice.RebuildId"/> a window's patch answers; null: none.</summary>
        public uint? RebuildId { get; init; }
    }

    /// <summary>
    /// Sends <paramref name="Image"/> to kokeWM (stage 3), which keeps it by its key for the
    /// declarations that name it; the host sends it as a message of its own before the commands
    /// it comes with. A decoration's images are sent by the SDK (<see cref="Decorations.DecorationComponent"/>).
    /// </summary>
    public sealed record DeclareImage(UiImage Image) : Command;

    /// <summary>
    /// Sends <paramref name="Shader"/> to kokeWM (stage 4), which checks it and keeps it by its key
    /// for the declarations that name it; the host sends it as a message of its own before the
    /// commands it comes with. A policy's shaders are sent by the SDK (<see cref="PolicyBuilder.Shaders"/>
    /// and the effects' <see cref="Effects.WindowEffect.Shader"/>), once a session or generation.
    /// </summary>
    public sealed record DeclareShader(Shaders.Shader Shader) : Command;

    /// <summary>
    /// Declares cursor <paramref name="Id"/> of the policy's (stage 3), which kokeWM draws, in
    /// place of the one of that id before; null forgets it. A reset of the declarations forgets
    /// them all (the plain cursor). A policy's cursors are declared by the SDK (<see cref="PolicyBuilder.Cursors"/>).
    /// </summary>
    public sealed record DeclareCursor(CursorId Id, CursorDecl? Cursor) : Command;

    /// <summary>
    /// Shows <paramref name="Overlay"/> as overlay <paramref name="Id"/> for its time (stage 8), in
    /// place of what that one shows; null: it fades now. It is no declaration: a reset of the
    /// declarations leaves it, and nothing brings it back. A policy's overlays are shown by the SDK
    /// (<see cref="PolicyBuilder.Overlay"/>).
    /// </summary>
    public sealed record ShowOverlay(OverlayId Id, OverlayDecl? Overlay) : Command;

    /// <summary>
    /// Declares effect <paramref name="Id"/> of the policy's (stage 4), which kokeWM runs on its
    /// own, in place of the one of that id before; null forgets it (rules that name it take their
    /// built-in effect). A reset of the declarations forgets them all. A policy's effects are
    /// declared by the SDK (<see cref="PolicyBuilder.Effects"/>).
    /// </summary>
    public sealed record DeclareEffect(EffectId Id, EffectDeclaration? Effect) : Command;

    /// <summary>
    /// Declares simulation <paramref name="Id"/> of the policy's (stage 4), which kokeWM runs while a
    /// window moves, in place of the one of that id before; null forgets it (windows that run it
    /// rest). A reset of the declarations forgets them all. A policy's simulations are declared by
    /// the SDK (<see cref="PolicyBuilder.SimulationRules"/>).
    /// </summary>
    public sealed record DeclareSimulation(Simulations.SimulationId Id, Simulations.SimulationDeclaration? Simulation) : Command;

    /// <summary>
    /// Sets what each window does while it is moved or resized (stage 4): the first of
    /// <paramref name="Rules"/> that matches. A reset of the declarations leaves none (no wobble but
    /// the default package's). Declared by the SDK (<see cref="PolicyBuilder.SimulationRules"/>).
    /// </summary>
    public sealed record SetSimulationRules(Simulations.SimulationRulesDeclaration Rules) : Command;

    /// <summary>
    /// Declares overview mode <paramref name="Id"/> of the policy's (stage 4), which kokeWM runs on
    /// its own, in place of the one of that id before; null forgets it (an open one closes first).
    /// A reset of the declarations forgets them all. A policy's modes are declared by the SDK
    /// (<see cref="PolicyBuilder.OverviewModes"/>).
    /// </summary>
    public sealed record DeclareOverview(Overview.OverviewModeId Id, Overview.OverviewDeclaration? Mode) : Command;

    /// <summary>
    /// The policy's answer to one <see cref="Event.OverviewCustom"/> of mode <paramref name="Mode"/>
    /// (stage 4): <paramref name="Answer"/>, with the Custom action's <paramref name="Instance"/> and
    /// <paramref name="Request"/> as kokeWM gave them (<see cref="Event.OverviewCustom.Close"/> and
    /// <see cref="Event.OverviewCustom.Choose"/> make it). kokeWM applies it once, while the mode it
    /// opened is open and the request has not lapsed; it drops the others.
    /// </summary>
    public sealed record AnswerOverview(Overview.OverviewModeId Mode, Overview.OverviewAnswer Answer, uint Instance, uint Request) : Command;
}

/// <summary>A key binding: kokeWM's binding spec (<c>Mod+Shift+Q</c>), what it does, and when it works.</summary>
public sealed record BindingDecl(string Spec, BindingAction Action, BindingFlags? Flags);

/// <summary>What a key binding does.</summary>
public abstract record BindingAction
{
    private protected BindingAction()
    {
    }

    /// <summary>kokeWM runs <paramref name="Action"/> on the focused window itself, without asking the policy.</summary>
    public sealed record OnFocused(WindowAction Action) : BindingAction;

    /// <summary>kokeWM asks the policy to run its callback <paramref name="Id"/> (<see cref="Request.Binding"/>).</summary>
    public sealed record Callback(uint Id) : BindingAction;
}

/// <summary>What kokeWM can run on the focused window by itself (<see cref="FocusedWindow"/>).</summary>
public abstract record WindowAction
{
    private protected WindowAction()
    {
    }

    /// <summary>Asks the window's client to close it.</summary>
    public sealed record Close : WindowAction;

    /// <summary>Puts the window in front of the others.</summary>
    public sealed record Raise : WindowAction;

    /// <summary>Puts the window behind the others.</summary>
    public sealed record Lower : WindowAction;

    /// <summary>Puts the window in <paramref name="State"/> (as <see cref="Command.SetState"/>: normal on a fullscreen window is the state it had before).</summary>
    public sealed record SetState(WindowState State) : WindowAction;

    /// <summary>Minimizes the window, or takes it out of being minimized.</summary>
    public sealed record SetMinimized(bool Minimized) : WindowAction;
}

/// <summary>When a key binding works besides the usual: none of these by default.</summary>
public sealed record BindingFlags
{
    /// <summary>kokeWM repeats it while the keys are held.</summary>
    public bool Repeat { get; init; }

    /// <summary>It works while the screen is locked.</summary>
    public bool WhenLocked { get; init; }

    /// <summary>It works while a client inhibits the shortcuts.</summary>
    public bool WhenInhibited { get; init; }
}
