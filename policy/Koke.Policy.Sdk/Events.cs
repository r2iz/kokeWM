// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>Why a window changed.</summary>
public enum ChangeReason
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>Its client changed it (its title, its size mode).</summary>
    Client = 1,
    /// <summary>A command of the policy.</summary>
    Policy = 2,
    /// <summary>The user moved or resized it.</summary>
    Interactive = 3,
    /// <summary>kokeWM moved it onto another output (its own went away) or back.</summary>
    Rehomed = 4,
}

/// <summary>Why kokeWM told the window under the pointer (<see cref="Event.PointerHover"/>, stage 5).</summary>
public enum HoverCause
{
    /// <summary>The pointer moved onto another window than the one last told, or off every window.</summary>
    Motion = 1,
    /// <summary>
    /// The window under a still pointer is another than the one last told (a window was raised,
    /// lowered, hidden, shown, moved, mapped or closed, a workspace switched), or a hold or policy warp
    /// ended over another; and after each start of a session and each time the user gives
    /// the policy back, the window under the pointer, even the same one or none.
    /// </summary>
    Scene = 2,
    /// <summary>
    /// The pointer moved within the window last told, which does not have the focus: told only for
    /// the first motion after a change of the focus or a <see cref="Scene"/> notice.
    /// </summary>
    MotionUnfocused = 3,
}

/// <summary>The edges a resize moves.</summary>
public readonly record struct ResizeEdges(bool Top, bool Bottom, bool Left, bool Right);

/// <summary>Whether the session is locked.</summary>
public enum SessionState
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>The screen was locked.</summary>
    Locked = 1,
    /// <summary>The screen was unlocked.</summary>
    Unlocked = 2,
}

/// <summary>Why kokeWM refused a binding the policy declared.</summary>
public enum BindingRefusal
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary>Its keys cannot be read: an unknown key or modifier, or modifiers alone.</summary>
    Unreadable = 1,
    /// <summary>Its keys are one of kokeWM's fixed emergency combinations.</summary>
    Emergency = 2,
    /// <summary>The configuration binds its keys (the configuration's bindings win).</summary>
    Configured = 3,
    /// <summary>An earlier declaration of the policy binds the same keys (written another way).</summary>
    Duplicate = 4,
    /// <summary>Its key is the input method's (Zenkaku_Hankaku, Henkan…), which a policy never binds.</summary>
    InputMethodKey = 5,
}

/// <summary>
/// A binding kokeWM refused: its keys, why, and kokeWM's words for it (empty for the later ones of
/// very many).
/// </summary>
public sealed record RefusedBinding(string Spec, BindingRefusal Reason, string Detail);

/// <summary>Which declaration kokeWM refused part of.</summary>
public enum DeclarationKind
{
    /// <summary>Not told.</summary>
    Unspecified = 0,
    /// <summary><see cref="Command.SetAnimationRules"/>.</summary>
    AnimationRule = 1,
    /// <summary><see cref="Command.DeclareSnapZones"/>.</summary>
    SnapZone = 2,
    /// <summary><see cref="Command.DeclareGroups"/>.</summary>
    Group = 3,
    /// <summary><see cref="Command.DeclareCursor"/>: a decoration cursor of the policy's (stage 3; <see cref="PolicyBuilder.Cursors"/>).</summary>
    Cursor = 4,
    /// <summary>An image the policy's UI names (stage 3).</summary>
    Image = 5,
    /// <summary><see cref="Command.UiDeclare"/> and <see cref="Command.UiPatch"/> (stage 3).</summary>
    Ui = 6,
    /// <summary>An effect the policy declared (stage 4).</summary>
    Effect = 7,
    /// <summary>A simulation the policy declared (stage 4).</summary>
    Simulation = 8,
    /// <summary>The policy's simulation rules (stage 4): <see cref="RefusedDeclaration.Index"/> is the rule's place.</summary>
    SimulationRule = 9,
    /// <summary>An overview mode the policy declared (stage 4).</summary>
    Overview = 10,
    /// <summary>A shader the policy sent (stage 4): <see cref="RefusedDeclaration.Shader"/> is its key.</summary>
    Shader = 11,
    /// <summary>An overlay the policy showed (stage 8): <see cref="RefusedDeclaration.DeclaredId"/> is its <see cref="OverlayId"/>'s value.</summary>
    Overlay = 12,
}

