// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

/// <summary>What a new window's client said of it before it is shown.</summary>
public sealed record ManageHints
{
    /// <summary>Its client's application id (<c>app_id</c>).</summary>
    public string AppId { get; init; } = "";

    /// <summary>Its title.</summary>
    public string Title { get; init; } = "";

    /// <summary>The window it is a dialog of, if any.</summary>
    public WindowId? Parent { get; init; }

    /// <summary>The size its client chose, if it chose one.</summary>
    public Size? Size { get; init; }

    /// <summary>Its minimum size, if any.</summary>
    public Size? MinSize { get; init; }

    /// <summary>Its maximum size, if any.</summary>
    public Size? MaxSize { get; init; }

    /// <summary>The size mode its client asked for, <see cref="WindowState.Unspecified"/> when none.</summary>
    public WindowState Requested { get; init; }

    /// <summary>Its client says it is a modal dialog of its <see cref="Parent"/> (stage 7), as <see cref="WindowInfo.Modal"/>.</summary>
    public bool Modal { get; init; }

    /// <summary>What its client calls this toplevel among its own (stage 7), as <see cref="WindowInfo.ToplevelTag"/>; empty: it said nothing.</summary>
    public string ToplevelTag { get; init; } = "";

    /// <summary>The same for a person to read (stage 7), as <see cref="WindowInfo.ToplevelDescription"/>; empty: it said nothing.</summary>
    public string ToplevelDescription { get; init; } = "";
}

/// <summary>What kokeWM knows of the client that asked to activate a window.</summary>
/// <param name="FromFocused">The client held the keyboard when it asked.</param>
/// <remarks>
/// Its equality, as a record's, takes every property, <see cref="ActivationToken.FromPress"/> too
/// (stage 5): <c>new ActivationToken(true) { FromPress = true }</c> does not equal
/// <c>new ActivationToken(true)</c>. A rule that cares only whether the client held the keyboard
/// reads <see cref="ActivationToken.FromFocused"/> (as <see cref="Activation.FromFocused"/> does)
/// rather than comparing the token with one it makes. Its constructor, deconstruction and
/// <c>with</c> are as they were before <see cref="ActivationToken.FromPress"/>.
/// </remarks>
public sealed record ActivationToken(bool FromFocused)
{
    /// <summary>
    /// The token was made with the serial of a press (a pointer button going down; a touch point
    /// coming down, once kokeWM takes touch input) on a surface of the client that made it, on the
    /// token's seat, less than a token's lifetime (30 s) before, and that press was the seat's
    /// latest press or key: no other button or device key went down on that seat between the press
    /// and the token's making (a notification or a panel the user just clicked). Fixed when the
    /// token is made, as <see cref="FromFocused"/> is. Stage 5: false whenever kokeWM does not tell
    /// it (a session below stage 5, or a kokeWM older than this fact).
    /// </summary>
    public bool FromPress { get; init; }
}

/// <summary>What kokeWM waits for the policy to decide (<see cref="IPolicy.Decide"/>).</summary>
public abstract record Request
{
    private protected Request()
    {
    }

    /// <summary>How window <paramref name="Id"/> starts, before it is shown: answered with <see cref="Reply.Manage"/>.</summary>
    public sealed record Manage(WindowId Id, ManageHints Hints) : Request;

    /// <summary>
    /// The user pressed keys the policy bound to <paramref name="Callback"/> (kokeWM holds the
    /// input that follows until the answer): answered with <see cref="Reply.Run"/>.
    /// </summary>
    public sealed record Binding(uint Callback) : Request;

    /// <summary>
    /// A client, or the user, asks to activate window <paramref name="Id"/>: answered with
    /// <see cref="Reply.Allow"/>. A client's <paramref name="Token"/> (the user's pick has none: not
    /// from the focused client).
    /// </summary>
    public sealed record Activate(WindowId Id, ActivationToken Token) : Request
    {
        /// <summary>Who asks (stage 2; stage 1: a client).</summary>
        public ActivationSource Source { get; init; } = ActivationSource.Client;

        /// <summary>The policy's overview mode the user picked the window in (stage 4); null: none of its modes.</summary>
        public Overview.OverviewModeId? Mode { get; init; }
    }

    /// <summary>
    /// kokeWM asks whether output <paramref name="Output"/> may show group <paramref name="Group"/>
    /// (the user picked it in an overview, say; stage 2): answered with <see cref="Reply.ActivateGroup"/>.
    /// </summary>
    public sealed record ActivateGroup(OutputId Output, GroupId Group, GroupSwitchCause Cause) : Request
    {
        /// <summary>The policy's overview mode the user picked the group in (stage 4); null: none of its modes.</summary>
        public Overview.OverviewModeId? Mode { get; init; }
    }

