// SPDX-License-Identifier: GPL-3.0-or-later
using Sdk = Koke.Policy.Sdk;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Host;

/// <summary>
/// The contract's wire messages as the SDK's types and back (ADR-022 decision 16): the SDK names
/// no wire type, so a policy's source does not change with the wire. A message field kokeWM always
/// sends (a window's rectangle, an output's monitor) reads as its default when it is missing.
/// </summary>
static partial class WireMapping
{
    /// <summary>
    /// The world, whose pointer is <paramref name="pointer"/> when it says none (version 2's world: the
    /// pointer of the last request or event that carried one, ADR-022 decision 7).
    /// </summary>
    public static Sdk.World ToSdk(W.World world, Sdk.Point pointer = default) => new()
    {
        Serial = world.Serial,
        Outputs = [.. world.Outputs.Select(ToSdk)],
        Windows = [.. world.Windows.Select(ToSdk)],
        Stack = [.. world.Stack.Select(ToSdk)],
        WindowFocus = ToSdkOrNull(world.WindowFocus),
        KeyboardOwner = (Sdk.KeyboardOwner)world.KeyboardOwnerKind,
        // Version 1's world says where the pointer is (deprecated: version 2 sends it with the requests and events that need it).
#pragma warning disable CS0612
        Pointer = world.Pointer is { } p ? new Sdk.Point(p.X, p.Y) : pointer,
#pragma warning restore CS0612
        Groups = [.. world.Groups.Select(ToSdk)],
    };

    /// <summary>
    /// The most nodes of a slot kokeWM takes in the session <paramref name="welcome"/> starts, as it
    /// announces them (<c>ui_limits</c>, version 3); the floor of version 3 when it announces none
    /// (a session of a lower version, which has no UI).
    /// </summary>
    public static uint NodeLimitOf(W.Welcome welcome) => welcome.UiLimits?.MaxNodes ?? Sdk.UiSession.DefaultNodeLimit;

    /// <summary>Where the pointer is, as <paramref name="request"/> says (version 2), if it does.</summary>
    public static Sdk.Point? PointerOf(W.Request request) => request.KindCase switch
    {
        W.Request.KindOneofCase.Manage => ToSdk(request.Manage.Pointer),
        W.Request.KindOneofCase.Binding => ToSdk(request.Binding.Pointer),
        _ => null,
    };

    /// <summary>
    /// Where the pointer is, as <paramref name="e"/> says (an InteractiveStarted from version 2, a
    /// PointerHover from version 5), if it does.
    /// </summary>
    public static Sdk.Point? PointerOf(W.Event e) => e.KindCase switch
    {
        W.Event.KindOneofCase.InteractiveStarted => ToSdk(e.InteractiveStarted.Pointer),
        W.Event.KindOneofCase.PointerHover => ToSdk(e.PointerHover.Pointer),
        _ => null,
    };

    static Sdk.Point? ToSdk(W.Point? point) => point is null ? null : new Sdk.Point(point.X, point.Y);

    /// <summary>The request, or null when it is of a kind newer than this host.</summary>
    public static Sdk.Request? ToSdk(W.Request request) => request.KindCase switch
    {
        W.Request.KindOneofCase.Manage =>
            new Sdk.Request.Manage(ToSdk(request.Manage.Id), ToSdk(request.Manage.Hints ?? new W.ManageHints())),
        W.Request.KindOneofCase.Binding => new Sdk.Request.Binding(request.Binding.Callback?.Value ?? 0),
        W.Request.KindOneofCase.Activate =>
            new Sdk.Request.Activate(
                ToSdk(request.Activate.Id),
                new Sdk.ActivationToken(request.Activate.Token?.FromFocused ?? false) { FromPress = request.Activate.Token?.FromPress ?? false })
            {
                Source = request.Activate.Source == W.ActivationSource.Unspecified
                    ? Sdk.ActivationSource.Client
                    : (Sdk.ActivationSource)request.Activate.Source,
                Mode = ToSdk(request.Activate.Mode),
            },
        W.Request.KindOneofCase.ActivateGroup => new Sdk.Request.ActivateGroup(
            ToSdk(request.ActivateGroup.Output),
            ToSdk(request.ActivateGroup.Group),
            (Sdk.GroupSwitchCause)request.ActivateGroup.Cause)
        {
            Mode = ToSdk(request.ActivateGroup.Mode),
        },
        W.Request.KindOneofCase.Toplevel => ToSdk(request.Toplevel),
        _ => null,
    };

