// SPDX-License-Identifier: MIT
using System.Text;
using Koke.Policy.Sdk.Effects;

namespace Koke.Policy.Sdk.Overview;

/// <summary>Identifies an overview mode the policy declares (stage 4): <see cref="PolicyBuilder.OverviewModes"/> numbers them 1 on, in their order.</summary>
public readonly record struct OverviewModeId(uint Value);

/// <summary>Where an overview mode's items come from (m7-plan 4.6).</summary>
public enum OverviewSource
{
    /// <summary>The policy's grid of groups (its declared cells); a change of the grid ends the mode.</summary>
    GroupGrid = 1,
    /// <summary>The output's row of groups, from the one shown when it opened.</summary>
    GroupRow = 2,
    /// <summary>The output's windows, minimized and hidden ones too.</summary>
    OutputWindows = 3,
    /// <summary>The output's shown windows.</summary>
    ShownOutputWindows = 4,
}

/// <summary>When a choice closes the mode.</summary>
public enum OverviewClosing
{
    /// <summary>At once.</summary>
    AtOnce = 1,
    /// <summary>
    /// After its closing motion; a refusal moves back from where it is. A mode of windows
    /// (<see cref="OverviewSource.OutputWindows"/>, <see cref="OverviewSource.ShownOutputWindows"/>)
    /// gives the keyboard back while its closing draws: at a cancel at once, at the policy's
    /// answer to a choice; a closing that ends before the answer gives it back at its end, to the
    /// window that has the focus then (the keys typed after the choice wait for the answer, at
    /// most its deadline, either way); its pointer stays the mode's until the closing ends, and
    /// its items keep their order from the choice or cancel (<see cref="OverviewFrameInput.Index"/>). Once the keyboard is back (an
    /// entry key before the answer waits for it), its entry key on the same output, while the
    /// mode's declaration is the same, turns the closing back; on another output or after a
    /// changed declaration it opens the mode anew, and while the mode cannot open now the
    /// closing goes on (kokeWM's reading, judgment-log 142).
    /// </summary>
    AfterMotion = 2,
    /// <summary>
    /// After its closing motion and the policy's answer; a choice of what already shows asks
    /// nothing. A mode of windows gives the keyboard back and keeps its items' order as with
    /// <see cref="AfterMotion"/>.
    /// </summary>
    AfterMotionAndAnswer = 3,
}

/// <summary>What a node shows.</summary>
public enum OverviewView
{
    /// <summary>
    /// A group composited at the output's size (a miniature or a cube's face). A miniature shows
    /// the windows kokeWM decorates with their decorations and shadows, each at its alpha in place
    /// (<see cref="WindowsInPlace"/>; none at 0); a cube's face shows its windows' surfaces alone
    /// (kokeWM's reading, judgment-log 142).
    /// </summary>
    Group = 1,
    /// <summary>
    /// One window's miniature: its surfaces and, if kokeWM decorates it, its decoration (frame,
    /// title, tints; a glass as its tint, without blur), resting on the window's frame, so that the
    /// node's unit square is the frame and the shadow outside it is cut; its drawn clip is the
    /// whole pixels around the item, its hits the item's (kokeWM's reading, judgment-log 142).
    /// </summary>
    Window = 2,
    /// <summary>
    /// The live windows where they are, each with an alpha (the fast switcher): kokeWM draws each
    /// item's window at the largest alpha of its nodes, its popups too (none at 0), and every other
    /// window as it is (the other outputs' windows too); the window of alpha 1 goes in front when
    /// every other item's (one at least) is below 1 and the mode declares no
    /// <see cref="Window"/> node (a mode that shows its windows on cards keeps their stacking).
    /// A window whose <see cref="Window"/> node the frame draws stays whole in place
    /// until that card has a picture (then it is at its declared alpha, also while that card is
    /// off the output or transparent), and a window that closes at an alpha of 0 in place leaves
    /// at once, without its closing animation (kokeWM's reading, judgment-log 142). A node per item
    /// (<see cref="OverviewNode.ForEach"/>) gives each window its alpha, a node of no item none; a
    /// mode of these alone shows the windows only behind a transparent
    /// <see cref="OverviewMode.Background"/> (the default, black, hides them): the default package's
    /// fast switcher declares both (J-6835).
    /// </summary>
    WindowsInPlace = 3,
}

