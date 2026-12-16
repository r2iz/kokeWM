// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's hostile shape (J-5444) as an overview frame program: 64 x 1,024 iterations, each with a
// local and a run-time if on the input, whose joins grow with what is live; the budget refuses it
// with a KOKE7014 first.
using Koke.Policy.Sdk.Overview;

namespace Hostile;

public struct Out
{
    public Homography Tile;
}

public sealed class OverviewForkQuadratic : OverviewFrame<Out>
{
    protected override void Frame(ref Out o, in OverviewFrameInput i)
    {
        for (int a = 0; a < 64; a++)
        {
            for (int b = 0; b < 1024; b++)
            {
                double t = o.Tile.M11 + a * b;
                if (i.Open > b) o.Tile.M11 = t; else o.Tile.M12 = t;
            }
        }
    }
}
