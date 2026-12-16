// SPDX-License-Identifier: GPL-3.0-or-later
using Koke.Policy.Host;
using Koke.Policy.Sdk;
using Koke.Policy.Sdk.Decorations;
using W = Koke.Policy.Wire.V1;

namespace Koke.Policy.Tests;

/// <summary>
/// The SDK's elastic easings (judgment-log 130): osu!framework's OutElastic, OutElasticHalf and
/// OutElasticQuarter as 64 values of its formulas, which go past 1, and a live cursor's transform
/// along one, whose track carries the table to kokeWM (which follows a table past 1: koke-ui's
/// <c>a_table_past_one_takes_a_track_past_its_end_value</c>); and OutQuint as 64 values of its
/// formula too (judgment-log 132.4).
/// </summary>
public class EasingTests
{
    // osu!framework's elastic easings, written out here apart from the SDK's: E = 2π / 0.3.
    static double Formula(Easing easing, double t)
    {
        const double E = 2 * Math.PI / 0.3;
        return easing switch
        {
            Easing.OutElastic => Math.Pow(2, -10 * t) * Math.Sin((t - 0.075) * E) + 1 - Math.Pow(2, -11) * t,
            Easing.OutElasticHalf => Math.Pow(2, -10 * t) * Math.Sin((0.5 * t - 0.075) * E) + 1 - Math.Pow(2, -11) * t,
            Easing.OutElasticQuarter => Math.Pow(2, -10 * t) * Math.Sin((0.25 * t - 0.075) * E) + 1 + Math.Pow(2, -11) * t,
            _ => throw new ArgumentOutOfRangeException(nameof(easing), easing, "not an elastic easing"),
        };
    }

    static Curve? CurveOf(Easing easing) => Assert.IsType<UiAnimation.Timed>(Animation.Timed(500, easing)).Curve;

    /// <summary>
    /// Each is 64 values, the formula's at t = i / 63 to within 1e-6 (the values are floats); the
    /// first is within 1e-6 of 0 and the last within 1e-6 of 1; past 1 in between, the highest
    /// within 0.006 below the formula's peak (which falls between two of the 64 times), and the
    /// peak itself osu!framework's (1.373, 1.153, 1.032).
    /// </summary>
    [Theory]
    [InlineData(Easing.OutElastic, 1.373)]
    [InlineData(Easing.OutElasticHalf, 1.153)]
    [InlineData(Easing.OutElasticQuarter, 1.032)]
    public void AnElasticEasingIs64ValuesOfOsuFrameworksFormula(Easing easing, double osuPeak)
    {
        var values = Assert.IsType<Curve.Lut>(CurveOf(easing)).Values;
        Assert.Equal(64, values.Count);
        for (int i = 0; i < values.Count; i++)
        {
            double want = Formula(easing, i / 63.0);
            Assert.True(Math.Abs(values[i] - want) <= 1e-6, $"{easing}'s value {i} is {values[i]}, the formula's {want}");
        }
        Assert.InRange((double)values[0], -1e-6, 1e-6);
        Assert.InRange((double)values[^1], 1 - 1e-6, 1 + 1e-6);
        double peak = Enumerable.Range(0, 100_001).Max(i => Formula(easing, i / 100_000.0));
        Assert.InRange(peak, osuPeak - 0.0005, osuPeak + 0.0005);
        Assert.InRange((double)values.Max(), peak - 0.006, peak + 1e-6);
        Assert.Same(CurveOf(easing), CurveOf(easing));
    }

    /// <summary>
    /// <see cref="Easing.OutQuint"/> is 64 values of osu!framework's <c>1 − (1 − t)⁵</c> at
    /// t = i / 63 to within 1e-6, from 0 to 1 (judgment-log 132.4: the chase of an osu!-like
    /// cursor's angle lags as osu!'s does), made once.
    /// </summary>
    [Fact]
    public void OutQuintIs64ValuesOfOsuFrameworksFormula()
    {
        var values = Assert.IsType<Curve.Lut>(CurveOf(Easing.OutQuint)).Values;
        Assert.Equal(64, values.Count);
        for (int i = 0; i < values.Count; i++)
        {
            double want = 1 - Math.Pow(1 - i / 63.0, 5);
            Assert.True(Math.Abs(values[i] - want) <= 1e-6, $"OutQuint's value {i} is {values[i]}, the formula's {want}");
        }
        Assert.Equal(0f, values[0]);
        Assert.Equal(1f, values[^1]);
        Assert.Same(CurveOf(Easing.OutQuint), CurveOf(Easing.OutQuint));
    }

    /// <summary>
    /// A live cursor's release along <see cref="Easing.OutElastic"/> (the osu! menu cursor's
    /// <c>t.Delay(1).ScaleTo(1, 499, Easing.OutElastic)</c>) passes the SDK's checks of stage 5,
    /// its segment's curve is the easing's table, and the host writes the 64 values on the wire.
    /// </summary>
    [Fact]
    public void ALiveCursorsElasticReleaseCarriesItsTableOnTheWire()
    {
        var context = new PolicyContext { ProtocolVersion = 5, Log = TextWriter.Null, Ui = new UiSession() };
        var cursor = new Cursor(new Box
        {
            Width = 24,
            Height = 24,
            CornerRadius = 12,
            Background = Colour.White,
            OnPress = t => t.Delay(1).ScaleTo(0.9, 799, Easing.OutQuint),
            OnRelease = t => t.Delay(1).ScaleTo(1, 499, Easing.OutElastic),
        }, new Point(12, 12))
        {
            Form = CursorForm.Replace,
            Live = new CursorLive(),
        };
        var declared = Assert.IsType<Command.DeclareCursor>(Assert.Single(new PolicyBuilder(context).Cursors(cursor).Build().Connected(new World { Serial = 1 })));
        var root = Assert.IsType<CursorLook.Tree>(declared.Cursor!.Look).Root;
        var release = Assert.Single(root.Motion!.Tracks, t => t.Trigger == UiTrigger.Release);
        var segment = Assert.Single(release.Segments);
        Assert.Equal(TimeSpan.FromMilliseconds(1), segment.Delay);
        Assert.Equal(TimeSpan.FromMilliseconds(499), segment.Duration);
        var table = Assert.IsType<Curve.Lut>(segment.Curve);
        Assert.Equal(CurveOf(Easing.OutElastic), table);

        var wire = WireMapping.ToWire(declared).DeclareCursor.Look.Tree;
        var written = Assert.Single(Assert.Single(wire.Motion.Tracks, t => t.Trigger == W.UiTrigger.Release).Segments);
        Assert.Equal(W.Curve.KindOneofCase.Lut, written.Curve.KindCase);
        Assert.Equal(table.Values, written.Curve.Lut.Values);
    }
}