/// <summary>
/// A node template of a mode's scene: kokeWM repeats a <see cref="ForEach"/> one once per item of
/// the source. It names the fields of its frame program's outputs that hold its transform
/// (a <see cref="Homography"/>, <c>"Tiles[0].Transform"</c> or <c>"Face"</c>), its tint (an
/// <see cref="OverviewTint"/>; null: 1 and 1) and its depth (a double, eye-space z, larger is
/// farther: kokeWM draws far to near, a painter's algorithm, ties in declaration order; null: 0).
/// </summary>
public sealed record OverviewNode(OverviewView View, string Transform)
{
    /// <summary>Once per item of the source (at most 64 are drawn).</summary>
    public bool ForEach { get; init; }

    /// <summary>The outputs' field of its tint; null: a brightness and an alpha of 1.</summary>
    public string? Tint { get; init; }

    /// <summary>The outputs' field of its depth; null: 0.</summary>
    public string? Depth { get; init; }

    /// <summary>A <see cref="OverviewView.Group"/> view draws the output's bottom and background panels under its windows.</summary>
    public bool Panels { get; init; }
}

/// <summary>What an input of an open mode does (ADR-032 decision 15).</summary>
public abstract record OverviewAction
{
    private protected OverviewAction()
    {
    }

    /// <summary>Shows the chosen group (kokeWM asks with the mode's <see cref="OverviewMode.GroupCause"/>).</summary>
    public sealed record ShowGroup : OverviewAction;

    /// <summary>Shows the chosen window (kokeWM asks with the mode's <see cref="OverviewMode.WindowSource"/>).</summary>
    public sealed record ShowWindow : OverviewAction;

    /// <summary>
    /// Moves the choice by <paramref name="By"/> (-1 or +1; not 0), past the windows whose modal
    /// dialog is in the mode too: showing one gives the focus to that dialog.
    /// </summary>
    public sealed record Step(int By) : OverviewAction;

    /// <summary>Moves the choice to item <paramref name="Place"/> (1 on).</summary>
    public sealed record Number(uint Place) : OverviewAction;

    /// <summary>
    /// Moves the choice in a direction over the items' places (a group grid's cells; the other
    /// sources' items on one row): an edge's to the neighbour that way, a corner's
    /// (<see cref="SnapEdge.TopLeft"/> and the others) diagonally; with no item there the choice
    /// stays.
    /// </summary>
    public sealed record Direction(SnapEdge Edge) : OverviewAction;

    /// <summary>Closes without choosing.</summary>
    public sealed record Close : OverviewAction;

    /// <summary>
    /// Asks the policy (<see cref="Event.OverviewCustom"/> with <paramref name="Action"/>); the scene
    /// stays as it is until the answer (<see cref="Event.OverviewCustom.Close"/>,
    /// <see cref="Event.OverviewCustom.Choose"/>).
    /// </summary>
    public sealed record Custom(uint Action) : OverviewAction;

    /// <summary>
    /// On a <see cref="OverviewView.Group"/> view: shows the topmost shown window under the
    /// pointer of that group on that output, else the item's group (today's expo click). On
    /// another view: as <see cref="ShowGroup"/> or <see cref="ShowWindow"/> by the view.
    /// </summary>
    public sealed record ShowUnderPointer : OverviewAction;

