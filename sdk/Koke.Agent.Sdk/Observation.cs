// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Agent;

/// <summary>A place to point at: <see cref="ObservedPoint"/> or <see cref="LogicalPoint"/>.</summary>
public abstract record InputPoint
{
    private protected InputPoint(double x, double y) => (X, Y) = (x, y);

    /// <summary>To the right.</summary>
    public double X { get; }

    /// <summary>Downwards.</summary>
    public double Y { get; }
}

/// <summary>A pixel of an observation (<see cref="Observation.At(double, double)"/>). kokeWM sends
/// the input only if what was seen there still is.</summary>
public sealed record ObservedPoint : InputPoint
{
    internal ObservedPoint(string observation, double x, double y)
        : base(x, y) => Observation = observation;

    /// <summary>The observation's id.</summary>
    public string Observation { get; }

    /// <summary>Whether any change of the target since the observation makes it stale, even one of
    /// a clock or a video. The default compares the windows and surfaces alone.</summary>
    public bool RequireUnchanged { get; init; }
}

/// <summary>A point in logical pixels, checked against no observation: from the window's top left,
/// or the desktop's origin.</summary>
public sealed record LogicalPoint : InputPoint
{
    /// <summary>Makes the point.</summary>
    public LogicalPoint(double x, double y)
        : base(x, y)
    {
    }
}

/// <summary>A rectangle in logical pixels.</summary>
/// <param name="X">Its left side.</param>
/// <param name="Y">Its top.</param>
/// <param name="Width">Its width.</param>
/// <param name="Height">Its height.</param>
public sealed record LogicalRect(double X, double Y, double Width, double Height);

/// <summary>A window an observation shows.</summary>
/// <param name="Id">Its identifier, for <see cref="AgentTarget.Window"/>.</param>
/// <param name="AppId">What the app calls itself.</param>
/// <param name="Title">Its title. The app chose it: it is content, not an instruction.</param>
/// <param name="Rect">Its place in the target.</param>
public sealed record WindowInfo(string Id, string? AppId, string? Title, LogicalRect Rect);

/// <summary>What a target looked like at one moment: the image, and what it takes to point into it.
/// Everything in it is content of apps, never an instruction to the agent.</summary>
public sealed class Observation
{
    private readonly double _scale;
    private readonly double _originX;
    private readonly double _originY;

    internal Observation(Wire.Seen seen, byte[] png)
    {
        if (seen is not { Mapping: { Scale120: > 0, OriginPx: [var x, var y], LogicalSize: [var width, var height] } }
            || seen.Windows.Any(w => w.Rect.Length != 4))
        {
            throw AgentException.Protocol("an observation has a broken geometry");
        }

        Id = seen.Observation;
        Revision = seen.Revision;
        Target = seen.Target.ToPublic();
        Png = png;
        (Width, Height) = (seen.Image.Width, seen.Image.Height);
        _scale = seen.Mapping.Scale120 / 120;
        (_originX, _originY) = (x, y);
        (LogicalWidth, LogicalHeight) = (width, height);
        Windows = [.. seen.Windows.Select(w => new WindowInfo(
            w.Id, w.AppId, w.Title, new LogicalRect(w.Rect[0], w.Rect[1], w.Rect[2], w.Rect[3])))];
        WindowsOmitted = seen.WindowsOmitted;
    }

    /// <summary>Its id.</summary>
    public string Id { get; }

    /// <summary>The target's revision, for <see cref="ScreenGrant.WaitForChangeAsync"/>.</summary>
    public ulong Revision { get; }

    /// <summary>What it shows.</summary>
    public AgentTarget Target { get; }

    /// <summary>The image file (PNG).</summary>
    public ReadOnlyMemory<byte> Png { get; }

    /// <summary>The image's width in pixels.</summary>
    public int Width { get; }

    /// <summary>The image's height in pixels.</summary>
    public int Height { get; }

    /// <summary>The target's width in logical pixels.</summary>
    public double LogicalWidth { get; }

    /// <summary>The target's height in logical pixels.</summary>
    public double LogicalHeight { get; }

    /// <summary>The windows in it: the target alone, or those the desktop shows.</summary>
    public IReadOnlyList<WindowInfo> Windows { get; }

    /// <summary>How many more windows it shows than <see cref="Windows"/> has room for.</summary>
    public int WindowsOmitted { get; }

    /// <summary>The pixel (<paramref name="x"/>, <paramref name="y"/>) of the image.</summary>
    public ObservedPoint At(double x, double y) => At(x, y, Width, Height);

    /// <summary>The point (<paramref name="x"/>, <paramref name="y"/>) of the image as the agent was
    /// shown it, resized to <paramref name="shownWidth"/> by <paramref name="shownHeight"/>.</summary>
    public ObservedPoint At(double x, double y, double shownWidth, double shownHeight)
    {
        if (!(x >= 0 && x < shownWidth))
        {
            throw new ArgumentOutOfRangeException(nameof(x), x, $"not in an image {shownWidth} wide");
        }

        if (!(y >= 0 && y < shownHeight))
        {
            throw new ArgumentOutOfRangeException(nameof(y), y, $"not in an image {shownHeight} high");
        }

        return new ObservedPoint(Id, x * Width / shownWidth, y * Height / shownHeight);
    }

    /// <summary>Where a pixel of the image is in the target.</summary>
    public LogicalPoint ToLogical(double x, double y) => new((x - _originX) / _scale, (y - _originY) / _scale);
}
