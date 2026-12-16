// SPDX-License-Identifier: MIT
namespace Koke.Policy.Sdk;

// How a node moves (stage 3; ADR-031 decisions 14-16, 34-37): tracks that a state change starts,
// implicit animations of its properties, and values the user's interaction drives. kokeWM plays
// them all on its own clock; none moves layout, hits or insets but FLIP's (UiProperty.Layout).

/// <summary>A node's draw-only tracks (at most 16), which turn about its style's origin.</summary>
public sealed record UiMotion(UiList<UiTrack> Tracks);

/// <summary>
/// What <paramref name="Trigger"/> starts: <paramref name="Segments"/> (1 to 32, all of one
/// property), each waiting its delay after the one before ends and moving from the value then to
/// its own.
/// </summary>
public sealed record UiTrack(UiTrigger Trigger, UiList<UiSegment> Segments)
{
    /// <summary>How many times the segments play in all, 1 to 16, each time from the value the trigger found; null: once.</summary>
    public uint? Repeat { get; init; }
}

/// <summary>A step of a track: to <paramref name="Value"/>.</summary>
public sealed record UiSegment(UiMotionValue Value)
{
    /// <summary>How long it waits first, at most 5 s (whole milliseconds).</summary>
    public TimeSpan Delay { get; init; }

    /// <summary>How long it takes, at most 5 s (whole milliseconds); zero: a jump.</summary>
    public TimeSpan Duration { get; init; }

    /// <summary>Its curve; null: linear.</summary>
    public Curve? Curve { get; init; }
}

/// <summary>Where a track's segment goes.</summary>
public abstract record UiMotionValue
{
    private protected UiMotionValue()
    {
    }

    /// <summary>Logical pixels added to the style's offset, -256 to 256 each.</summary>
    public sealed record Offset(UiVec2 Value) : UiMotionValue;

    /// <summary>The style's scale multiplied, 0 to 4 each.</summary>
    public sealed record Scale(UiVec2 Value) : UiMotionValue;

    /// <summary>Degrees clockwise added to the style's rotation, -3600 to 3600.</summary>
    public sealed record Rotation(float Degrees) : UiMotionValue;

    /// <summary>The node's and its children's opacity multiplied, 0 to 1.</summary>
    public sealed record Opacity(float Value) : UiMotionValue;

    /// <summary>The node and its children multiplied by a color, premultiplied.</summary>
    public sealed record Tint(UiColor Color) : UiMotionValue;
}

/// <summary>The state changes that start a node's tracks.</summary>
public enum UiTrigger
{
    /// <summary>The node starts to be drawn for its window: the window maps with it, or it becomes present.</summary>
    Appear = 1,
    /// <summary>The pointer comes onto it.</summary>
    HoverEnter = 2,
    /// <summary>The pointer leaves it.</summary>
    HoverLeave = 3,
    /// <summary>A button is pressed on it.</summary>
    Press = 4,
    /// <summary>The button is released.</summary>
    Release = 5,
    /// <summary>The window gains the policy's focus.</summary>
    FocusGain = 6,
    /// <summary>The window loses the policy's focus.</summary>
    FocusLoss = 7,
    /// <summary>A press and a release on it (a <see cref="UiRole.Custom"/> node's click goes to the policy then).</summary>
    Click = 8,
}

/// <summary>How a node's properties change when the declaration or the state changes them.</summary>
public abstract record UiAnimation
{
    private protected UiAnimation()
    {
    }

    /// <summary>At once, over an ancestor's animation.</summary>
    public sealed record None : UiAnimation;

    /// <summary>
    /// A spring that settles in about <paramref name="Response"/> seconds (0.05 to 5), as damped
    /// as <paramref name="DampingFraction"/> says (0.1 to 2; 1: critically): a change while it
    /// moves keeps its velocity.
    /// </summary>
    public sealed record Spring(float Response, float DampingFraction) : UiAnimation;