    /// <summary>The event, or null when it is of a kind newer than this host.</summary>
    public static Sdk.Event? ToSdk(W.Event e) => e.KindCase switch
    {
        W.Event.KindOneofCase.WindowMapped => new Sdk.Event.WindowMapped(ToSdk(e.WindowMapped)),
        W.Event.KindOneofCase.WindowUnmapped => new Sdk.Event.WindowUnmapped(ToSdk(e.WindowUnmapped)),
        W.Event.KindOneofCase.WindowChanged =>
            new Sdk.Event.WindowChanged(ToSdk(e.WindowChanged.Info ?? new W.WindowInfo()), (Sdk.ChangeReason)e.WindowChanged.Reason)
            {
                SnapZone = e.WindowChanged.SnapZone?.Value,
                Overview = ToSdk(e.WindowChanged.Overview),
            },
        W.Event.KindOneofCase.GeometryTaken => new Sdk.Event.GeometryTaken(ToSdk(e.GeometryTaken.Id), ToSdk(e.GeometryTaken.Rect)),
        W.Event.KindOneofCase.FocusChanged => new Sdk.Event.FocusChanged(ToSdkOrNull(e.FocusChanged.Id)),
        W.Event.KindOneofCase.OutputsChanged => new Sdk.Event.OutputsChanged([.. e.OutputsChanged.Outputs.Select(ToSdk)]),
        W.Event.KindOneofCase.InteractiveStarted => new Sdk.Event.InteractiveStarted(
            ToSdk(e.InteractiveStarted.Id),
            e.InteractiveStarted.Kind?.Resize is { } edges ? new Sdk.ResizeEdges(edges.Top, edges.Bottom, edges.Left, edges.Right) : null),
        W.Event.KindOneofCase.ModifiersReleased => new Sdk.Event.ModifiersReleased(),
        W.Event.KindOneofCase.Session => new Sdk.Event.SessionChanged((Sdk.SessionState)e.Session),
        W.Event.KindOneofCase.BindingsRefused => new Sdk.Event.BindingsRefused(
            [.. e.BindingsRefused.Bindings.Select(b => new Sdk.RefusedBinding(b.Spec, (Sdk.BindingRefusal)b.Reason, b.Detail))]),
        W.Event.KindOneofCase.DeclarationsRefused => new Sdk.Event.DeclarationsRefused(
            [.. e.DeclarationsRefused.Declarations.Select(ToSdk)]),
        W.Event.KindOneofCase.AnswerDropped => new Sdk.Event.AnswerDropped(),
        W.Event.KindOneofCase.ImagesEvicted => new Sdk.Event.ImagesEvicted([.. e.ImagesEvicted.Keys.Select(ToSdkKey)]),
        W.Event.KindOneofCase.Ui => ToSdk(e.Ui),
        W.Event.KindOneofCase.UiState => ToSdk(e.UiState),
        W.Event.KindOneofCase.OverviewCustom => ToSdk(e.OverviewCustom),
        W.Event.KindOneofCase.ShaderRejected => ToSdk(e.ShaderRejected),
        W.Event.KindOneofCase.PointerHover => ToSdk(e.PointerHover),
        W.Event.KindOneofCase.Bell => new Sdk.Event.Bell(ToSdkOrNull(e.Bell.Window)),
        W.Event.KindOneofCase.Message => new Sdk.Event.Message(e.Message.Name, e.Message.Body),
        _ => null,
    };

    // The window under the pointer (version 5); null for a cause this host does not know (dropped,
    // as an unknown kind of event is).
    static Sdk.Event? ToSdk(W.PointerHover hover) =>
        Enum.IsDefined((Sdk.HoverCause)hover.Cause)
            ? new Sdk.Event.PointerHover(ToSdkOrNull(hover.Window), (Sdk.HoverCause)hover.Cause)
            : null;

    public static W.Reply ToWire(Sdk.Reply reply) => reply switch
    {
        Sdk.Reply.Manage m => new W.Reply
        {
            Manage = new W.ManageReply
            {
                X = m.X,
                Y = m.Y,
                Size = m.Size is { } size ? ToWire(size) : null,
                State = (W.WindowState)m.State,
                Focus = m.Focus,
                Decoration = (W.DecorationMode)m.Decoration,
                Open = ToWire(m.Open),
                Group = m.Group is { } group ? ToWire(group) : null,
                Tiled = ToWire(m.Tiled),
            },
        },
        Sdk.Reply.ActivateGroup a => new W.Reply
        {
            ActivateGroup = new W.ActivateGroupReply { Allow = a.Allowed, Transition = ToWire(a.Transition) },
        },
        Sdk.Reply.Run run => new W.Reply { Commands = new W.Commands { Commands_ = { run.Commands.Select(ToWire) } } },
        Sdk.Reply.Allow allow => new W.Reply { Allow = allow.Allowed },
        _ => throw new ArgumentOutOfRangeException(nameof(reply), reply, "no reply of the contract"),
    };

