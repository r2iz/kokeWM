// SPDX-License-Identifier: GPL-3.0-or-later
using System.Globalization;
using Koke.AgentPanel.Generator;
using Koke.Policy.Sdk;

namespace Koke.AgentPanel.Tests;

public sealed class EmitterTests
{
    private static readonly Tone Ink = new Tone.Fixed(new UiColor(0x0716_1CFF));
    private static readonly UiAnimation.Timed Timed = new(TimeSpan.FromMilliseconds(100), new Curve.Bezier(0.2, 0, 0, 1));
    private static readonly Label Text = new(new Say.Words("操作 \"{Peer}\"", "Control \\{Peer}"), Type.Body, Extent.FullLess(48)) { Ink = Ink };

    private static readonly Button Press = new(Act.Take, new Say.Words("停止", "Stop"), Extent.Of(80), 32)
    {
        CornerRadius = 9,
        Rest = new(Ink, Ink, Ink),
        Hover = new(new Tone.Accent(), Ink, Ink),
        Pressed = new(new Tone.Mix(Ink, new Tone.Accent(), 0.16f), Ink, Ink),
        Asleep = new(Ink, Ink, new Tone.Accent()),
    };

    private static readonly CursorInk Dark = new CursorInk.Fixed(new(0.009f, 0.018f, 0.034f));

    private static readonly CursorStroke Line = new(new(3.71, 3.71), new(7.21, 19.71), 10.5, Dark);

    private static readonly CursorDefinition Arrow = new()
    {
        Strokes = [Line, Line with { Width = 5.5, Ink = new CursorInk.Accent() }],
        Badge = new()
        {
            At = new(13.5, 14.5),
            Padding = new(5, 4),
            CornerRadius = 7.5,
            Border = 1.5,
            Dot = 1,
            Fill = Dark,
            Edge = new CursorInk.Accent(),
            Ink = new CursorInk.Fixed(new(1, 1, 1)),
        },
        Name = new()
        {
            Type = Type.Caption,
            Margin = 2,
            Gap = 5,
            End = 8,
            CornerRadius = 9.5,
            Most = 160,
            Fill = Dark,
            Ink = new CursorInk.Accent(),
        },
        Ring = new([new(11, 4, Dark)], Timed),
    };

    private static Box Around(params UiList<Part> children) => new(children) { Style = new() };

    private static Box Card(params UiList<Part> children) => Around(children) with { Card = true };

    private static PanelDefinition Define() => new()
    {
        Accents = new(new(0x64AE_FFFF), new(0x08D4_B3FF), new(0xFFA3_17FF)),
        Types = new(new(24, 700), new(17, 600), new(15, 400), new(12.5f, 400), new(14, 600)),
        Motion = new(Timed, Timed, Timed, Timed),
        Prompt = Around(),
        Active = Around(),
        Notice = Around(),
        Badge = Around(),
        MaxWidth = 540,
        MinWidth = 416,
        Gap = 12,
        BadgeWidth = 300,
        NamedBadgeWidth = 400,
        BadgeHeight = 40,
        Cursor = Arrow,
        Pointer = [new(5, new(0.009f, 0.018f, 0.034f)), new(3, new(1, 1, 1))],
        FrameWidth = 4,
    };

    private static string Written(Part prompt) => OneLine(PanelWriter.Write(Define() with { Prompt = prompt }));

    /// <summary>Without the layout of the lines.</summary>
    private static string OneLine(string rust) =>
        string.Join(' ', rust.Split((char[])[' ', '\n'], StringSplitOptions.RemoveEmptyEntries))
            .Replace("{ ", "{").Replace(", }", "}").Replace(" }", "}")
            .Replace("[ ", "[").Replace(", ]", "]").Replace("( ", "(").Replace(", )", ")");

