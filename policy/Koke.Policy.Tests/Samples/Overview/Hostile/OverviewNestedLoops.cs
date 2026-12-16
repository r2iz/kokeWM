// SPDX-License-Identifier: GPL-3.0-or-later
// P0-1's hostile shape (J-5444) as an overview frame program: three nested constant loops of
// 4,000, no IR; the translator's budget refuses it with a KOKE7014 first.
using Koke.Policy.Sdk.Overview;

namespace Hostile;

public struct Out
{
    public Homography Tile;
}

public sealed class OverviewNestedLoops : OverviewFrame<Out>
{
    protected override void Frame(ref Out o, in OverviewFrameInput i)
    {
        for (int a = 0; a < 4000; a++)
            for (int b = 0; b < 4000; b++)
                for (int c = 0; c < 4000; c++) { int t = a + b + c; }
    }
}