    public static W.Command ToWire(Sdk.Command command) => command switch
    {
        Sdk.Command.Place c => new W.Command { Place = new W.Place { Id = ToWire(c.Id), Rect = ToWire(c.Rect), Transition = ToWire(c.Transition) } },
        Sdk.Command.WarpCursor c => new W.Command { WarpCursor = new W.Point { X = c.Position.X, Y = c.Position.Y } },
        Sdk.Command.SetTiled c => new W.Command { SetTiled = new W.SetTiled { Id = ToWire(c.Id), Edges = ToWire(c.Edges) } },
        Sdk.Command.Focus c => new W.Command { Focus = ToWire(c.Id) },
        Sdk.Command.Raise c => new W.Command { Raise = ToWire(c.Id) },
        Sdk.Command.Lower c => new W.Command { Lower = ToWire(c.Id) },
        Sdk.Command.SetVisible c => new W.Command { SetVisible = new W.SetVisible { Id = ToWire(c.Id), Visible = c.Visible } },
        Sdk.Command.SetState c => new W.Command
        {
            SetState = new W.SetState { Id = ToWire(c.Id), State = (W.WindowState)c.State, Transition = ToWire(c.Transition) },
        },
        Sdk.Command.SetMinimized c => new W.Command
        {
            SetMinimized = new W.SetMinimized { Id = ToWire(c.Id), Minimized = c.Minimized, Transition = ToWire(c.Transition) },
        },
        Sdk.Command.Close c => new W.Command { Close = ToWire(c.Id) },
        Sdk.Command.CancelInteractive c => new W.Command { CancelInteractive = ToWire(c.Id) },
        Sdk.Command.Spawn c => new W.Command { Spawn = new W.Spawn { Argv = { c.Argv } } },
        Sdk.Command.SetBindings c => new W.Command { SetBindings = new W.SetBindings { Bindings = { c.Bindings.Select(ToWire) } } },
        Sdk.Command.SetTag c => new W.Command { SetTag = new W.SetTag { Id = ToWire(c.Id), Tag = c.Tag } },
        Sdk.Command.DeclareGroups c => new W.Command { DeclareGroups = new W.DeclareGroups { Groups = { c.Groups.Select(ToWire) } } },
        Sdk.Command.SetGroup c => new W.Command
        {
            SetGroup = new W.SetGroup { Id = ToWire(c.Id), Group = c.Group is { } group ? ToWire(group) : null },
        },
        Sdk.Command.ActivateGroup c => new W.Command
        {
            ActivateGroup = new W.ActivateGroup
            {
                Output = new W.PolicyOutputId { Value = c.Output.Value },
                Group = ToWire(c.Group),
                Transition = ToWire(c.Transition),
            },
        },
        Sdk.Command.SetAnimationRules c => new W.Command
        {
            SetAnimationRules = new W.SetAnimationRules { Rules = { c.Rules.Select(ToWire) } },
        },
        Sdk.Command.DeclareSnapZones c => new W.Command
        {
            DeclareSnapZones = new W.DeclareSnapZones { Zones = { c.Zones.Select(ToWire) } },
        },
        Sdk.Command.UiDeclare c => new W.Command { UiDeclare = ToWire(c) },
        Sdk.Command.UiPatch c => new W.Command { UiPatch = ToWire(c) },
        Sdk.Command.DeclareCursor c => new W.Command { DeclareCursor = ToWire(c) },
        Sdk.Command.ShowOverlay c => new W.Command { ShowOverlay = ToWire(c) },
        Sdk.Command.DeclareEffect c => new W.Command { DeclareEffect = ToWire(c) },
        Sdk.Command.DeclareSimulation c => new W.Command { DeclareSimulation = ToWire(c) },
        Sdk.Command.SetSimulationRules c => new W.Command { SetSimulationRules = ToWire(c) },
        Sdk.Command.DeclareOverview c => new W.Command { DeclareOverview = ToWire(c) },
        Sdk.Command.AnswerOverview c => new W.Command { Overview = ToWire(c) },
        _ => throw new ArgumentOutOfRangeException(nameof(command), command, "no command of the contract"),
    };