    [Fact]
    public void ThePanelIsOneConstant()
    {
        var rust = OneLine(PanelWriter.Write(Define()));
        Assert.StartsWith("pub(super) const PANEL: PanelDefinition = PanelDefinition {accents: Palette "
            + "{view: Color(0x64AEFFFF), control: Color(0x08D4B3FF), desktop: Color(0xFFA317FF)},", rust);
        Assert.Contains("caption: TypeStyle {size: 12.5, weight: 400}", rust);
        Assert.Contains("motion: ButtonMotion {enter: Ease {ms: 100, bezier: [0.2, 0.0, 0.0, 1.0]}, leave: ", rust);
        Assert.EndsWith("max_width: 540.0, min_width: 416.0, gap: 12.0, badge_width: 300.0, named_badge_width: 400.0, badge_height: 40.0, "
            + "cursor: CursorDefinition {strokes: &["
            + "CursorStroke {from: [3.71, 3.71], to: [7.21, 19.71], width: 10.5, ink: CursorInk::Fixed([0.009, 0.018, 0.034])}, "
            + "CursorStroke {from: [3.71, 3.71], to: [7.21, 19.71], width: 5.5, ink: CursorInk::Accent}], "
            + "badge: CursorBadge {at: [13.5, 14.5], padding: [5.0, 4.0], radius: 7.5, border: 1.5, dot: 1.0, "
            + "fill: CursorInk::Fixed([0.009, 0.018, 0.034]), edge: CursorInk::Accent, ink: CursorInk::Fixed([1.0, 1.0, 1.0])}, "
            + "name: CursorName {font: Type::Caption, margin: 2.0, gap: 5.0, end: 8.0, radius: 9.5, most: 160.0, "
            + "fill: CursorInk::Fixed([0.009, 0.018, 0.034]), ink: CursorInk::Accent}, "
            + "ring: CursorRing {bands: &[RingBand {radius: 11.0, width: 4.0, ink: CursorInk::Fixed([0.009, 0.018, 0.034])}], "
            + "release: Ease {ms: 100, bezier: [0.2, 0.0, 0.0, 1.0]}}}, "
            + "pointer: &[PointerDisc {radius: 5.0, color: [0.009, 0.018, 0.034]}, PointerDisc {radius: 3.0, color: [1.0, 1.0, 1.0]}], "
            + "frame_width: 4.0};", rust);
    }

    [Fact]
    public void ABoxHasOnlyTheLayoutAndShapeRustTakes()
    {
        var box = new Box
        {
            Style = new()
            {
                Direction = UiDirection.Column,
                AlignItems = UiAlign.Center,
                JustifyContent = UiJustify.SpaceBetween,
                Gap = 4,
                Padding = new(1, 2, 3, 4),
                CornerRadius = 14,
                BorderWidth = 1,
                Shadows = [new() { Color = new(0x0000_0066), Radius = 44, OffsetY = 16 }],
            },
            Width = Extent.Of(20),
            Height = 30,
            Fill = Ink,
            Edge = new Tone.Accent(),
            Layer = true,
        };
        Assert.Contains(
            "prompt: Part::Box {style: BoxStyle {direction: Direction::Column, align: Align::Center, "
            + "justify: Justify::SpaceBetween, gap: 4.0, padding: [1.0, 2.0, 3.0, 4.0], radius: 14.0, border: 1.0, "
            + "shadows: &[Shade {color: Color(0x00000066), radius: 44.0, x: 0.0, y: 16.0}]}, "
            + "width: Some(Extent {full: false, px: 20.0}), height: Some(30.0), "
            + "fill: Some(Tone::Fixed(Color(0x07161CFF))), edge: Some(Tone::Accent), layer: true, card: false, children: &[]}",
            Written(box));
        Assert.Contains(
            "prompt: Part::Box {style: BoxStyle {direction: Direction::Row, align: Align::Stretch, "
            + "justify: Justify::Start, gap: 0.0, padding: [0.0, 0.0, 0.0, 0.0], radius: 0.0, border: 0.0, shadows: &[]}, "
            + "width: None, height: None, fill: None, edge: None, layer: false, card: false, children: &[]}",
            Written(Around()));
    }