    /// <summary>
    /// Sends <paramref name="Window"/> into the group <paramref name="To"/> of the mode's output's
    /// grid (stage 5; m8-plan 3.3): kokeWM moves it by fixed rules, with no round trip, and tells
    /// the policy with <see cref="Event.WindowChanged"/> (<see cref="ChangeReason.Interactive"/>,
    /// its <see cref="Event.WindowChanged.Overview"/> this mode), after
    /// <see cref="Event.FocusChanged"/> when the send moves the focus. The window stays on its output
    /// and keeps its home; its parent and dialogs go along; a normal window a drop sends is placed
    /// with the point it was held by under the release, other sends keep its place. A window whose
    /// new place would put it on another output (one wider than its output, or at the size it is
    /// about to take) keeps its place and changes group alone; when that is the lifted window, its
    /// family keeps theirs too. A send that
    /// changes nothing tells nothing. Taken by a key, a click or a <see cref="OverviewTrigger.Drop"/>,
    /// never by a drag's release; a mode of groups sends the window <see cref="global::Koke.Policy.Sdk.Overview.SendWindow.UnderPointer"/>
    /// to a group <see cref="SendTarget.UnderPointer"/> or <see cref="SendTarget.Chosen"/>, a mode
    /// of windows the window <see cref="global::Koke.Policy.Sdk.Overview.SendWindow.Chosen"/>; any mode by number or
    /// direction. A session of stage 4 or lower gets the mode without the input (the host leaves
    /// it out, warned once).
    /// </summary>
    public sealed record SendWindow(global::Koke.Policy.Sdk.Overview.SendWindow Window, SendTarget To) : OverviewAction
    {
        /// <summary>
        /// After the send, shows the group as <see cref="ShowGroup"/> does and closes; false: the mode
        /// stays open. A mode of windows holds the keys typed until the policy answers the switch, and
        /// gives the keyboard back once the switch applied (to the window sent, when the send took the
        /// focus from it) or was refused (kokeWM's reading, judgment-log 145).
        /// </summary>
        public bool Follow { get; init; }
    }

    /// <summary>
    /// A <see cref="OverviewTrigger.Drop"/>'s action: the window it lifted into the group under the
    /// pointer, the mode staying open (the default package's expo; m8-plan 3.3). <c>with { Follow = true }</c>
    /// shows that group and closes.
    /// </summary>
    public static SendWindow SendDragged() =>
        new(new global::Koke.Policy.Sdk.Overview.SendWindow.Dragged(), new SendTarget.UnderPointer());
}

/// <summary>Which window an <see cref="OverviewAction.SendWindow"/> sends (stage 5).</summary>
public abstract record SendWindow
{
    private protected SendWindow()
    {
    }

    /// <summary>The window a <see cref="OverviewTrigger.Drop"/> lifted (only a drop's action).</summary>
    public sealed record Dragged : SendWindow;

    /// <summary>
    /// The topmost shown window under the pointer in the group item under it (a mode of groups):
    /// a click's is the one under its press, whatever node is clicked (none: nothing is sent), and
    /// a window the mode carries (lifted, or drawn flying to its tile) is under no pointer.
    /// </summary>
    public sealed record UnderPointer : SendWindow;

    /// <summary>The chosen window (a mode of windows).</summary>
    public sealed record Chosen : SendWindow;
}

/// <summary>Where an <see cref="OverviewAction.SendWindow"/> sends the window: a group of the mode's output's grid (stage 5).</summary>
public abstract record SendTarget
{
    private protected SendTarget()
    {
    }

    /// <summary>The group item under the pointer (a mode of groups); nothing off the items.</summary>
    public sealed record UnderPointer : SendTarget;

    /// <summary>The chosen group (a mode of groups).</summary>
    public sealed record Chosen : SendTarget;

    /// <summary>The grid's cell <paramref name="Place"/> (1 to 64), row by row, its holes counted; nothing on a hole.</summary>
    public sealed record Number(uint Place) : SendTarget;