    /// <summary>Over <paramref name="Duration"/> (whole milliseconds), along <paramref name="Curve"/> (null: linear).</summary>
    public sealed record Timed(TimeSpan Duration, Curve? Curve) : UiAnimation;
}

/// <summary>How <paramref name="Property"/> changes, over the node's <see cref="UiNode.Animation"/>.</summary>
public sealed record UiPropertyAnimation(UiProperty Property, UiAnimation Animation);

/// <summary>The properties an animation can be given apart.</summary>
public enum UiProperty
{
    /// <summary>The solid color and the gradient stops' colors.</summary>
    Fill = 1,
    /// <summary>The border's width and color.</summary>
    Border = 2,
    /// <summary>The color of text and icons.</summary>
    Color = 3,
    /// <summary>The opacity.</summary>
    Opacity = 4,
    /// <summary>The corners' radius.</summary>
    CornerRadius = 5,
    /// <summary>The shadows' colors, radii, offsets and spreads (of the same count only).</summary>
    Shadows = 6,
    /// <summary>The offset, the scale and the rotation.</summary>
    Transform = 7,
    /// <summary>The backdrop's blur radius, saturation and tint.</summary>
    Backdrop = 8,
    /// <summary>The box (FLIP), appearing and leaving.</summary>
    Layout = 9,
    /// <summary>
    /// The text shadows' colors and offsets (of the same count and blends only); their radii and
    /// spreads change at once. Stage 5: a session of a lower stage gets the node without it.
    /// </summary>
    TextShadows = 10,
}

/// <summary>
/// A draw-only <paramref name="Target"/> that <paramref name="Component"/> of
/// <paramref name="Source"/> drives, through <paramref name="Stages"/> (at most 4, in order).
/// An angle's value may also chase what it reads and spin back once its source is off (stage 5).
/// </summary>
public sealed record UiBinding(UiBindTarget Target, UiInteraction Source, UiInputComponent Component, UiList<UiStage> Stages)
{
    /// <summary>The color the <c>*Mix</c> targets go to at 1 (at 0, the resolved one).</summary>
    public UiColor MixTo { get; init; }

    /// <summary>
    /// How the value drawn chases the value read while the source is on: each input that changes
    /// the value read starts it again from the value drawn then, moved by whole turns to the turn
    /// nearest the value read; a timed one along its curve from its start with no velocity, a
    /// spring with the velocity drawn. A way back then starts from the value drawn and its rate.
    /// With a chase or a spin back, the source coming on again while the value goes back (a new
    /// press, the pointer back after a cancel) lets it go on until the source reads its first
    /// angle, which it unwinds near (not the declared value). Null (or
    /// <see cref="UiAnimation.None"/>): the value read is drawn. An
    /// <see cref="UiInputComponent.Angle"/> binding's alone (kokeWM refuses it elsewhere). Stage
    /// 5: a session of a lower stage gets the node without the binding.
    /// </summary>
    public UiAnimation? Chase { get; init; }

    /// <summary>
    /// How the value goes back once the source is off (a release, a cancel, the binding taken
    /// away): from the value drawn with all the turns it made, along this duration and curve, with
    /// no velocity, over the duration and <see cref="SpinBackMillisecondsPerDegree"/> for each
    /// degree it goes back (at most 5 s in all). Null: on its property's spring from the turn
    /// nearest the declared value. A <see cref="UiInteraction.Press"/>
    /// <see cref="UiInputComponent.Angle"/> binding's alone (kokeWM refuses it elsewhere). Stage
    /// 5, as <see cref="Chase"/>.
    /// </summary>
    public UiAnimation.Timed? SpinBack { get; init; }

    /// <summary>
    /// The milliseconds a spin back takes more for each degree it goes back, 0 to 10 (kokeWM
    /// clamps it); not 0 without a <see cref="SpinBack"/> (kokeWM refuses it, NaN too). Stage 5,
    /// as <see cref="Chase"/>.
    /// </summary>
    public float SpinBackMillisecondsPerDegree { get; init; }
}