    /// <summary>
    /// A taskbar (wlr-foreign-toplevel-management) asks to do <paramref name="Action"/> to window
    /// <paramref name="Id"/> (stage 3): answered with <see cref="Reply.Allow"/>, by
    /// <see cref="IPolicy.DecideToplevel"/>.
    /// </summary>
    public sealed record Toplevel(WindowId Id, ToplevelAction Action) : Request;
}

/// <summary>What a taskbar asks to do to a window (stage 3; <see cref="Request.Toplevel"/>).</summary>
public abstract record ToplevelAction
{
    private protected ToplevelAction()
    {
    }

    /// <summary>Activate it: restore it from minimized, show its group, raise and focus it.</summary>
    public sealed record Activate : ToplevelAction;

    /// <summary>Ask its client to close it.</summary>
    public sealed record Close : ToplevelAction;

    /// <summary>
    /// Minimize it (asked only of a window that is not minimized), or take it out of being minimized
    /// (asked only of a minimized window). kokeWM finishes an allowed restore as an
    /// <see cref="Activate"/> (restored, shown, its group shown, raised and focused; a window no longer
    /// mapped is only restored), for every stage from 3.
    /// </summary>
    public sealed record SetMinimized(bool Minimized) : ToplevelAction;

    /// <summary>Maximize it, or take it back from maximized.</summary>
    public sealed record SetMaximized(bool Maximized) : ToplevelAction;

    /// <summary>
    /// Make it fullscreen on <paramref name="Output"/> (null: the one it is on), or take it back
    /// from fullscreen (no output then).
    /// </summary>
    public sealed record SetFullscreen(bool Fullscreen, OutputId? Output) : ToplevelAction;
}

/// <summary>Who decorates a window.</summary>
public enum DecorationMode
{
    /// <summary>Not said.</summary>
    Unspecified = 0,
    /// <summary>Its client.</summary>
    Client = 1,
    /// <summary>kokeWM.</summary>
    Server = 2,
}

/// <summary>The policy's answer to a <see cref="Request"/>, of the request's kind.</summary>
public abstract record Reply
{
    private protected Reply()
    {
    }

    /// <summary>
    /// How a new window starts: its corner at (<paramref name="X"/>, <paramref name="Y"/>), at
    /// <paramref name="Size"/> (null: the size its client chooses), in <paramref name="State"/>,
    /// with the focus or not, decorated by <paramref name="Decoration"/>.
    /// </summary>
    public sealed record Manage(double X, double Y, Size? Size, WindowState State, bool Focus, DecorationMode Decoration) : Reply
    {
        /// <summary>How it opens (stage 2); null: not specified.</summary>
        public Transition? Open { get; init; }

        /// <summary>Its group (stage 2); null: the group its output shows.</summary>
        public GroupId? Group { get; init; }

        /// <summary>
        /// The edges its initial configure says it is tiled at (stage 6; none by default), as
        /// <see cref="Command.SetTiled"/> says them later.
        /// </summary>
        public TiledEdges Tiled { get; init; }
    }

    /// <summary>The commands a binding's callback runs.</summary>
    public sealed record Run(IReadOnlyList<Command> Commands) : Reply
    {
        /// <summary>Whether <paramref name="other"/> runs the same commands.</summary>
        public bool Equals(Run? other) => other is not null && Commands.SequenceEqual(other.Commands);

        /// <inheritdoc/>
        public override int GetHashCode() => Commands.Count;
    }

    /// <summary>Whether the activation is allowed.</summary>
    public sealed record Allow(bool Allowed) : Reply;

    /// <summary>Whether the output may show the group (stage 2).</summary>
    public sealed record ActivateGroup(bool Allowed) : Reply
    {
        /// <summary>How the switch goes; null: not specified.</summary>
        public Transition? Transition { get; init; }
    }
}

/// <summary>
/// The policy's answer to a request, and the commands it decided along with it
/// (<paramref name="Along"/>): what an activation it allowed needs for the window to be seen
/// (its workspace shown, say). The host sends them with the answer. In the contract's first
/// stage (ADR-022), kokeWM applies them as the policy's own commands, even when the answer comes
/// after its budget and is dropped, or kokeWM's typing rule holds the activation off; from the
/// second, they apply with the answer or not at all. While the user has handed policy control to
/// FloatingPolicy (Mod+Ctrl+Shift+P), kokeWM drops everything the host sends, these included.
/// </summary>
public sealed record Decision(Reply Reply, IReadOnlyList<Command> Along)
{
    /// <summary>The answer <paramref name="reply"/>, with no commands along.</summary>
    public Decision(Reply reply)
        : this(reply, [])
    {
    }

    /// <summary>Whether <paramref name="other"/> is the same answer with the same commands along.</summary>
    public bool Equals(Decision? other) => other is not null && Reply.Equals(other.Reply) && Along.SequenceEqual(other.Along);

    /// <inheritdoc/>
    public override int GetHashCode() => HashCode.Combine(Reply, Along.Count);
}