/// <summary>Why kokeWM refused a declaration (stage 3).</summary>
public enum DeclarationRefusal
{
    /// <summary>It is past a cap or against the UI's rules: the detail says which.</summary>
    Invalid = 1,
    /// <summary>It would take kokeWM past its whole budget of declarations: the detail says which.</summary>
    Budget = 2,
    /// <summary>It names an image kokeWM does not hold (<see cref="RefusedDeclaration.Image"/>): the policy sends the image and the declaration again.</summary>
    UnknownImage = 3,
    /// <summary>A slot's patch is for another declaration of the slot than its current one (<see cref="RefusedDeclaration.Slot"/>): the policy declares the slot again.</summary>
    Stale = 4,
    /// <summary>It names a shader kokeWM was not sent on this connection (stage 4; <see cref="RefusedDeclaration.Shader"/>): the SDK sends it again with its next declarations.</summary>
    UnknownShader = 5,
    /// <summary>It names an effect kokeWM does not hold (stage 4): the policy declares it and the declaration again.</summary>
    UnknownEffect = 6,
}

/// <summary>
/// A part of a declaration kokeWM refused: which, its place in the declaration's list (a UI
/// command's place in its commands; an image's, 0), and kokeWM's words for why (empty for the
/// later ones of very many).
/// </summary>
public sealed record RefusedDeclaration(DeclarationKind Kind, uint Index, string Detail)
{
    /// <summary>Why, for the policy to act on (stage 3); null: kokeWM's words alone.</summary>
    public DeclarationRefusal? Reason { get; init; }

    /// <summary>The image kokeWM does not hold (<see cref="DeclarationRefusal.UnknownImage"/>); null otherwise.</summary>
    public UiImageKey? Image { get; init; }

    /// <summary>The slot of a refused UI command (stage 3); null: no UI command.</summary>
    public UiSlotId? Slot { get; init; }

    /// <summary>
    /// The id of a refused declaration that has one (stage 4: an <see cref="Effects.EffectId"/>'s
    /// value, of kind <see cref="DeclarationKind.Effect"/>), or of the effect kokeWM does not hold
    /// (<see cref="DeclarationRefusal.UnknownEffect"/>); null: none.
    /// </summary>
    public uint? DeclaredId { get; init; }

    /// <summary>The key of a refused shader (<see cref="DeclarationKind.Shader"/>) or of the shader kokeWM was not sent (<see cref="DeclarationRefusal.UnknownShader"/>; stage 4); null otherwise.</summary>
    public Shaders.ShaderKey? Shader { get; init; }
}

/// <summary>What kokeWM tells the policy (<see cref="IPolicy.Notify"/>); the world it comes with already shows it.</summary>
public abstract record Event
{
    private protected Event()
    {
    }

    /// <summary>A window was shown for the first time.</summary>
    public sealed record WindowMapped(WindowInfo Window) : Event;

    /// <summary>A window went (its id is not used again).</summary>
    public sealed record WindowUnmapped(WindowId Id) : Event;

    /// <summary>A window changed, and why.</summary>
    public sealed record WindowChanged(WindowInfo Window, ChangeReason Reason) : Event
    {
        /// <summary>The snap zone a move's drop snapped it to (stage 2; <see cref="ChangeReason.Interactive"/>); null: none.</summary>
        public uint? SnapZone { get; init; }

        /// <summary>
        /// The policy's overview mode whose send (<see cref="global::Koke.Policy.Sdk.Overview.OverviewAction.SendWindow"/>)
        /// moved it into another group or place (stage 5; <see cref="ChangeReason.Interactive"/>);
        /// null: no send. A session of stage 4 or lower is told the same change without it.
        /// </summary>
        public Overview.OverviewModeId? Overview { get; init; }
    }

