// SPDX-License-Identifier: GPL-3.0-or-later
namespace Koke.Policy.Tests.Overview;

/// <summary>
/// Today's Rust overview modes' numbers, written again from their code (the reference the default
/// package's declared modes are held to, O4): expo's layout and view
/// (<c>app/overview/expo.rs</c>: <c>Layout::new</c>, <c>Layout::tile</c>, <c>Layout::onto_tile</c>,
/// <c>Layout::view</c>, <c>Mapping::then</c>), the cube's prism (<c>app/overview/cube/prism.rs</c>:
/// <c>Prism::apothem</c>, <c>Prism::eye</c>, <c>Prism::placed</c>, <c>Prism::map</c>,
/// <c>Prism::faces</c>, with koke-geom's <c>Projective</c> as glam's matrices) and the switcher's
/// row (<c>app/overview/switcher.rs</c>: <c>Row::place</c>). Plain matrices, not the declared
/// programs' closed forms, so that the two are written apart.
/// </summary>
static class TodaysOverview
{
    /// <summary>A uniform scale and a move (expo.rs' <c>Mapping</c>): p · Scale + (X, Y).</summary>
    public readonly record struct Mapping(double Scale, double X, double Y)
    {
        public Mapping Then(Mapping next) => new(Scale * next.Scale, X * next.Scale + next.X, Y * next.Scale + next.Y);
    }

    /// <summary>expo.rs' <c>Layout</c> on an output's logical area at (0, 0).</summary>
    public sealed record ExpoLayout(double Width, double Height, int Columns, int Rows, double Shrink, double Left, double Top)
    {
        public const double Offset = 10;

        public static ExpoLayout Of(double width, double height, int columns, int rows)
        {
            double c = columns, r = rows;
            double across = (width - Offset * (c + 1.0)) / (c * width);
            double down = (height - Offset * (r + 1.0)) / (r * height);
            double shrink = Math.Min(across, down);
            var tile = (W: width * shrink, H: height * shrink);
            var grid = (W: c * tile.W + (c - 1.0) * Offset, H: r * tile.H + (r - 1.0) * Offset);
            return new(width, height, columns, rows, shrink, (width - grid.W) / 2.0, (height - grid.H) / 2.0);
        }

        public (double X, double Y, double W, double H) Tile(int column, int row)
        {
            double w = Width * Shrink, h = Height * Shrink;
            return (Left + column * (w + Offset), Top + row * (h + Offset), w, h);
        }

        public (double X, double Y) Middle(int column, int row)
        {
            var t = Tile(column, row);
            return (t.X + t.W / 2.0, t.Y + t.H / 2.0);
        }

        public Mapping OntoTile(int column, int row)
        {
            var t = Tile(column, row);
            return new(Shrink, t.X, t.Y);
        }

        public Mapping View(double zoom, (double X, double Y) focus)
        {
            double Lerp(double a, double b) => a + (b - a) * zoom;
            double width = Lerp(Width * Shrink, Width);
            double height = Lerp(Height * Shrink, Height);
            var middle = (X: Lerp(focus.X, Width / 2.0), Y: Lerp(focus.Y, Height / 2.0));
            double scale = Width / width;
            var corner = (X: middle.X - width / 2.0, Y: middle.Y - height / 2.0);
            return new(scale, -corner.X * scale, -corner.Y * scale);
        }

        /// <summary>The homography of the output's unit square onto the output's physical px at <paramref name="scale"/>, for the tile of the cell drawn at <paramref name="zoom"/> and <paramref name="focus"/>.</summary>
        public double[] UnitSquare(int column, int row, double zoom, (double X, double Y) focus, double scale)
        {
            var map = OntoTile(column, row).Then(View(zoom, focus));
            return [Width * map.Scale * scale, 0, map.X * scale, 0, Height * map.Scale * scale, map.Y * scale, 0, 0, 1];
        }
    }

    /// <summary>A 4×4 matrix by rows (koke-geom's <c>Projective</c>), and the products glam makes.</summary>
    public sealed class Matrix4(double[,] m)
    {
        public double this[int r, int c] => m[r, c];

        public static Matrix4 Translation(double x, double y, double z) =>
            new(new double[,] { { 1, 0, 0, x }, { 0, 1, 0, y }, { 0, 0, 1, z }, { 0, 0, 0, 1 } });

        public static Matrix4 RotationY(double a) =>
            new(new double[,] { { Math.Cos(a), 0, Math.Sin(a), 0 }, { 0, 1, 0, 0 }, { -Math.Sin(a), 0, Math.Cos(a), 0 }, { 0, 0, 0, 1 } });

        public static Matrix4 RotationX(double a) =>
            new(new double[,] { { 1, 0, 0, 0 }, { 0, Math.Cos(a), -Math.Sin(a), 0 }, { 0, Math.Sin(a), Math.Cos(a), 0 }, { 0, 0, 0, 1 } });

        public static Matrix4 Perspective(double distance) =>
            new(new double[,] { { 1, 0, 0, 0 }, { 0, 1, 0, 0 }, { 0, 0, 1, 0 }, { 0, 0, -1.0 / distance, 1 } });

        /// <summary><c>self.then(next)</c>: next · self.</summary>
        public Matrix4 Then(Matrix4 next)
        {
            var r = new double[4, 4];
            for (int i = 0; i < 4; i++)
                for (int j = 0; j < 4; j++)
                    for (int k = 0; k < 4; k++)
                        r[i, j] += next[i, k] * this[k, j];
            return new(r);
        }

        /// <summary><c>Projective::plane</c>: rows 0, 1, 3 and columns 0, 1, 3.</summary>
        public double[] Plane()
        {
            int[] pick = [0, 1, 3];
            return [.. pick.SelectMany(r => pick.Select(c => this[r, c]))];
        }
    }

