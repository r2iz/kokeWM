// SPDX-License-Identifier: MIT
using System.Globalization;

namespace Koke.Policy.Sdk.Decorations;

/// <summary>
/// A property of a node that may follow the node's own hover and press: a value, a lambda of
/// the node's state (<see cref="Prop.Look{T}"/>: the SDK declares its hover and pressed
/// overrides), or, for a number that is drawn only, the user's interaction
/// (<see cref="InteractionValue"/>: kokeWM drives it, the SDK declares its binding).
/// </summary>
public sealed class Prop<T>
{
    readonly T _value = default!;
    readonly Func<NodeState, T>? _look;
    readonly InteractionValue? _bound;

    Prop(T value) => _value = value;

    internal Prop(Func<NodeState, T> look) => _look = look;

    Prop(InteractionValue bound) => _bound = bound;

    /// <summary>The property is <paramref name="value"/>.</summary>
    public static implicit operator Prop<T>(T value) => new(value);

    /// <summary>
    /// The property follows <paramref name="bound"/> while its interaction goes on, and springs
    /// back after (a drawn number's: opacity, rotation, scale, offset); a live cursor's angle may
    /// chase and spin back instead (<see cref="InteractionValue.Chase"/>,
    /// <see cref="InteractionValue.SpinBack"/>).
    /// </summary>
    public static implicit operator Prop<T>(InteractionValue bound) => new(bound);

    internal InteractionValue? Bound => _bound;

    /// <summary>The value in <paramref name="state"/> (which records what of it the lambda reads).</summary>
    internal T At(NodeState state) => _look is null ? _value : _look(state);
}

/// <summary>Makes <see cref="Prop{T}"/>s of a node's state, and names the properties an animation is given for.</summary>
public static class Prop
{
    /// <summary>
    /// The property as <paramref name="look"/> says in the node's state:
    /// <c>Background = Look(n =&gt; n.Pressed ? dark : n.Hovered ? light : plain)</c>. The SDK runs it
    /// unhovered, hovered and pressed, and declares what differs as the node's overrides.
    /// </summary>
    public static Prop<T> Look<T>(Func<NodeState, T> look) => new(look ?? throw new ArgumentNullException(nameof(look)));

    /// <summary>The fill (<see cref="Element.Background"/>, <see cref="Element.Fill"/>).</summary>
    public const UiProperty Background = UiProperty.Fill;

    /// <summary>The border's width and color.</summary>
    public const UiProperty Border = UiProperty.Border;

    /// <summary>The color of text and icons.</summary>
    public const UiProperty Colour = UiProperty.Color;

    /// <summary>The opacity.</summary>
    public const UiProperty Opacity = UiProperty.Opacity;

    /// <summary>The corners' radius.</summary>
    public const UiProperty CornerRadius = UiProperty.CornerRadius;

    /// <summary>The shadows and glows.</summary>
    public const UiProperty Shadows = UiProperty.Shadows;

    /// <summary>The offset, the scale and the rotation.</summary>
    public const UiProperty Transform = UiProperty.Transform;

    /// <summary>The glass behind the node.</summary>
    public const UiProperty Backdrop = UiProperty.Backdrop;

    /// <summary>The node's box (FLIP), its appearing and leaving.</summary>
    public const UiProperty Layout = UiProperty.Layout;

    /// <summary>The text shadows' colors and offsets (of the same count and blends); their radii and spreads change at once.</summary>
    public const UiProperty TextShadows = UiProperty.TextShadows;
}

/// <summary>Colors, as decorations write them.</summary>
public static class Colour
{
    /// <summary>No color.</summary>
    public static UiColor Transparent { get; } = new(0);

    /// <summary>White.</summary>
    public static UiColor White { get; } = new(0xFFFFFFFF);

    /// <summary>Black.</summary>
    public static UiColor Black { get; } = new(0x000000FF);

    /// <summary>
    /// The color of <paramref name="hex"/>: <c>#RRGGBB</c> or <c>#RRGGBBAA</c> (the <c>#</c> may be
    /// left out), straight alpha.
    /// </summary>
    /// <exception cref="FormatException">It is not 6 or 8 hexadecimal digits.</exception>
    public static UiColor FromHex(string hex)
    {
        ArgumentNullException.ThrowIfNull(hex);
        var digits = hex.StartsWith('#') ? hex[1..] : hex;
        if (digits.Length is not (6 or 8) || !uint.TryParse(digits, NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out uint value))
            throw new FormatException($"\"{hex}\" is no color of #RRGGBB or #RRGGBBAA");
        return new UiColor(digits.Length == 6 ? (value << 8) | 0xFF : value);
    }