    /// <summary>kokeWM gave window <paramref name="Id"/> another rectangle than the policy asked for.</summary>
    public sealed record GeometryTaken(WindowId Id, Rect Rect) : Event;

    /// <summary>Another window has the focus, or (null) none.</summary>
    public sealed record FocusChanged(WindowId? Id) : Event;

    /// <summary>The outputs changed: these are all of them now.</summary>
    public sealed record OutputsChanged(IReadOnlyList<OutputInfo> Outputs) : Event
    {
        /// <summary>Whether <paramref name="other"/> tells the same outputs.</summary>
        public bool Equals(OutputsChanged? other) => other is not null && Outputs.SequenceEqual(other.Outputs);

        /// <inheritdoc/>
        public override int GetHashCode() => Outputs.Count;
    }

    /// <summary>
    /// The user started moving window <paramref name="Id"/> (<paramref name="Resize"/> null) or
    /// resizing it by <paramref name="Resize"/>.
    /// </summary>
    public sealed record InteractiveStarted(WindowId Id, ResizeEdges? Resize) : Event;

    /// <summary>Every modifier key is up.</summary>
    public sealed record ModifiersReleased : Event;

    /// <summary>The session was locked or unlocked.</summary>
    public sealed record SessionChanged(SessionState State) : Event;

    /// <summary>
    /// kokeWM read the policy's bindings and refused these: told after every declaration, empty
    /// when it bound them all.
    /// </summary>
    public sealed record BindingsRefused(IReadOnlyList<RefusedBinding> Bindings) : Event
    {
        /// <summary>Whether <paramref name="other"/> tells the same refusals.</summary>
        public bool Equals(BindingsRefused? other) => other is not null && Bindings.SequenceEqual(other.Bindings);

        /// <inheritdoc/>
        public override int GetHashCode() => Bindings.Count;
    }

    /// <summary>
    /// kokeWM read a declaration of the policy's and refused these parts of it, taking the others
    /// (stage 2). Very many are told in several of these, in order.
    /// </summary>
    public sealed record DeclarationsRefused(IReadOnlyList<RefusedDeclaration> Declarations) : Event
    {
        /// <summary>Whether <paramref name="other"/> tells the same refusals.</summary>
        public bool Equals(DeclarationsRefused? other) => other is not null && Declarations.SequenceEqual(other.Declarations);

        /// <inheritdoc/>
        public override int GetHashCode() => Declarations.Count;
    }

    /// <summary>
    /// kokeWM dropped the policy's answer to a request, and the commands decided along with it
    /// (it came late, was of another kind, or an activation kokeWM's own rules held off; stage 2).
    /// </summary>
    public sealed record AnswerDropped : Event;

    /// <summary>
    /// kokeWM no longer holds the images of <paramref name="Keys"/> (stage 3): the policy sends
    /// them again before its declarations name them.
    /// </summary>
    public sealed record ImagesEvicted(UiList<UiImageKey> Keys) : Event;

    /// <summary>
    /// The user clicked <paramref name="Button"/> (<c>BTN_LEFT</c>, <c>BTN_RIGHT</c> or
    /// <c>BTN_MIDDLE</c>) on <see cref="UiRole.Custom"/> node <paramref name="Node"/> of
    /// <paramref name="Window"/>'s decoration from slot <paramref name="Slot"/>, as its
    /// declaration <paramref name="Revision"/> had it (stage 3).
    /// </summary>
    public sealed record UiClicked(UiSlotId Slot, WindowId Window, UiNodeId Node, uint Button, uint Revision) : Event;

    /// <summary>
    /// What <paramref name="Window"/>'s decoration from slot <paramref name="Slot"/> (of declaration
    /// <paramref name="Revision"/>) is to be rebuilt from (stage 3): the values of the declaration's
    /// <see cref="UiRebuildInputs.Atoms"/>, in order, when the window starts to use the slot and when
    /// they change (its title and app id are in the world). The policy answers with the window's
    /// <see cref="Command.UiPatch"/> that names <paramref name="RebuildId"/>.
    /// </summary>
    public sealed record UiStateNotice(UiSlotId Slot, WindowId Window, UiList<bool> Atoms, uint Revision, uint RebuildId) : Event;