    /// <summary>
    /// The cell next to the window's group's that way: an edge's beside it, a corner's
    /// (<see cref="SnapEdge.TopLeft"/> and the others) diagonally, past the grid's holes;
    /// nothing past its edge.
    /// </summary>
    public sealed record Direction(SnapEdge Edge) : SendTarget;
}

/// <summary>What an open mode takes: a key, a click on a node, the release of the opening binding's held modifiers, or a drop (stage 5).</summary>
public abstract record OverviewTrigger
{
    private protected OverviewTrigger()
    {
    }

    /// <summary>A key in a binding's form (<c>"Return"</c>, <c>"Shift+Tab"</c>).</summary>
    public sealed record Key(string Keys) : OverviewTrigger;

    /// <summary>A click on node <paramref name="Node"/> (its place in <see cref="OverviewMode.Nodes"/>).</summary>
    public sealed record Click(int Node) : OverviewTrigger;

    /// <summary>The release of the opening binding's held modifiers (but Shift).</summary>
    public sealed record Release : OverviewTrigger;

    /// <summary>
    /// A drop on node <paramref name="Node"/> (stage 5; m8-plan 3.3): a window pressed in one of the
    /// node's items and carried past 8 logical px is lifted out of its tile and follows the
    /// pointer; let go on another item, the input's action sends it there (and it flies into its
    /// tile); let go off the items or off the mode's output, nothing changes. A press that does
    /// not lift is the node's <see cref="Click"/>, at the release instead of the press. Escape and
    /// the opening keys close the mode without a send. The node is a <see cref="OverviewNode.ForEach"/>
    /// <see cref="OverviewView.Group"/> one of a <see cref="OverviewSource.GroupGrid"/> mode; a mode
    /// has one drop at most and none with a <see cref="OverviewMode.Drag"/>; its action is
    /// <see cref="OverviewAction.SendDragged"/> (with <c>Follow</c> or not).
    /// </summary>
    public sealed record Drop(int Node) : OverviewTrigger;
}

/// <summary>An input of an open mode and what it does.</summary>
public sealed record OverviewInput(OverviewTrigger On, OverviewAction Action);

/// <summary>
/// Paging (the cube's turn to a face): a page is <c>Period / COUNT</c> of the drag's first axis
/// (COUNT: the items when the mode opened). On release kokeWM moves the axis to the nearest page
/// k and chooses item k (<see cref="Reversed"/>: -k) mod COUNT before the release's action.
/// </summary>
public sealed record OverviewPaging(double Period)
{
    /// <summary>Page k chooses item -k.</summary>
    public bool Reversed { get; init; }
}

/// <summary>
/// A value the pointer drags while a button is held (m7-plan 4.6): its first axis
/// (<see cref="OverviewFrameInput.DragX"/>) and its second (<see cref="OverviewFrameInput.DragY"/>),
/// per logical px of the pointer; the second clamped; the first snapped on release to multiples
/// (<see cref="Snap"/>) or pages (<see cref="Pages"/>) by <see cref="SnapAnimation"/>.
/// </summary>
public sealed record OverviewDrag(double ScaleX)
{
    /// <summary>
    /// The snap's motion by default: today's cube, 350 ms along Wayfire's circle (m7-plan 12.10,
    /// J-6106). A spring (<see cref="ReleaseSpring"/>) starts at the release's velocity instead.
    /// </summary>
    public static UiAnimation DefaultSnapAnimation { get; } = new UiAnimation.Timed(TimeSpan.FromMilliseconds(350), Curve.WayfireCircle);

    /// <summary>A snap motion that springs from the release's velocity (the user's option of m7-plan 12.10).</summary>
    public static UiAnimation ReleaseSpring(float response = 0.5f, float dampingFraction = 1) => new UiAnimation.Spring(response, dampingFraction);

    /// <summary>The second axis per logical px; null: as the first's.</summary>
    public double? ScaleY { get; init; }