    /// <summary>
    /// A transition as the contract's spec; null for none (not specified), and an unspecified one
    /// as the contract's 0 (accepted, and the same meaning).
    /// </summary>
    public static W.AnimationSpec? ToWire(Sdk.Transition? transition)
    {
        if (transition is null) return null;
        var spec = new W.AnimationSpec
        {
            Effect = (W.Effect)transition.Effect,
            DurationMs = Milliseconds(transition.Duration),
            Curve = transition.Curve is { } curve ? ToWire(curve) : null,
        };
        if (transition.ZoomFrom is { } from) spec.Zoom = new W.ZoomParams { FromScale = from };
        if (transition.SlideGap is { } gap) spec.Slide = new W.SlideParams { GapPx = gap };
        if (transition.SqueezeInto is { } into) spec.Squeezimize = new W.SqueezimizeParams { Target = ToWire(into) };
        if (transition.UserEffect is { } effect) spec.UserEffect = ToWire(effect);
        return spec;
    }

    static W.AnimationRule ToWire(Sdk.AnimationRule rule) => new()
    {
        Trigger = (W.AnimationTrigger)rule.Trigger,
        Match = rule.Match is { } m ? ToWire(m) : null,
        Spec = ToWire(rule.Transition) ?? new W.AnimationSpec(),
    };

    static W.WindowMatch ToWire(Sdk.WindowMatch match) => new() { AppId = match.AppId, Roles = { match.Roles.Select(r => (W.WindowRole)r) } };

    static W.Curve ToWire(Sdk.Curve curve) => curve switch
    {
        Sdk.Curve.Spring s => new W.Curve { Spring = new W.Spring { Stiffness = s.Stiffness, Damping = s.Damping, Mass = s.Mass } },
        Sdk.Curve.Bezier b => new W.Curve { Bezier = new W.CubicBezier { X1 = b.X1, Y1 = b.Y1, X2 = b.X2, Y2 = b.Y2 } },
        Sdk.Curve.Lut l => new W.Curve { Lut = new W.Lut { Values = { l.Values } } },
        _ => throw new ArgumentOutOfRangeException(nameof(curve), curve, "no curve of the contract"),
    };

    static W.SnapZone ToWire(Sdk.SnapZone zone) => new()
    {
        Id = new W.SnapZoneId { Value = zone.Id },
        Outputs = new W.OutputSelector { Heads = { zone.Outputs.Select(ToWire) } },
        Trigger = new W.SnapTrigger { Edge = (W.SnapEdge)zone.Edge, Depth = zone.Depth, Corner = zone.Corner, InnerEdges = zone.InnerEdges },
        Result = zone.Result switch
        {
            Sdk.SnapResult.Maximize => new W.SnapResult { Maximize = new W.Empty() },
            Sdk.SnapResult.Part p => new W.SnapResult { Rect = new W.FractionRect { X = p.X, Y = p.Y, Width = p.Width, Height = p.Height } },
            _ => throw new ArgumentOutOfRangeException(nameof(zone), zone, "no snap result of the contract"),
        },
        Transition = ToWire(zone.Transition),
    };

    static W.GroupDecl ToWire(Sdk.GroupDecl group) => new()
    {
        Id = ToWire(group.Id),
        Name = group.Name,
        Output = group.Output is { } head ? ToWire(head) : null,
        Cell = group.Cell is { } cell ? new W.GridCell { Column = cell.Column, Row = cell.Row } : null,
    };

    static Sdk.GroupDecl ToSdk(W.GroupDecl group) => new()
    {
        Id = ToSdk(group.Id),
        Name = group.Name,
        Output = group.Output is { } head ? ToSdk(head) : null,
        Cell = group.Cell is { } cell ? new Sdk.GridCell(cell.Column, cell.Row) : null,
    };

    static W.GroupId ToWire(Sdk.GroupId id) => new() { Value = id.Value };

    static Sdk.GroupId ToSdk(W.GroupId? id) => new(id?.Value ?? 0);

    static W.HeadIdentity ToWire(Sdk.HeadIdentity head) =>
        new() { Make = head.Make, Model = head.Model, Serial = head.Serial, Connector = head.Connector };

    static W.BindingDecl ToWire(Sdk.BindingDecl binding) => new()
    {
        Spec = binding.Spec,
        Action = binding.Action switch
        {
            Sdk.BindingAction.OnFocused f => new W.BindingAction { Focused = ToWire(f.Action) },
            Sdk.BindingAction.Callback c => new W.BindingAction { Callback = new W.CallbackId { Value = c.Id } },
            _ => throw new ArgumentOutOfRangeException(nameof(binding), binding, "no binding action of the contract"),
        },
        Flags = binding.Flags is { } flags
            ? new W.BindingFlags { Repeat = flags.Repeat, WhenLocked = flags.WhenLocked, WhenInhibited = flags.WhenInhibited }
            : null,
    };

