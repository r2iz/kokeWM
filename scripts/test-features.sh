# SPDX-License-Identifier: GPL-3.0-or-later
# The test-support features: the only definition, sourced by check.sh and check-gpu.sh.
# shellcheck shell=bash

# Every test feature: koke-color's metrics, GPU test binaries and in-crate gpu_tests
# modules, the e2e binary, the WSI test client (kokewm-core's example on libwayland:
# check.sh's lint pass of these features is the only build of it besides check-gpu.sh's own),
# and S11's shell test client (kokewm-core's example `shell_client`).
TEST_FEATURES=koke-color/testing,koke-gpu/gpu-tests,koke-render/gpu-tests,kokewm-core/gpu-tests,kokewm-core/wsi-client,kokewm-core/shell-client,kokewm/e2e
# The GPU tests only (the gpu-tests features of TEST_FEATURES).
# shellcheck disable=SC2034 # read by the scripts that source this file
GPU_TEST_FEATURES=$(tr ',' '\n' <<<"$TEST_FEATURES" | grep '/gpu-tests$' | paste -sd, -)