    /// <summary>A config.toml number over <see cref="ScaleX"/> (<c>"effects.cube.speed_spin_horiz"</c>).</summary>
    public string? ScaleXFromConfig { get; init => field = OverviewMode.Path(value); }

    /// <summary>A config.toml number over the second axis's scale.</summary>
    public string? ScaleYFromConfig { get; init => field = OverviewMode.Path(value); }

    /// <summary>The second axis's least value (the cube's tilt, radians); null: none.</summary>
    public double? MinY { get; init; }

    /// <summary>The second axis's most value; null: none.</summary>
    public double? MaxY { get; init; }

    /// <summary>The first axis snaps to multiples of this on release; null: <see cref="Pages"/>, or no snap.</summary>
    public double? Snap { get; init; }

    /// <summary>The first axis snaps to pages of the item count on release; null: <see cref="Snap"/>, or no snap.</summary>
    public OverviewPaging? Pages { get; init; }

    /// <summary>The snap's motion (<see cref="DefaultSnapAnimation"/> by default).</summary>
    public UiAnimation SnapAnimation { get; init; } = DefaultSnapAnimation;

    /// <summary>A config.toml animation over <see cref="SnapAnimation"/> (<c>"effects.cube.opening"</c>).</summary>
    public string? SnapAnimationFromConfig { get; init => field = OverviewMode.Path(value); }

    /// <summary>What the release does after the snap; null: nothing.</summary>
    public OverviewAction? OnRelease { get; init; }
}

/// <summary>
/// The overview wheel (m7-plan 12.11, J-6107): one notch steps <see cref="OverviewFrameInput.Wheel"/>
/// by <paramref name="Step"/> (a part of a notch, a part of a step), within <see cref="Min"/> and
/// <see cref="Max"/>.
/// </summary>
public sealed record OverviewWheel(double Step)
{
    /// <summary>A config.toml number over <see cref="Step"/> (<c>"effects.cube.speed_zoom"</c>).</summary>
    public string? StepFromConfig { get; init => field = OverviewMode.Path(value); }

    /// <summary>The least value.</summary>
    public double Min { get; init; }

    /// <summary>The most value.</summary>
    public double Max { get; init; } = 1;
}

/// <summary>How a mode opens: keys, or modifiers and a button held then a drag (the cube's Alt+Ctrl+BTN_LEFT).</summary>
public abstract record OverviewEntry
{
    private protected OverviewEntry()
    {
    }

    /// <summary>A binding's flags; null: none.</summary>
    public BindingFlags? Flags { get; init; }

    /// <summary>config.toml's <c>[bindings]</c> action that names the mode (<c>"expo"</c>): its configured keys open it.</summary>
    public string? ConfigAction { get; init => field = OverviewMode.Path(value); }

    /// <summary>Keys in a binding's form (<c>"Super+E"</c>).</summary>
    public sealed record Key(string Keys) : OverviewEntry;

    /// <summary><paramref name="Modifiers"/> (<c>"Alt+Ctrl"</c>, held exactly) and <paramref name="Button"/> (BTN_LEFT, BTN_RIGHT or BTN_MIDDLE).</summary>
    public sealed record Pointer(string Modifiers, uint Button) : OverviewEntry;
}

/// <summary>
/// What a driven value's target reads (the freeze table 1.4's OverviewSymbol): symbolic values
/// (<see cref="Sym"/>) that exist only while the target is recorded.
/// </summary>
public sealed class OverviewSymbols
{
    internal OverviewSymbols()
    {
    }