    /// <summary>The color of red, green, blue and alpha, 0 to 255 each.</summary>
    public static UiColor FromRgba(byte r, byte g, byte b, byte a = 255) => new(((uint)r << 24) | ((uint)g << 16) | ((uint)b << 8) | a);
}

/// <summary>A decoration's insets: whole logical pixels around the window, 0 to 256 each.</summary>
public readonly record struct Insets
{
    /// <summary>The insets of each side, 0 by default.</summary>
    public Insets(uint top = 0, uint right = 0, uint bottom = 0, uint left = 0)
    {
        (Top, Right, Bottom, Left) = (top, right, bottom, left);
    }

    /// <summary>Above the window.</summary>
    public uint Top { get; init; }

    /// <summary>Right of the window.</summary>
    public uint Right { get; init; }

    /// <summary>Below the window.</summary>
    public uint Bottom { get; init; }

    /// <summary>Left of the window.</summary>
    public uint Left { get; init; }

    /// <summary>The same on every side.</summary>
    public static Insets All(uint each) => new(each, each, each, each);

    internal UiInsets ToUi()
    {
        foreach (uint side in (ReadOnlySpan<uint>)[Top, Right, Bottom, Left])
        {
            if (side > 256) throw new DecorationException($"an inset is 0 to 256 logical pixels, not {side}");
        }
        return new UiInsets(Top, Right, Bottom, Left);
    }
}

/// <summary>Springs, the default way a node's properties change (ADR-031 decision 35).</summary>
public static class Spring
{
    /// <summary>Settles in about half a second, without overshoot (the SDK's default).</summary>
    public static UiAnimation Smooth { get; } = new UiAnimation.Spring(0.5f, 1.0f);

    /// <summary>Settles in about half a second, overshooting a little.</summary>
    public static UiAnimation Snappy { get; } = new UiAnimation.Spring(0.5f, 0.85f);

    /// <summary>Settles in about half a second, bouncing.</summary>
    public static UiAnimation Bouncy { get; } = new UiAnimation.Spring(0.5f, 0.7f);

    /// <summary>A spring that settles in about <paramref name="response"/> seconds (0.05 to 5), as damped as <paramref name="dampingFraction"/> (0.1 to 2; 1 critically).</summary>
    public static UiAnimation With(double response, double dampingFraction) => new UiAnimation.Spring((float)response, (float)dampingFraction);
}

/// <summary>How a node's properties change (<see cref="Element.Animation"/>).</summary>
public static class Animation
{
    /// <summary>The SDK's default: <see cref="Spring.Smooth"/>.</summary>
    public static UiAnimation Default => Spring.Smooth;

    /// <summary>At once, over an ancestor's animation.</summary>
    public static UiAnimation None { get; } = new UiAnimation.None();

    /// <summary>Over <paramref name="milliseconds"/> (whole), along <paramref name="easing"/>.</summary>
    public static UiAnimation Timed(double milliseconds, Easing easing = Easing.None) =>
        new UiAnimation.Timed(TimeSpan.FromMilliseconds(Math.Round(milliseconds)), Easings.Curve(easing));
}

/// <summary>
/// osu!framework's easings that a decoration's transforms and timed animations take:
/// <see cref="None"/> is linear, <see cref="OutQuint"/> and the elastic ones are 64 values
/// (<see cref="Curve.Lut"/>) of osu!framework's formulas, and the others are cubic-bezier fits of
/// osu!framework's (easings.net's; <see cref="In"/>, <see cref="Out"/> and <see cref="InOut"/>
/// are cubic where osu!framework's are quadratic).
/// </summary>
public enum Easing
{
    /// <summary>Linear.</summary>
    None,
    /// <summary>Starts slowly (cubic).</summary>
    In,
    /// <summary>Ends slowly (cubic).</summary>
    Out,
    /// <summary>Starts and ends slowly (cubic).</summary>
    InOut,
    /// <summary>Starts slowly (quintic).</summary>
    InQuint,
    /// <summary>Ends slowly (quintic): 64 values of osu!framework's <c>1 − (1 − t)⁵</c>.</summary>
    OutQuint,
    /// <summary>Starts and ends slowly (quintic).</summary>
    InOutQuint,
    /// <summary>Starts slowly (sine).</summary>
    InSine,
    /// <summary>Ends slowly (sine).</summary>
    OutSine,
    /// <summary>Starts and ends slowly (sine).</summary>
    InOutSine,
    /// <summary>Goes back a little first.</summary>
    InBack,
    /// <summary>Goes past its end a little.</summary>
    OutBack,
    /// <summary>
    /// Goes past its end and swings about it, settling: up to 1.37 of the way at about an eighth
    /// of the time (kokeWM keeps each property in its range: an opacity stops at 1).
    /// </summary>
    OutElastic,
    /// <summary>As <see cref="OutElastic"/> with half as many swings: up to 1.15 of the way.</summary>
    OutElasticHalf,
    /// <summary>As <see cref="OutElastic"/> with a quarter as many swings: up to 1.03 of the way.</summary>
    OutElasticQuarter,
}