    /// <summary>prism.rs' <c>Prism</c> of <paramref name="Faces"/> faces as large as an output of physical <paramref name="Width"/> × <paramref name="Height"/>.</summary>
    public sealed record Prism(int Faces, double Width, double Height)
    {
        public const double OpenBack = 1.5;
        public const double MaxTilt = Math.PI / 4.0;

        double Step => 2 * Math.PI / Faces;

        double Apothem => Faces == 2 ? 0.0 : Width / 2.0 / Math.Tan(Math.PI / Faces);

        double Eye
        {
            get
            {
                double w = Width / 2.0, h = Height / 2.0, a = Apothem;
                double reach = Math.Sqrt(a * a + w * w + h * h) - a;
                return Math.Max(h / Math.Tan(Math.PI / 4.0 / 2.0), 1.5 * reach);
            }
        }

        Matrix4 Placed(int index, double spin, double tilt, double back)
        {
            double w = Width / 2.0, h = Height / 2.0, a = Apothem;
            return Matrix4.Translation(-w, -h, a)
                .Then(Matrix4.RotationY(index * Step + spin))
                .Then(Matrix4.RotationX(tilt))
                .Then(Matrix4.Translation(0, 0, -a - Math.Max(back, 0) * h));
        }

        /// <summary><c>Prism::map</c>: face <paramref name="index"/>'s space (the output's physical one) onto the output.</summary>
        public double[] Map(int index, double spin, double tilt, double back) =>
            Placed(index, spin, tilt, back).Then(Matrix4.Perspective(Eye)).Then(Matrix4.Translation(Width / 2.0, Height / 2.0, 0)).Plane();

        /// <summary><see cref="Map"/> after the unit square's scaling onto the output (the declared node's homography).</summary>
        public double[] UnitSquare(int index, double spin, double tilt, double back)
        {
            var m = Map(index, spin, tilt, back);
            return [m[0] * Width, m[1] * Height, m[2], m[3] * Width, m[4] * Height, m[5], m[6] * Width, m[7] * Height, m[8]];
        }

        /// <summary><c>Prism::faces</c>' facing cosine and the middle's eye-space z of face <paramref name="index"/>.</summary>
        public (double Facing, double MiddleZ) Facing(int index, double spin, double tilt, double back)
        {
            var placed = Placed(index, spin, tilt, back);
            double w = Width / 2.0, h = Height / 2.0;
            double[] middle = [.. Enumerable.Range(0, 3).Select(row => placed[row, 0] * w + placed[row, 1] * h + placed[row, 3])];
            double[] normal = [.. Enumerable.Range(0, 3).Select(row => placed[row, 2])];
            double[] toEye = [-middle[0], -middle[1], Eye - middle[2]];
            double length = Math.Sqrt(toEye.Sum(v => v * v));
            return (normal.Zip(toEye).Sum(p => p.First * p.Second) / length, middle[2]);
        }

        /// <summary><c>Prism::faces</c>' brightness of a face (with <paramref name="light"/>: 0.3 edge-on, 1 square-on).</summary>
        public static double Brightness(double facing, bool light) => light ? 0.3 + (1.0 - 0.3) * Math.Min(facing, 1.0) : 1.0;

        /// <summary><c>Prism::nearest</c>: the face nearest the front at <paramref name="spin"/> and the spin that brings it there.</summary>
        public (int Face, double Spin) Nearest(double spin)
        {
            double turns = Math.Round(-spin / Step, MidpointRounding.AwayFromZero);
            return ((int)(((turns % Faces) + Faces) % Faces), -turns * Step);
        }
    }

    /// <summary>switcher.rs' <c>Row::place</c> on an output's logical area at (0, 0): window <paramref name="index"/> of logical size <paramref name="w"/> × <paramref name="h"/> with the row at <paramref name="scroll"/>, by <paramref name="scale"/> to physical px.</summary>
    public static double[] SwitcherPlace(double areaW, double areaH, int index, double w, double h, double scroll, double scale)
    {
        const double BoxW = 0.3, BoxH = 0.4, Gap = 20.0, ThumbnailScale = 1.0;
        double bw = areaW * BoxW * ThumbnailScale, bh = areaH * BoxH * ThumbnailScale;
        double fit = new[] { 1.0, bw / w, bh / h }.Where(double.IsFinite).Aggregate(double.PositiveInfinity, Math.Min);
        var middle = (X: areaW / 2.0 + (index - scroll) * (bw + Gap), Y: areaH / 2.0);
        var corner = (X: middle.X - w * fit / 2.0, Y: middle.Y - h * fit / 2.0);
        return [w * fit * scale, 0, corner.X * scale, 0, h * fit * scale, corner.Y * scale, 0, 0, 1];
    }

    /// <summary>Wayfire's circle (koke_anim's <c>Curve::wf_circle</c>, the SDK's <c>Curve.WayfireCircle</c>): the cubic Bézier (0, 0.544), (0.44, 1) at progress <paramref name="u"/>.</summary>
    public static double Circle(double u)
    {
        if (u <= 0) return 0;
        if (u >= 1) return 1;
        static double Bezier(double t, double p1, double p2) => 3 * (1 - t) * (1 - t) * t * p1 + 3 * (1 - t) * t * t * p2 + t * t * t;
        double lo = 0, hi = 1;
        for (int n = 0; n < 100; n++)
        {
            double mid = (lo + hi) / 2;
            if (Bezier(mid, 0.0, 0.44) < u) lo = mid; else hi = mid;
        }
        return Bezier((lo + hi) / 2, 0.544, 1.0);
    }
}
