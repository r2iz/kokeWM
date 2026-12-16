// SPDX-License-Identifier: GPL-3.0-or-later
#include <wayfire/util/duration.hpp>
#include <cstdio>
int main() {
    using namespace wf::animation::smoothing;
    for (int i = 0; i <= 20; i++) {
        double x = i / 20.0;
        std::printf("%.2f linear=%.17g circle=%.17g sigmoid=%.17g\n", x, linear(x), circle(x), sigmoid(x));
    }
}