static class Easings
{
    // osu!framework's OutQuint in 64 values, made once: 1 - (1 - t)^5 (a chase along it lags as
    // osu!'s does, where a cubic-bezier fit lags about 9% more).
    static readonly Curve.Lut OutQuint = Table(t => 1 - Math.Pow(1 - t, 5));

    // osu!framework's elastic easings in 64 values, made once: 2^(-10t) sin((k t - 0.075) 2pi / 0.3)
    // + 1 + c t, where k is how fast it swings and c (2^-11 either way) brings it to 1 at t = 1.
    static readonly Curve.Lut OutElastic = Elastic(1, -1.0 / 2048);
    static readonly Curve.Lut OutElasticHalf = Elastic(0.5, -1.0 / 2048);
    static readonly Curve.Lut OutElasticQuarter = Elastic(0.25, 1.0 / 2048);

    // The cubic-bezier fits of the others (easings.net).
    public static Curve? Curve(Easing easing) => easing switch
    {
        Easing.None => null,
        Easing.In => new Curve.Bezier(0.32, 0, 0.67, 0),
        Easing.Out => new Curve.Bezier(0.33, 1, 0.68, 1),
        Easing.InOut => new Curve.Bezier(0.65, 0, 0.35, 1),
        Easing.InQuint => new Curve.Bezier(0.64, 0, 0.78, 0),
        Easing.OutQuint => OutQuint,
        Easing.InOutQuint => new Curve.Bezier(0.83, 0, 0.17, 1),
        Easing.InSine => new Curve.Bezier(0.12, 0, 0.39, 0),
        Easing.OutSine => new Curve.Bezier(0.61, 1, 0.88, 1),
        Easing.InOutSine => new Curve.Bezier(0.37, 0, 0.63, 1),
        Easing.InBack => new Curve.Bezier(0.36, 0, 0.66, -0.56),
        Easing.OutBack => new Curve.Bezier(0.34, 1.56, 0.64, 1),
        Easing.OutElastic => OutElastic,
        Easing.OutElasticHalf => OutElasticHalf,
        Easing.OutElasticQuarter => OutElasticQuarter,
        _ => throw new ArgumentOutOfRangeException(nameof(easing), easing, "no easing"),
    };

    static Curve.Lut Elastic(double k, double c) =>
        Table(t => Math.Pow(2, -10 * t) * Math.Sin((k * t - 0.075) * (2 * Math.PI / 0.3)) + 1 + c * t);

    // An easing's 64 values at t = i / 63.
    static Curve.Lut Table(Func<double, double> easing) => new([.. Enumerable.Range(0, 64).Select(i => (float)easing(i / 63.0))]);
}

/// <summary>The user's interactions that drive a node's drawn numbers (ADR-031 decision 37).</summary>
public static class Interaction
{
    /// <summary>
    /// The pointer on the node: X and Y from -1 to 1 across its box from its middle. In a live
    /// cursor's tree (<see cref="Cursor.Live"/>) always on, of its velocity, speed and angle alone.
    /// </summary>
    public static InteractionSource Pointer { get; } = new(UiInteraction.Pointer);

    /// <summary>
    /// A button held on the node: logical pixels from where it was pressed. In a live cursor's
    /// tree, one of its buttons held anywhere: global logical pixels.
    /// </summary>
    public static InteractionSource Press { get; } = new(UiInteraction.Press);

    /// <summary>The window being moved: logical pixels from where the move started.</summary>
    public static InteractionSource WindowDrag { get; } = new(UiInteraction.WindowDrag);

    /// <summary>The window being resized: logical pixels the size changed by.</summary>
    public static InteractionSource WindowResize { get; } = new(UiInteraction.WindowResize);
}

/// <summary>An interaction, whose values a binding reads.</summary>
public sealed class InteractionSource
{
    readonly UiInteraction _source;

    internal InteractionSource(UiInteraction source) => _source = source;

    /// <summary>Its x (across the node for the pointer, else logical pixels); a release hands its rate on.</summary>
    public InteractionValue X => new(_source, UiInputComponent.X, []);

