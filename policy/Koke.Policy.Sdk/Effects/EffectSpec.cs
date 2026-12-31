// SPDX-License-Identifier: MIT
using System.Text;
using Koke.Policy.Sdk.Decorations;

namespace Koke.Policy.Sdk.Effects;

/// <summary>
/// What an effect's Build gives (m7-plan 4.4): the values kokeWM drives
/// (<see cref="Values"/>, each from its start to its end, keeping its value and velocity when a
/// running effect is interrupted) and how the window looks every frame of them (the properties
/// below, each an expression of the driven values' <see cref="EffectValue.Current"/>, the
/// frame's symbols and what the effect started with). A look left out is the window's own.
/// </summary>
public sealed class EffectSpec
{
    /// <summary>The values kokeWM drives, each of a prop of its own (at most 16).</summary>
    public IList<EffectValue> Values { get; } = [];

    /// <summary>How the values move unless a value says (<see cref="EffectValue.Motion"/>): a spring (<see cref="Spring.Smooth"/> by default) or timed.</summary>
    public EffectMotion Animation { get; init; } = Spring.Smooth;

    /// <summary>Where the window is drawn, by its edges (global logical pixels); null: where it rests.</summary>
    public SymRect? Drawn { get; init; }

    /// <summary>Its opacity, 0 to 1; null: 1.</summary>
    public Sym? Opacity { get; init; }

    /// <summary>Radians added to its own rotation; null: none.</summary>
    public Sym? Rotation { get; init; }

    /// <summary>How far it is squeezed into its target (<see cref="EffectContext.Target"/>: a minimize's, else the middle of the output's bottom edge, as a close's; a close whose <see cref="EffectProp.Squeeze"/> goes on from a minimize's: that one's), 0 to 1; null: not.</summary>
    public Sym? Squeeze { get; init; }

    /// <summary>The crossfade from its old content, 0 (old) to 1 (new); null: none.</summary>
    public Sym? Crossfade { get; init; }

    /// <summary>
    /// The user values of its shader that move (<see cref="WindowEffect.Shader"/>), in order after
    /// the shader's static <see cref="EffectShader.Params"/>: together at most 16 on a plane, 4 on
    /// a mesh. None without a shader.
    /// </summary>
    public IList<Sym> ShaderParams { get; } = [];
}

/// <summary>
/// A value an effect drives: kokeWM moves it from <see cref="From"/> to <see cref="To"/> (both
/// known when the effect starts) by its motion, and the frame's look reads where it is
/// (<see cref="Current"/>). A later effect that interrupts this one takes the value and its
/// velocity over on the same <see cref="Prop"/>; others start afresh.
/// </summary>
public sealed class EffectValue
{
    /// <summary>A value of <paramref name="prop"/> from <paramref name="from"/> to <paramref name="to"/>, made in a Build.</summary>
    /// <exception cref="EffectException">No Build runs, or the values are another Build's.</exception>
    public EffectValue(EffectProp prop, Sym from, Sym to)
    {
        var builder = IrBuilder.Current;
        from.In(builder);
        to.In(builder);
        Prop = prop;
        From = from;
        To = to;
        Current = new Sym(builder, builder.Read(new DrivenLeaf(this)));
    }

    /// <summary>What it is, and the unit it lands in.</summary>
    public EffectProp Prop { get; }

    /// <summary>Where it starts.</summary>
    public Sym From { get; }

    /// <summary>Where it ends (with <see cref="EffectMotion.Segments"/>, the last segment's target).</summary>
    public Sym To { get; }

    /// <summary>Its velocity at the start, a second; null: 0.</summary>
    public Sym? Velocity { get; init; }

    /// <summary>How it moves; null: the spec's <see cref="EffectSpec.Animation"/>.</summary>
    public EffectMotion? Motion { get; init; }

    /// <summary>
    /// For a continuing effect (<see cref="EffectKinds.Move"/>): the window's drag or resize that
    /// drives it while it is held (<see cref="Interaction.WindowDrag"/>, through its stages); on
    /// release it springs back to <see cref="To"/> with the velocity the stages give. Every case
    /// of the effect binds it alike.
    /// </summary>
    public InteractionValue? Binding { get; init; }

    /// <summary>Where it is, every frame, as kokeWM drives it.</summary>
    public Sym Current { get; }
}

/// <summary>What a driven value is (its channel), which an interrupting effect carries it by, and its unit.</summary>
public readonly record struct EffectProp
{
    EffectProp(EffectLookChannel look, uint key, EffectPrecision precision)
    {
        Look = look;
        Key = key;
        Precision = precision;
    }

    internal EffectLookChannel Look { get; }

    internal uint Key { get; }

    /// <summary>How it lands, which is its unit too.</summary>
    public EffectPrecision Precision { get; }

    /// <summary>The window's scale about its middle (the built-in effects' channel).</summary>
    public static EffectProp Scale { get; } = new(EffectLookChannel.Scale, 0, EffectPrecision.Scale);

    /// <summary>The window's opacity.</summary>
    public static EffectProp Opacity { get; } = new(EffectLookChannel.Alpha, 0, EffectPrecision.Fraction);

    /// <summary>How far the window is squeezed into its target.</summary>
    public static EffectProp Squeeze { get; } = new(EffectLookChannel.Squeeze, 0, EffectPrecision.Fraction);

    /// <summary>How far a zap folded the window.</summary>
    public static EffectProp Zap { get; } = new(EffectLookChannel.Zap, 0, EffectPrecision.Fraction);

    /// <summary>A value of the policy's own, <paramref name="key"/> (from 1), in <paramref name="unit"/>.</summary>
    /// <exception cref="ArgumentOutOfRangeException">The key is 0, or the unit none of <see cref="EffectPrecision"/>.</exception>
    public static EffectProp User(uint key, EffectPrecision unit)
    {
        ArgumentOutOfRangeException.ThrowIfZero(key);
        if (!Enum.IsDefined(unit)) throw new ArgumentOutOfRangeException(nameof(unit), unit, "no precision of an effect's value");
        return new(0, key, unit);
    }
}