/// <summary>What a binding drives.</summary>
public enum UiBindTarget
{
    /// <summary>The offset's x.</summary>
    OffsetX = 1,
    /// <summary>The offset's y.</summary>
    OffsetY = 2,
    /// <summary>The scale, both ways.</summary>
    Scale = 3,
    /// <summary>The scale's x.</summary>
    ScaleX = 4,
    /// <summary>The scale's y.</summary>
    ScaleY = 5,
    /// <summary>The rotation.</summary>
    Rotation = 6,
    /// <summary>The opacity.</summary>
    Opacity = 7,
    /// <summary>The fill's mix with <see cref="UiBinding.MixTo"/>.</summary>
    FillMix = 8,
    /// <summary>The color's mix with <see cref="UiBinding.MixTo"/>.</summary>
    ColorMix = 9,
    /// <summary>The shadows' mix with <see cref="UiBinding.MixTo"/>.</summary>
    ShadowMix = 10,
    /// <summary>
    /// The text shadows' mix with <see cref="UiBinding.MixTo"/>. Stage 5: a session of a lower
    /// stage gets the node without the binding.
    /// </summary>
    TextShadowMix = 11,
}

/// <summary>The user's interaction a binding follows.</summary>
public enum UiInteraction
{
    /// <summary>While the pointer is on the node or the decoration.</summary>
    Pointer = 1,
    /// <summary>While a button is held on the node.</summary>
    Press = 2,
    /// <summary>While the window is moved.</summary>
    WindowDrag = 3,
    /// <summary>While the window is resized.</summary>
    WindowResize = 4,
}

/// <summary>Which value of the interaction a binding reads.</summary>
public enum UiInputComponent
{
    /// <summary><see cref="UiInteraction.Pointer"/>: -1 to 1 across the node's box from its middle; the others: logical pixels from the start. A release hands its rate on.</summary>
    X = 1,
    /// <summary>As <see cref="X"/>, down.</summary>
    Y = 2,
    /// <summary>The distance from the start.</summary>
    Length = 3,
    /// <summary>Logical pixels a second, at most 20000 either way. A release hands no rate on.</summary>
    VelocityX = 4,
    /// <summary>As <see cref="VelocityX"/>, down.</summary>
    VelocityY = 5,
    /// <summary>The speed.</summary>
    Speed = 6,
    /// <summary>
    /// Degrees, clockwise, +X is 0: the pointer's heading, or a press's from where it was
    /// pressed. Only in a live cursor's tree, driving the rotation through maps of slope 1 or -1
    /// (kokeWM refuses it elsewhere); its value may chase and spin back
    /// (<see cref="UiBinding.Chase"/>, <see cref="UiBinding.SpinBack"/>). Stage 5: a session of a
    /// lower stage gets the node without the binding.
    /// </summary>
    Angle = 7,
}

/// <summary>A step from a binding's input to its target.</summary>
public abstract record UiStage
{
    private protected UiStage()
    {
    }

    /// <summary>Linear: <paramref name="In0"/> to <paramref name="Out0"/> and <paramref name="In1"/> to <paramref name="Out1"/> (the ins apart).</summary>
    public sealed record Map(float In0, float In1, float Out0, float Out1) : UiStage;

    /// <summary>Into <paramref name="Min"/> to <paramref name="Max"/>.</summary>
    public sealed record Clamp(float Min, float Max) : UiStage;

    /// <summary>
    /// Past <paramref name="Min"/> or <paramref name="Max"/> by d, only
    /// <c>Range * (1 - 1 / (1 + d / Range))</c> farther (<paramref name="Range"/> above 0).
    /// </summary>
    public sealed record Rubber(float Min, float Max, float Range) : UiStage;
}