    /// <summary>Its y, down.</summary>
    public InteractionValue Y => new(_source, UiInputComponent.Y, []);

    /// <summary>Its distance from the start.</summary>
    public InteractionValue Length => new(_source, UiInputComponent.Length, []);

    /// <summary>Its speed rightwards, logical pixels a second.</summary>
    public InteractionValue VelocityX => new(_source, UiInputComponent.VelocityX, []);

    /// <summary>Its speed downwards, logical pixels a second.</summary>
    public InteractionValue VelocityY => new(_source, UiInputComponent.VelocityY, []);

    /// <summary>Its speed.</summary>
    public InteractionValue Speed => new(_source, UiInputComponent.Speed, []);

    /// <summary>
    /// Its heading, degrees clockwise, +X 0 (stage 5): the pointer's direction of motion, or a
    /// press's direction from where it was pressed, unwound to the turn nearest the value before
    /// (still below 60 logical pixels a second or 4 from the press: the angle before). Only in a
    /// live cursor's tree (<see cref="Cursor.Live"/>), driving its rotation through maps of slope 1
    /// or -1: a decoration, a cursor at rest or an effect that reads it is refused. Its value may
    /// chase what it reads (<see cref="InteractionValue.Chase"/>) and, a press's, spin back with
    /// the turns it made (<see cref="InteractionValue.SpinBack"/>).
    /// </summary>
    public InteractionValue Angle => new(_source, UiInputComponent.Angle, []);
}

/// <summary>
/// A value of an interaction through its stages (at most 4), and an angle's chase and spin back:
/// what a binding drives a property with.
/// </summary>
public sealed class InteractionValue
{
    const int MaxStages = 4;

    internal InteractionValue(UiInteraction source, UiInputComponent component, UiList<UiStage> stages)
        : this(source, component, stages, null, null, 0)
    {
    }

    InteractionValue(UiInteraction source, UiInputComponent component, UiList<UiStage> stages, UiAnimation? chased, UiAnimation.Timed? spunBack, float millisecondsPerDegree)
    {
        (Source, Component, Stages) = (source, component, stages);
        (Chased, SpunBack, MillisecondsPerDegree) = (chased, spunBack, millisecondsPerDegree);
    }

    internal UiInteraction Source { get; }

    internal UiInputComponent Component { get; }

    internal UiList<UiStage> Stages { get; }

    internal UiAnimation? Chased { get; }

    internal UiAnimation.Timed? SpunBack { get; }

    internal float MillisecondsPerDegree { get; }

    /// <summary>The binding of <paramref name="target"/> to this value.</summary>
    internal UiBinding Binding(UiBindTarget target) =>
        new(target, Source, Component, Stages) { Chase = Chased, SpinBack = SpunBack, SpinBackMillisecondsPerDegree = MillisecondsPerDegree };

    /// <summary>Linearly: <paramref name="in0"/> to <paramref name="out0"/> and <paramref name="in1"/> to <paramref name="out1"/> (the ins apart).</summary>
    /// <exception cref="ArgumentException">The ins are equal.</exception>
    public InteractionValue Map(double in0, double in1, double out0, double out1)
    {
        if (in0 == in1) throw new ArgumentException("a map's two ins are apart", nameof(in1));
        return Then(new UiStage.Map((float)in0, (float)in1, (float)out0, (float)out1));
    }

    /// <summary>Into <paramref name="min"/> to <paramref name="max"/>.</summary>
    public InteractionValue Clamp(double min, double max) => Then(new UiStage.Clamp((float)min, (float)max));

    /// <summary>Past <paramref name="min"/> or <paramref name="max"/>, less and less farther (iOS's rubber band), within <paramref name="range"/> (above 0).</summary>
    public InteractionValue Rubber(double min, double max, double range)
    {
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(range);
        return Then(new UiStage.Rubber((float)min, (float)max, (float)range));
    }

    /// <summary>A mix of a color toward <paramref name="to"/>, this value from 0 (the color) to 1 (<paramref name="to"/>).</summary>
    public InteractionMix Mix(UiColor to) => new(this, to);