    static Sym Read(OverviewSymbolCode symbol)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Read(new OverviewLeaf(symbol, null)));
    }

    /// <summary>0 closed .. 1 open.</summary>
    public Sym Open => Read(OverviewSymbolCode.Open);

    /// <summary>The item's index (an item value's target; a mode value's: 0).</summary>
    public Sym Index => Read(OverviewSymbolCode.Index);

    /// <summary>The item count.</summary>
    public Sym Count => Read(OverviewSymbolCode.Count);

    /// <summary>The chosen item's index.</summary>
    public Sym Choice => Read(OverviewSymbolCode.Choice);

    /// <summary>The choice's motion's value.</summary>
    public Sym ChoiceMotion => Read(OverviewSymbolCode.ChoiceMotion);

    /// <summary>The drag's first axis.</summary>
    public Sym DragX => Read(OverviewSymbolCode.DragX);

    /// <summary>The drag's second axis.</summary>
    public Sym DragY => Read(OverviewSymbolCode.DragY);

    /// <summary>The wheel's value.</summary>
    public Sym Wheel => Read(OverviewSymbolCode.Wheel);

    /// <summary>The output's physical width.</summary>
    public Sym OutputWidth => Read(OverviewSymbolCode.OutputWidth);

    /// <summary>The output's physical height.</summary>
    public Sym OutputHeight => Read(OverviewSymbolCode.OutputHeight);

    /// <summary>The item's logical rectangle's left edge (an item value's target; a mode value's: the output's).</summary>
    public Sym ItemLeft => Read(OverviewSymbolCode.ItemLeft);

    /// <summary>Its top edge.</summary>
    public Sym ItemTop => Read(OverviewSymbolCode.ItemTop);

    /// <summary>Its right edge.</summary>
    public Sym ItemRight => Read(OverviewSymbolCode.ItemRight);

    /// <summary>Its bottom edge.</summary>
    public Sym ItemBottom => Read(OverviewSymbolCode.ItemBottom);

    /// <summary>The grid's rows.</summary>
    public Sym Rows => Read(OverviewSymbolCode.Rows);

    /// <summary>The grid's columns.</summary>
    public Sym Columns => Read(OverviewSymbolCode.Columns);

    /// <summary>The config.toml number or bool (1 or 0) at <paramref name="path"/>, which kokeWM resolves.</summary>
    public Sym Config(string path)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Read(new OverviewLeaf(null, new OverviewExtra.Config(OverviewMode.Path(path) ?? throw new ArgumentNullException(nameof(path))))));
    }
}

/// <summary>
/// A value an open mode drives (expo's zoom, a tile's light; m7-plan 4.6): kokeWM keeps its value
/// and velocity, moves it to <paramref name="Target"/> by <paramref name="Animation"/> and retargets
/// it when the target changes; the frame program reads it (<see cref="OverviewFrameInput.ModeValue"/>,
/// <see cref="OverviewFrameInput.ItemValue"/>). The target is recorded symbolically, as an effect's
/// Build is (m7-plan 4.2): an expression of <see cref="OverviewSymbols"/> and config values.
/// </summary>
public sealed record OverviewValue(Func<OverviewSymbols, Sym> Target, UiAnimation Animation)
{
    /// <summary>How it lands (its unit; a fraction by default).</summary>
    public EffectPrecision Precision { get; init; } = EffectPrecision.Fraction;
}

/// <summary>
/// An overview mode the policy declares (stage 4; ADR-032 decision 15, m7-plan 4.6): where its
/// items come from, how it opens and closes, its scene (node templates and the frame program that
/// places them), its driven values, and what its keys, clicks, drag and wheel do. C# declares it
/// once; kokeWM runs it on its own, by fixed rules (no round trip but a <see cref="OverviewAction.Custom"/>).
/// <see cref="PolicyBuilder.OverviewModes"/> declares a policy's.
/// </summary>
public sealed record OverviewMode
{
    /// <summary>The longest key, config action or config path (the freeze table 1.7).</summary>
    public const int MaxPath = 256;

    /// <summary>How it opens.</summary>
    public required OverviewEntry Entry { get; init; }

    /// <summary>Where its items come from.</summary>
    public required OverviewSource Source { get; init; }

    /// <summary>The frame program of its scene.</summary>
    public required OverviewFrame Frame { get; init; }