/// <summary>How a driven value lands (koke-ui's precision steps), and its unit.</summary>
public enum EffectPrecision
{
    /// <summary>Logical pixels.</summary>
    Px = 1,
    /// <summary>A fraction (0 to 1).</summary>
    Fraction = 2,
    /// <summary>Degrees.</summary>
    Degrees = 3,
    /// <summary>A scale.</summary>
    Scale = 4,
}

/// <summary>A look channel of the built-in effects (the contract's EffectLook, by its value).</summary>
enum EffectLookChannel
{
    Scale = 1,
    Alpha = 2,
    Squeeze = 3,
    Zap = 4,
}

/// <summary>How a driven value moves: a UI animation (a spring by default), the trigger's, a configuration's, or segments in order.</summary>
public abstract class EffectMotion
{
    private protected EffectMotion()
    {
    }

    /// <summary><paramref name="animation"/>: a spring (<see cref="Spring"/>), timed (<see cref="Animation.Timed"/>) or none.</summary>
    public static implicit operator EffectMotion(UiAnimation animation) => new Animated(animation ?? throw new ArgumentNullException(nameof(animation)));

    /// <summary>The duration and curve the trigger resolves (the rule's, else the configuration's); <paramref name="otherwise"/> when neither gives one.</summary>
    public static EffectMotion FromTrigger(UiAnimation otherwise) => new Triggered(otherwise ?? throw new ArgumentNullException(nameof(otherwise)));

    /// <summary>The configuration's animation at <paramref name="path"/> (<c>"animations.open"</c>), which kokeWM reads.</summary>
    /// <exception cref="ArgumentException">The path is empty or longer than 256 bytes (UTF-8).</exception>
    public static EffectMotion FromConfig(string path) => new Configured(Config.Checked(path));

    /// <summary>
    /// <paramref name="segments"/> in order (1 to 32; ADR-032 decision 4's Delay and Then): each
    /// waits its delay after the one before ends and moves to its target; an interruption goes to
    /// the last one's, which is the value's <see cref="EffectValue.To"/>.
    /// </summary>
    public static EffectMotion Segments(params EffectSegment[] segments)
    {
        ArgumentNullException.ThrowIfNull(segments);
        foreach (var segment in segments) ArgumentNullException.ThrowIfNull(segment, nameof(segments));
        return new Stepped([.. segments]);
    }

    internal sealed class Animated(UiAnimation animation) : EffectMotion
    {
        public UiAnimation Animation { get; } = animation;
    }

    internal sealed class Triggered(UiAnimation otherwise) : EffectMotion
    {
        public UiAnimation Otherwise { get; } = otherwise;
    }

    internal sealed class Configured(string path) : EffectMotion
    {
        public string Path { get; } = path;
    }

    internal sealed class Stepped(IReadOnlyList<EffectSegment> segments) : EffectMotion
    {
        public IReadOnlyList<EffectSegment> Steps { get; } = segments;
    }
}

/// <summary>One segment of a value's motion: after <see cref="Delay"/>, to <see cref="To"/> over <see cref="Duration"/> (0: a jump) along <see cref="Curve"/>.</summary>
public sealed class EffectSegment(Sym to, TimeSpan duration, Curve? curve = null)
{
    /// <summary>Where it goes (known when the effect starts).</summary>
    public Sym To { get; } = to;

    /// <summary>How long it takes, whole milliseconds up to 5000.</summary>
    public TimeSpan Duration { get; } = duration;

    /// <summary>Its curve; null: linear.</summary>
    public Curve? Curve { get; } = curve;

    /// <summary>How long it waits after the segment before ends, whole milliseconds up to 5000; none by default.</summary>
    public TimeSpan Delay { get; init; }
}

/// <summary>The values of kokeWM's configuration (config.toml) an effect reads by their paths (m7-plan 12.9): kokeWM resolves them, so a change of the configuration applies without the policy.</summary>
public static class Config
{
    const int MaxPath = 256;

    /// <summary>The number at <paramref name="path"/> (<c>"effects.cube.zoom"</c>), read in a Build.</summary>
    /// <exception cref="ArgumentException">The path is empty or longer than 256 bytes (UTF-8).</exception>
    /// <exception cref="EffectException">No Build runs.</exception>
    public static Sym Number(string path)
    {
        var builder = IrBuilder.Current;
        return new(builder, builder.Read(new ConfigLeaf(Checked(path))));
    }

    /// <summary>The truth at <paramref name="path"/>, read in a Build.</summary>
    /// <exception cref="ArgumentException">The path is empty or longer than 256 bytes (UTF-8).</exception>
    /// <exception cref="EffectException">No Build runs.</exception>
    public static SymBool Bool(string path) => Number(path) != 0.0;

    /// <summary>The animation at <paramref name="path"/> (<c>"animations.open"</c>): <see cref="EffectMotion.FromConfig"/>.</summary>
    public static EffectMotion Animation(string path) => EffectMotion.FromConfig(path);

    internal static string Checked(string path)
    {
        ArgumentException.ThrowIfNullOrEmpty(path);
        if (Encoding.UTF8.GetByteCount(path) > MaxPath) throw new ArgumentException($"a configuration path is at most {MaxPath} bytes", nameof(path));
        return path;
    }
}