    /// <summary>
    /// Its value drawn chasing the value read along <paramref name="animation"/> (stage 5; an
    /// angle's alone): osu!'s menu cursor turns along <c>Animation.Timed(120, Easing.OutQuint)</c>.
    /// Each input that changes the value read starts the chase again from the value drawn then, at
    /// the turn nearest the value read: a timed one from its curve's start with no velocity, a
    /// spring with the velocity drawn. <see cref="Animation.None"/>: the value read is drawn, as
    /// without. A chase or a spin back lets the source coming on again (a new press, the pointer
    /// back after a cancel) take over the way back (see <see cref="UiBinding.Chase"/>). It comes
    /// before or after the stages alike; the last one given is kept.
    /// </summary>
    /// <exception cref="InvalidOperationException">It is no angle: kokeWM refuses a chase of any other value (its words).</exception>
    public InteractionValue Chase(UiAnimation animation)
    {
        ArgumentNullException.ThrowIfNull(animation);
        if (Component != UiInputComponent.Angle) throw new InvalidOperationException(CursorTree.TurningOffTheAngle);
        return new(Source, Component, Stages, animation, SpunBack, MillisecondsPerDegree);
    }

    /// <summary>
    /// Once its press ends (a release, a cancel, the binding taken away by a redeclaration), its
    /// value going back from the value drawn with all the turns it made, along
    /// <paramref name="timed"/> with no velocity, over its duration and
    /// <paramref name="millisecondsPerDegree"/> for each degree it goes back (at most 5 s in all;
    /// kokeWM clamps the milliseconds per degree to 10) (stage 5; a press's angle alone):
    /// osu!'s menu cursor spins back along
    /// <c>SpinBack(Animation.Timed(200, Easing.OutElasticQuarter), 400.0 / 960)</c>. Without one, the
    /// value springs back from the turn nearest the declared value. It comes before or after the
    /// stages alike; the last one given is kept.
    /// </summary>
    /// <exception cref="InvalidOperationException">It is no angle, or the pointer's, whose source never ends in a live cursor's tree: kokeWM refuses a spin back of either (its words; before the arguments' checks, as kokeWM checks a binding's rules before its numbers).</exception>
    /// <exception cref="ArgumentException"><paramref name="timed"/> is not <see cref="UiAnimation.Timed"/> (<see cref="Animation.Timed"/>).</exception>
    /// <exception cref="ArgumentOutOfRangeException"><paramref name="millisecondsPerDegree"/> is NaN, infinite or negative, or infinite as a float (past its range) (kokeWM clamps a raw negative one to 0).</exception>
    public InteractionValue SpinBack(UiAnimation timed, double millisecondsPerDegree = 0)
    {
        ArgumentNullException.ThrowIfNull(timed);
        if (Component != UiInputComponent.Angle) throw new InvalidOperationException(CursorTree.TurningOffTheAngle);
        if (Source == UiInteraction.Pointer) throw new InvalidOperationException(CursorTree.SpinBackOfThePointer);
        if (timed is not UiAnimation.Timed spin) throw new ArgumentException($"a spin back is timed (Animation.Timed), not {timed}", nameof(timed));
        var ms = (float)millisecondsPerDegree;
        if (!float.IsFinite(ms) || ms < 0)
            throw new ArgumentOutOfRangeException(nameof(millisecondsPerDegree), millisecondsPerDegree, "a spin back's milliseconds per degree is finite (as a float) and not negative");
        return new(Source, Component, Stages, Chased, spin, ms);
    }

    InteractionValue Then(UiStage stage)
    {
        if (Stages.Count >= MaxStages) throw new InvalidOperationException($"a binding has at most {MaxStages} stages");
        return new(Source, Component, [.. Stages, stage], Chased, SpunBack, MillisecondsPerDegree);
    }
}

/// <summary>A color mixed toward <see cref="To"/> as an interaction's value goes from 0 to 1 (<see cref="Element.MixBackground"/>).</summary>
public sealed class InteractionMix
{
    internal InteractionMix(InteractionValue value, UiColor to) => (Value, To) = (value, to);

    internal InteractionValue Value { get; }

    /// <summary>The color at 1.</summary>
    public UiColor To { get; }
}

/// <summary>
/// A value the policy holds and a decoration's <c>Build</c> reads (ADR-031 decision 46): when it
/// changes, the SDK builds the decoration again and sends kokeWM the difference. kokeWM's own
/// state (hover, focus, the window's state and title) is read from <see cref="DecorationState"/>
/// instead, which needs no round trip.
/// </summary>
public sealed class Bindable<T>(T value) : IBindable
{
    T _value = value;

    /// <summary>Its value; setting another one builds the decorations that read it again.</summary>
    public T Value
    {
        get
        {
            Evaluation.Current?.Bound(this);
            return _value;
        }
        set
        {
            if (EqualityComparer<T>.Default.Equals(_value, value)) return;
            _value = value;
            Changed?.Invoke();
        }
    }

    /// <summary>What it changed to, after.</summary>
    public event Action? Changed;
}

/// <summary>A bindable of any type, as the SDK watches it.</summary>
interface IBindable
{
    event Action? Changed;
}
