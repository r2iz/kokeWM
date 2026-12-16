// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// What an effect's Build reads (m7-plan 4.4): symbolic values kokeWM gives when the effect
/// starts (the window's and output's rectangles, the launch origin, the trigger's duration, …)
/// and every frame (<see cref="Time"/>, the drag), and the facts it may branch on with C#'s own
/// <c>if</c> (<see cref="HasTarget"/>, …: the SDK runs Build once for each combination of those it
/// reads). It is read only while its Build runs.
/// </summary>
public sealed class EffectContext
{
    readonly IrBuilder _builder;
    readonly Func<EffectAtomKind, bool> _atom;

    internal EffectContext(IrBuilder builder, Func<EffectAtomKind, bool> atom)
    {
        _builder = builder;
        _atom = atom;
    }

    IrBuilder Live() => IrBuilder.IsRecording(_builder)
        ? _builder
        : throw new EffectException("an effect's context is read only while its Build runs, not later (in a callback, say)");

    Sym Start(EffectSymbolCode symbol)
    {
        var builder = Live();
        return new(builder, builder.Read(new StartLeaf(symbol)));
    }

    Sym Frame(FrameSymbolCode symbol)
    {
        var builder = Live();
        return new(builder, builder.Read(new FrameLeaf(symbol)));
    }

    SymRect Edges(EffectSymbolCode left) =>
        new(Start(left), Start(left + 1), Start(left + 2), Start(left + 3));

    /// <summary>Where the window rests (the window manager's rectangle), global logical pixels.</summary>
    public SymRect Rest => Edges(EffectSymbolCode.RestLeft);

    /// <summary>The logical rectangle of the window's output.</summary>
    public SymRect Output => Edges(EffectSymbolCode.OutputLeft);

    /// <summary>The launch origin: where the press that started the window was (else the middle of its set_rectangle hint, else its own middle).</summary>
    public SymVec2 Origin => new(Start(EffectSymbolCode.OriginX), Start(EffectSymbolCode.OriginY));

    /// <summary>The pointer's velocity at that press, logical pixels a second (0 without one).</summary>
    public SymVec2 OriginVelocity => new(Start(EffectSymbolCode.OriginVelocityX), Start(EffectSymbolCode.OriginVelocityY));

    /// <summary>Where the pointer is when the effect starts.</summary>
    public SymVec2 Pointer => new(Start(EffectSymbolCode.PointerX), Start(EffectSymbolCode.PointerY));

    /// <summary>Where a minimize goes: the rule's target, else the app's hint, else the bottom middle of the output.</summary>
    public SymRect Target => Edges(EffectSymbolCode.TargetLeft);

    /// <summary>A group switch's move: the cells times the output's size and the gap, logical pixels.</summary>
    public SymVec2 Switch => new(Start(EffectSymbolCode.SwitchDx), Start(EffectSymbolCode.SwitchDy));

    /// <summary>The output's scale.</summary>
    public Sym OutputScale => Start(EffectSymbolCode.Scale);

    /// <summary>Whether the effect runs toward the window shown (an open, a restore, a state's new look), not hidden (a close, a minimize).</summary>
    public SymBool Showing => Start(EffectSymbolCode.Showing) != 0.0;

    /// <summary>The trigger's duration in seconds: the rule's, else the configuration's, else the effect's own.</summary>
    public Sym Duration => Start(EffectSymbolCode.Duration);

    /// <summary>A zoom's starting part of the window's size: the rule's, else the configuration's.</summary>
    public Sym ZoomFrom => Start(EffectSymbolCode.ZoomFrom);

    /// <summary>A slide's gap between outputs, logical pixels: the rule's, else the configuration's.</summary>
    public Sym SlideGap => Start(EffectSymbolCode.SlideGap);

    /// <summary>Where the window rested before a state change (the rest rectangle without one).</summary>
    public SymRect Old => Edges(EffectSymbolCode.OldLeft);

    /// <summary>Every frame: seconds since the effect started.</summary>
    public Sym Time => Frame(FrameSymbolCode.Time);

    /// <summary>Every frame of a continuing effect: the bound interaction's reading (held, then returning).</summary>
    public SymVec2 Drag => new(Frame(FrameSymbolCode.DragX), Frame(FrameSymbolCode.DragY));

    /// <summary>Every frame of a continuing effect: the bound interaction's velocity.</summary>
    public SymVec2 DragVelocity => new(Frame(FrameSymbolCode.DragVelocityX), Frame(FrameSymbolCode.DragVelocityY));

    /// <summary>A fact: the minimize has a target the app gave (Build runs with it and without).</summary>
    public bool HasTarget => Atom(EffectAtomKind.HasTarget);

    /// <summary>A fact: the window is maximized.</summary>
    public bool Maximized => Atom(EffectAtomKind.Maximized);

    /// <summary>A fact: the window is fullscreen.</summary>
    public bool Fullscreen => Atom(EffectAtomKind.Fullscreen);

    /// <summary>A fact: the window has a parent (a dialog).</summary>
    public bool Dialog => Atom(EffectAtomKind.Dialog);

    bool Atom(EffectAtomKind atom)
    {
        Live();
        return _atom(atom);
    }
}

/// <summary>A start symbol of an effect (the contract's EffectSymbol, by its value).</summary>
enum EffectSymbolCode
{
    RestLeft = 1,
    RestTop = 2,
    RestRight = 3,
    RestBottom = 4,
    OutputLeft = 5,
    OutputTop = 6,
    OutputRight = 7,
    OutputBottom = 8,
    OriginX = 9,
    OriginY = 10,
    OriginVelocityX = 11,
    OriginVelocityY = 12,
    PointerX = 13,
    PointerY = 14,
    TargetLeft = 15,
    TargetTop = 16,
    TargetRight = 17,
    TargetBottom = 18,
    SwitchDx = 19,
    SwitchDy = 20,
    Scale = 21,
    Showing = 22,
    Duration = 23,
    ZoomFrom = 24,
    SlideGap = 25,
    OldLeft = 26,
    OldTop = 27,
    OldRight = 28,
    OldBottom = 29,
}

/// <summary>A frame symbol of an effect (the contract's FrameSymbol, by its value).</summary>
enum FrameSymbolCode
{
    Time = 1,
    DragX = 2,
    DragY = 3,
    DragVelocityX = 4,
    DragVelocityY = 5,
}

/// <summary>A fact an effect branches on (the contract's EffectAtom, by its value).</summary>
enum EffectAtomKind
{
    HasTarget = 1,
    Maximized = 2,
    Fullscreen = 3,
    Dialog = 4,
}

/// <summary>A start symbol read.</summary>
sealed record StartLeaf(EffectSymbolCode Symbol) : IrLeaf(IrPhase.Start);

/// <summary>A frame symbol read.</summary>
sealed record FrameLeaf(FrameSymbolCode Symbol) : IrLeaf(IrPhase.Frame);

/// <summary>A driven value as kokeWM drives it, every frame.</summary>
sealed record DrivenLeaf(EffectValue Value) : IrLeaf(IrPhase.Frame);

/// <summary>A config.toml value, which either program may read.</summary>
sealed record ConfigLeaf(string Path) : IrLeaf(IrPhase.Any);