    /// <summary>Its node templates (at most 64), drawn far to near by depth, ties in this order.</summary>
    public required IReadOnlyList<OverviewNode> Nodes { get; init; }

    /// <summary>When a choice closes it (after its closing motion by default).</summary>
    public OverviewClosing Closing { get; init; } = OverviewClosing.AfterMotion;

    /// <summary>
    /// While the opening binding's modifiers (but Shift) stay held, its keys are read without them;
    /// their release is its <see cref="OverviewTrigger.Release"/> input, if it declares one (the
    /// switcher chooses).
    /// </summary>
    public bool HoldsModifiers { get; init; }

    /// <summary>While it is open on an output, that output's group switch does not slide (the cube).</summary>
    public bool ShowsGroupSwitch { get; init; }

    /// <summary>The cause it asks a group switch with (<see cref="GroupSwitchCause.Expo"/> by default).</summary>
    public GroupSwitchCause GroupCause { get; init; } = GroupSwitchCause.Expo;

    /// <summary>The source it asks a window's activation with (<see cref="ActivationSource.Overview"/> by default).</summary>
    public ActivationSource WindowSource { get; init; } = ActivationSource.Overview;

    /// <summary>
    /// The color behind the nodes (black by default): opaque, it hides the screen behind it; a mode
    /// that shows the live windows (<see cref="OverviewView.WindowsInPlace"/>) or dims the screen
    /// gives a transparent or translucent one (<c>new UiColor(0)</c>).
    /// </summary>
    public UiColor Background { get; init; } = new(0x0000_00ff);

    /// <summary>A config.toml color over <see cref="Background"/> (<c>"effects.cube.background"</c>).</summary>
    public string? BackgroundFromConfig { get; init => field = Path(value); }

    /// <summary>Its keys, clicks and release (at most 64).</summary>
    public IReadOnlyList<OverviewInput> Inputs { get; init; } = [];

    /// <summary>Its drag; null: none.</summary>
    public OverviewDrag? Drag { get; init; }

    /// <summary>Its wheel; null: none.</summary>
    public OverviewWheel? Wheel { get; init; }

    /// <summary>Its opening and closing motion (the frame program reads it as <see cref="OverviewFrameInput.Open"/>): a smooth spring by default.</summary>
    public UiAnimation OpenAnimation { get; init; } = new UiAnimation.Spring(0.5f, 1);

    /// <summary>A config.toml animation over <see cref="OpenAnimation"/> (<c>"effects.cube.opening"</c>).</summary>
    public string? OpenAnimationFromConfig { get; init => field = Path(value); }

    /// <summary>The mode's own driven values (at most 8).</summary>
    public IReadOnlyList<OverviewValue> ModeValues { get; init; } = [];

    /// <summary>Each item's driven values (at most 4), kept by the item's window or group.</summary>
    public IReadOnlyList<OverviewValue> ItemValues { get; init; } = [];

    /// <summary>Hovering a <see cref="OverviewNode.ForEach"/> node chooses its item (today's expo).</summary>
    public bool PointerChooses { get; init; }

    /// <summary>Whether it is the default package's (m7-plan 4.8).</summary>
    internal bool DefaultPackage { get; init; }

    /// <summary><paramref name="value"/> when it is a key or path kokeWM may take (1 to <see cref="MaxPath"/> bytes), or null.</summary>
    /// <exception cref="ArgumentException">It is empty or longer.</exception>
    internal static string? Path(string? value) =>
        value is null || (value.Length > 0 && Encoding.UTF8.GetByteCount(value) <= MaxPath)
            ? value
            : throw new ArgumentException($"a key or a config path is 1 to {MaxPath} bytes", nameof(value));
}

/// <summary>The policy's answer to an <see cref="Event.OverviewCustom"/>.</summary>
public enum OverviewAnswer
{
    /// <summary>Close the mode without choosing.</summary>
    Close = 1,
    /// <summary>Choose what the Custom action was on.</summary>
    Choose = 2,
}