    static W.WindowAction ToWire(Sdk.WindowAction action) => action switch
    {
        Sdk.WindowAction.Close => new W.WindowAction { Close = new W.Empty() },
        Sdk.WindowAction.Raise => new W.WindowAction { Raise = new W.Empty() },
        Sdk.WindowAction.Lower => new W.WindowAction { Lower = new W.Empty() },
        Sdk.WindowAction.SetState s => new W.WindowAction { SetState = (W.WindowState)s.State },
        Sdk.WindowAction.SetMinimized m => new W.WindowAction { SetMinimized = m.Minimized },
        _ => throw new ArgumentOutOfRangeException(nameof(action), action, "no window action of the contract"),
    };

    static Sdk.OutputInfo ToSdk(W.OutputInfo output) => new()
    {
        Id = ToSdk(output.Id),
        Identity = ToSdk(output.Identity),
        Rect = ToSdk(output.Rect),
        Usable = ToSdk(output.Usable),
        Scale = output.Scale,
        Powered = output.Powered,
        ActiveGroup = output.ActiveGroup is { } group ? ToSdk(group) : null,
    };

    static Sdk.WindowInfo ToSdk(W.WindowInfo window) => new()
    {
        Id = ToSdk(window.Id),
        AppId = window.AppId,
        Title = window.Title,
        Rect = ToSdk(window.Rect),
        Output = window.Output is { } output ? ToSdk(output) : null,
        State = (Sdk.WindowState)window.State,
        Minimized = window.Minimized,
        HiddenByPolicy = window.HiddenByPolicy,
        Parent = ToSdkOrNull(window.Parent),
        Home = window.Home is { } home ? new Sdk.Home(ToSdk(home.Head), ToSdk(home.Rect)) : null,
        Tag = window.Tag,
        Group = window.Group is { } group ? ToSdk(group) : null,
        Modal = window.Modal,
        ToplevelTag = window.ToplevelTag,
        ToplevelDescription = window.ToplevelDescription,
    };

    static Sdk.ManageHints ToSdk(W.ManageHints hints) => new()
    {
        AppId = hints.AppId,
        Title = hints.Title,
        Parent = ToSdkOrNull(hints.Parent),
        Size = hints.Size is { } size ? ToSdk(size) : null,
        MinSize = hints.MinSize is { } min ? ToSdk(min) : null,
        MaxSize = hints.MaxSize is { } max ? ToSdk(max) : null,
        Requested = (Sdk.WindowState)hints.Requested,
        Modal = hints.Modal,
        ToplevelTag = hints.ToplevelTag,
        ToplevelDescription = hints.ToplevelDescription,
    };

    static Sdk.HeadIdentity ToSdk(W.HeadIdentity? head) => head is null
        ? new()
        : new() { Make = head.Make, Model = head.Model, Serial = head.Serial, Connector = head.Connector };

    public static Sdk.WindowId ToSdk(W.PolicyWindowId? id) => id is null ? default : new(id.Index, id.Generation);

    static Sdk.WindowId? ToSdkOrNull(W.PolicyWindowId? id) => id is null ? null : ToSdk(id);

    static Sdk.OutputId ToSdk(W.PolicyOutputId? id) => new(id?.Value ?? 0);

    // A span of time as the contract's whole milliseconds.
    static uint Milliseconds(TimeSpan span) => (uint)Math.Clamp(span.TotalMilliseconds, 0, uint.MaxValue);

    static Sdk.Rect ToSdk(W.Rect? rect) => rect is null ? default : new(rect.X, rect.Y, rect.Width, rect.Height);

    static Sdk.Size ToSdk(W.Size size) => new(size.Width, size.Height);

    public static W.PolicyWindowId ToWire(Sdk.WindowId id) => new() { Index = id.Index, Generation = id.Generation };

    // Tiled edges as the wire has them: absent when none is tiled.
    static W.TiledEdges? ToWire(Sdk.TiledEdges edges) => edges == Sdk.TiledEdges.None
        ? null
        : new W.TiledEdges { Top = edges.Top, Bottom = edges.Bottom, Left = edges.Left, Right = edges.Right };

    static W.Rect ToWire(Sdk.Rect rect) => new() { X = rect.X, Y = rect.Y, Width = rect.Width, Height = rect.Height };

    static W.Size ToWire(Sdk.Size size) => new() { Width = size.Width, Height = size.Height };
}