    [Fact]
    public void ATextIsWrittenInBothLanguages()
    {
        Assert.Contains(
            "&[Part::Label {text: Say::Words {ja: \"操作 \\\"{Peer}\\\"\", en: \"Control \\\\{Peer}\"}, font: Type::Body, "
            + "width: Extent {full: true, px: -48.0}, room: None, ink: Tone::Fixed(Color(0x07161CFF)), "
            + "align: TextAlign::Start, fit: Fit::Whole, wrap: false}]",
            Written(Around(Text)));
        Assert.Contains("room: Some(48.0)", Written(Around(Text with { Room = 48 })));
        Assert.Contains(
            "text: Say::Join(&[Say::Of(Data::Requester), Say::Known(Data::Notice, &[(\"Done\", \"完了\")])])",
            Written(Around(Text with { Text = new Say.Join(new Say.Of(Data.Requester), new Say.Known(Data.Notice, [new("Done", "完了")])) })));
    }

    [Fact]
    public void TheOtherPartsAreWritten()
    {
        Assert.Contains("Part::Picture {glyph: Glyph::Eye, side: 20.0, ink: Tone::Accent}", Written(Around(new Picture(Glyph.Eye, 20, new Tone.Accent()))));
        Assert.Contains("Part::Meter {width: Extent {full: false, px: 90.0}, height: 4.0, fill: Tone::Accent, track: Tone::Fixed(Color(0x07161CFF))}", Written(Around(new Meter(Extent.Of(90), 4, new Tone.Accent(), Ink))));
        Assert.Contains("Part::Figures {clock: Clock::Minutes, cell: 7.5, colon: 4.0, ink: Tone::Accent}", Written(Around(new Figures(Clock.Minutes, 7.5f, 4, new Tone.Accent()))));
        Assert.Contains(
            "Part::Choose(&[Case {when: &[(Fact::Controls, true), (Fact::Desktop, false)], children: &[]}, Case {when: &[], children: &[]}])",
            Written(new Choose(new Case(Given.Controls & !Given.Desktop), new Case(When.Always))));
        Assert.Contains("active: Part::Each(&Part::Choose(&[])),", OneLine(PanelWriter.Write(Define() with { Active = new Each(new Choose()) })));
        Assert.Contains(
            "Part::Button {act: Act::Take, text: Say::Words {ja: \"停止\", en: \"Stop\"}, width: Extent {full: false, px: 80.0}, "
            + "height: 32.0, radius: 9.0, rest: Look {",
            Written(Card(Press)));
        Assert.Contains("pressed: Look {fill: Tone::Mix(&Tone::Fixed(Color(0x07161CFF)), &Tone::Accent, 0.16), ", Written(Card(Press)));
    }

    [Theory]
    [InlineData("de-DE")]
    [InlineData("ar-SA")]
    [InlineData("tr-TR")]
    public void TheCultureChangesNothing(string culture)
    {
        var was = CultureInfo.CurrentCulture;
        var expected = PanelWriter.Write(Panel.Define());
        try
        {
            CultureInfo.CurrentCulture = CultureInfo.GetCultureInfo(culture);
            Assert.Equal(expected, PanelWriter.Write(Panel.Define()));
        }
        finally
        {
            CultureInfo.CurrentCulture = was;
        }

        Assert.DoesNotContain('\r', expected);
        Assert.EndsWith("\n", expected);
    }