    /// <summary>
    /// The user took an input of open overview mode <paramref name="Mode"/> on output
    /// <paramref name="Output"/> whose action is <see cref="Overview.OverviewAction.Custom"/> number
    /// <paramref name="Action"/> (stage 4), on the mode's declaration <paramref name="Revision"/>;
    /// <see cref="Window"/> or <see cref="Group"/> is what was chosen then. The scene stays as it is
    /// until the policy answers once: <see cref="Close"/> or <see cref="Choose"/>, which carry
    /// kokeWM's <paramref name="Instance"/> (the mode's opening) and <paramref name="Request"/> back
    /// unchanged. The request lapses when the mode ends, the connection changes or kokeWM's
    /// deadline passes; a policy that does not answer leaves the mode open.
    /// </summary>
    public sealed record OverviewCustom(Overview.OverviewModeId Mode, uint Action, OutputId Output, uint Revision, uint Instance, uint Request) : Event
    {
        /// <summary>The chosen window, if a window was chosen.</summary>
        public WindowId? Window { get; init; }

        /// <summary>The chosen group, if a group was chosen.</summary>
        public GroupId? Group { get; init; }

        /// <summary>The answer that closes the mode without choosing.</summary>
        public Command.AnswerOverview Close() => new(Mode, Overview.OverviewAnswer.Close, Instance, Request);

        /// <summary>The answer that chooses what the action was on (<see cref="Window"/> or <see cref="Group"/>).</summary>
        public Command.AnswerOverview Choose() => new(Mode, Overview.OverviewAnswer.Choose, Instance, Request);
    }

    /// <summary>
    /// kokeWM's checks refused the policy's shader of <paramref name="Key"/> (stage 4) for
    /// <paramref name="Reason"/>, with the checker's words <paramref name="Log"/> (at most 4 KiB):
    /// the effects that name it run their fallback, and the UI fills that name it draw nothing.
    /// kokeWM answers the same key the same way again (until a restart, for some reasons).
    /// </summary>
    public sealed record ShaderRejected(Shaders.ShaderKey Key, Shaders.ShaderRejection Reason, string Log) : Event;

    /// <summary>
    /// The window under the pointer is <paramref name="Window"/>, told for <paramref name="Cause"/>
    /// (stage 5); null: none (the desktop, a layer surface such as a panel or a launcher, the lock
    /// screen, a mode of kokeWM's that holds the pointer, or outside the outputs). A window is its
    /// surfaces, popups and decoration. kokeWM tells nothing while the pointer is held (a button is
    /// down, a window is moved or resized, a popup grab holds), and does not wait for the policy:
    /// keys typed before its answer go where the focus was. The world it comes with has the pointer
    /// where it is. <see cref="PolicyBuilder.FocusFollowsMouse"/> gives such a window the focus.
    /// </summary>
    public sealed record PointerHover(WindowId? Window, HoverCause Cause) : Event;

    /// <summary>
    /// A client rang the bell for <paramref name="Window"/> (xdg-system-bell-v1; stage 7); null: it
    /// named no window, or one not mapped. kokeWM tells at most one ring of a client in 500 ms,
    /// also while the screen is locked and whether or not it shows the bell itself.
    /// </summary>
    public sealed record Bell(WindowId? Window) : Event;

    /// <summary>
    /// The user sent the policy a message (<c>kokectl policy message NAME [BODY]</c>; stage 8): a
    /// <paramref name="Name"/> of 1 to 64 UTF-8 bytes without control characters, and a
    /// <paramref name="Body"/> of at most 4096, whose meaning is the policy's own. Any program of the
    /// user's can send one, also while the screen is locked, so the body is input to check, not to
    /// trust. kokeWM passes at most 64 on a second and waits for no answer.
    /// </summary>
    public sealed record Message(string Name, string Body) : Event;
}