    public static TheoryData<string, Part> RefusedParts => new()
    {
        { "Opacity", Around() with { Style = new() { Opacity = 0.5f } } },
        { "Offset", Around() with { Style = new() { Offset = new(0, 1) } } },
        { "Fill", Around() with { Style = new() { Fill = new UiFill.Solid(new(0xFF)) } } },
        { "Width", Around() with { Style = new() { Width = new UiLength.Px(1) } } },
        { "size", Around() with { Style = new() { Gap = float.NaN } } },
        { "size", Around() with { Style = new() { Padding = new(0, 0, -1, 0) } } },
        { "shadow", Around() with { Style = new() { Shadows = [new() { Spread = 1 }] } } },
        { "shadow", Around() with { Style = new() { Shadows = [new() { Blend = UiBlend.Add }] } } },
        { "size", Around() with { Height = -1 } },
        { "size", Around() with { Width = Extent.Of(float.PositiveInfinity) } },
        { "size", Around() with { Width = Extent.Of(-1) } },
        { "size", Around() with { Width = new Extent(true, 1) } },
        { "opaque", Around() with { Fill = new Tone.Fixed(new(0x1122_3380)) } },
        { "part", Around() with { Fill = new Tone.Mix(Ink, Ink, 1.5f) } },
        { "size", Around(Text with { Room = float.NaN }) },
        { "ASCII", Around(Text with { Text = new Say.Words("…", "…") }) },
        { "holes", Around(Text with { Text = new Say.Words("{Views}", "{Controls}") }) },
        { "holes", Around(Text with { Text = new Say.Words("{Name}", "{Name}") }) },
        { "character", Around(Text with { Text = new Say.Words("a\nb", "a") }) },
        { "character", Around(Text with { Text = new Say.Words("a\u202Eb", "a") }) },
        { "twice", Around(Text with { Text = new Say.Known(Data.Notice, [new("a", "b"), new("a", "c")]) }) },
        { "Fact", new Choose(new Case(Given.Many & !Given.Many)) },
        { "Each", new Each(Around()) },
        { "card", Around(Press) },
        { "Ink", Card(Press with { Hover = Press.Hover with { Ink = new Tone.Accent() } }) },
        { "Ink", Card(Press with { Pressed = Press.Pressed with { Ink = new Tone.Accent() } }) },
        { "justify", Around() with { Style = new() { JustifyContent = UiJustify.SpaceEvenly } } },
        { "Glyph", Around(new Picture((Glyph)9, 1, Ink)) },
    };

    [Theory]
    [MemberData(nameof(RefusedParts), DisableDiscoveryEnumeration = true)]
    public void WhatRustCannotShowOrTrustIsRefused(string why, Part prompt)
    {
        var refused = Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Prompt = prompt }));
        Assert.StartsWith("Prompt: ", refused.Message);
        Assert.Contains(why, refused.Message, StringComparison.Ordinal);
    }

    [Fact]
    public void AGrantIsNotRepeatedInAGrant() =>
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Active = new Each(Around(new Each(Around()))) }));

    public static TheoryData<UiAnimation.Timed> RefusedMotions =>
    [
        new UiAnimation.Timed(TimeSpan.FromMilliseconds(201), Timed.Curve),
        new UiAnimation.Timed(TimeSpan.Zero, Timed.Curve),
        new UiAnimation.Timed(TimeSpan.FromMilliseconds(1.5), Timed.Curve),
        new UiAnimation.Timed(Timed.Duration, null),
        new UiAnimation.Timed(Timed.Duration, new Curve.Spring(1, 1, 1)),
        new UiAnimation.Timed(Timed.Duration, new Curve.Bezier(0.2, -0.1, 0, 1)),
        new UiAnimation.Timed(Timed.Duration, new Curve.Bezier(0.2, 0, 0, 1.1)),
        new UiAnimation.Timed(Timed.Duration, new Curve.Bezier(double.NaN, 0, 0, 1)),
    ];

    [Theory]
    [MemberData(nameof(RefusedMotions), DisableDiscoveryEnumeration = true)]
    public void AMotionThatIsLongOrOvershootsIsRefused(UiAnimation.Timed timed)
    {
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Motion = new(Timed, Timed, Timed, timed) }));
    }

    [Fact]
    public void TheMeasuresOfThePanelAreChecked()
    {
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { MinWidth = 541 }));
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { NamedBadgeWidth = 299 }));
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Gap = -1 }));
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Accents = new(new(1), new(0xFF), new(0xFF)) }));
        Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Types = Define().Types with { Body = new(0, 400) } }));
    }

    public static TheoryData<string, CursorDefinition> RefusedCursors => new()
    {
        { "strokes", Arrow with { Strokes = [] } },
        { "strokes", Arrow with { Strokes = [.. Enumerable.Repeat(Line, 65)] } },
        { "place", Arrow with { Strokes = [Line with { From = new(double.NaN, 0) }] } },
        { "place", Arrow with { Strokes = [Line with { To = new(0, -1) }] } },
        { "place", Arrow with { Strokes = [Line with { To = new(64.5, 0) }] } },
        { "length", Arrow with { Strokes = [Line with { To = Line.From }] } },
        { "size", Arrow with { Strokes = [Line with { Width = 0 }] } },
        { "size", Arrow with { Strokes = [Line with { Width = double.PositiveInfinity }] } },
        { "size", Arrow with { Strokes = [Line with { Width = 65 }] } },
        { "color", Arrow with { Strokes = [Line with { Ink = new CursorInk.Fixed(new(1.1f, 0, 0)) }] } },
        { "color", Arrow with { Strokes = [Line with { Ink = new CursorInk.Fixed(new(0, float.NaN, 0)) }] } },
        { "color", Arrow with { Strokes = [Line with { Ink = new CursorInk.Fixed(new(0, 0, -0.1f)) }] } },
        { "place", Arrow with { Badge = Arrow.Badge with { At = new(0, double.NaN) } } },
        { "place", Arrow with { Badge = Arrow.Badge with { Padding = new(-1, 4) } } },
        { "size", Arrow with { Badge = Arrow.Badge with { Dot = 0 } } },
        { "size", Arrow with { Badge = Arrow.Badge with { Dot = 5 } } },
        { "size", Arrow with { Badge = Arrow.Badge with { Border = -1 } } },
        { "corner", Arrow with { Badge = Arrow.Badge with { CornerRadius = 7.6 } } },
        { "border", Arrow with { Badge = Arrow.Badge with { Border = 7.6 } } },
        { "size", Arrow with { Name = Arrow.Name with { Margin = -1 } } },
        { "size", Arrow with { Name = Arrow.Name with { Gap = double.NaN } } },
        { "size", Arrow with { Name = Arrow.Name with { End = 65 } } },
        { "size", Arrow with { Name = Arrow.Name with { Most = 257 } } },
        { "corner", Arrow with { Name = Arrow.Name with { CornerRadius = 9.6 } } },
        { "Type", Arrow with { Name = Arrow.Name with { Type = (Type)9 } } },
        { "bands", Arrow with { Ring = Arrow.Ring with { Bands = [] } } },
        { "bands", Arrow with { Ring = Arrow.Ring with { Bands = [.. Enumerable.Repeat(new RingBand(11, 4, Dark), 9)] } } },
        { "size", Arrow with { Ring = Arrow.Ring with { Bands = [new(65, 4, Dark)] } } },
        { "wider", Arrow with { Ring = Arrow.Ring with { Bands = [new(3, 4, Dark)] } } },
        { "motion", Arrow with { Ring = Arrow.Ring with { Release = new(TimeSpan.FromMilliseconds(201), Timed.Curve) } } },
        { "motion", Arrow with { Ring = Arrow.Ring with { Release = new(Timed.Duration, new Curve.Bezier(0.2, 0, 0, 1.1)) } } },
    };

    [Theory]
    [MemberData(nameof(RefusedCursors), DisableDiscoveryEnumeration = true)]
    public void ACursorThatCannotBeDrawnIsRefused(string why, CursorDefinition cursor)
    {
        var refused = Assert.Throws<PanelRefused>(() => PanelWriter.Write(Define() with { Cursor = cursor }));
        Assert.StartsWith("Cursor: ", refused.Message);
        Assert.Contains(why, refused.Message, StringComparison.Ordinal);
    }

    [Fact]
    public void ThePointerAndTheFrameAreChecked()
    {
        PanelDefinition[] refused =
        [
            Define() with { Pointer = [] },
            Define() with { Pointer = [.. Enumerable.Repeat(new PointerDisc(5, new(1, 1, 1)), 9)] },
            Define() with { Pointer = [new(0, new(1, 1, 1))] },
            Define() with { Pointer = [new(double.NaN, new(1, 1, 1))] },
            Define() with { Pointer = [new(5, new(1, 2, 1))] },
            Define() with { FrameWidth = 0 },
            Define() with { FrameWidth = 17 },
            Define() with { FrameWidth = double.NaN },
        ];
        Assert.All(refused, panel => Assert.Throws<PanelRefused>(() => PanelWriter.Write(panel)));
    }
}
