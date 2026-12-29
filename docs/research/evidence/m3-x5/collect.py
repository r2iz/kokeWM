#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Copies the X5 runs' artifacts into logs/ of this directory, without user data.

    collect.py ARTIFACTS

ARTIFACTS is target/e2e-artifacts of the worktree that ran the e2e tests of
crates/kokewm/tests/e2e/xdp_gnome.rs. Each test's records are copied as they are (they hold
no machine path: x5.py writes them sanitized); the bus's log keeps only the lines of the
portal stack and the bus that say something (warnings, activations, what xdp-gnome
provides), with the machine's paths, the user's name, times and process ids replaced. The
introspection XML of mutter (private/) and the raw bus records (*.jsonl) are not copied.
"""

import os
import pathlib
import pwd
import re
import shutil
import sys

HERE = pathlib.Path(__file__).resolve().parent
RECORDS = ("-app.txt", "-calls.txt", "-portal.txt", "-faces.json",
           "env-check.json", "permission-store-files.txt")
KEEP = re.compile(r"WARNING|CRITICAL|Gdk-Message|Activat|activated|providing|"
                  r"Lost connection|missbehave|Failed|portal configuration file|Using .*portal")
TESTS = {"fixture_xdp_gnome_contract": "contract", "fixture_x5_fake_mutter_variants": "variants",
         "fixture_x5_restart": "restart", "fixture_x5_real_mutter": "mutter",
         "fixture_x5_standard_services": "standard", "fixture_xdp_gnome_virtual": "virtual",
         "fixture_x5_real_mutter_virtual": "mutter-virtual"}


def clean(text, roots):
    user = pwd.getpwuid(os.getuid())
    for root in roots:
        text = text.replace(root, "<sandbox>")
    text = re.sub(r"/[^ '\"]*/target/e2e-rt/[0-9]+-[0-9]+", "<sandbox>", text)
    text = re.sub(r"/[^ '\"]*/docs/research/evidence/m3-x5", "<x5>", text)
    text = re.sub(re.escape(user.pw_dir) + r"/[^ '\"]*?/target/", "<repo>/target/", text)
    text = text.replace(user.pw_dir, "<home>")
    text = re.sub(r"\b%s\b" % re.escape(user.pw_name), "<user>", text)
    text = re.sub(r"\b(pid|uid)=\d+", r"\1=<n>", text)
    text = re.sub(r"(:|\[)\d{3,}([\]):])", r"\1<pid>\2", text)
    text = re.sub(r"\b\d\d:\d\d:\d\d\.\d{3}\b", "<time>", text)
    return text


def main():
    artifacts = pathlib.Path(sys.argv[1])
    for test, name in TESTS.items():
        src = artifacts / test
        if not src.is_dir():
            print("collect: no %s" % src, file=sys.stderr)
            continue
        dst = HERE / "logs" / name
        if dst.exists():
            shutil.rmtree(dst)
        dst.mkdir(parents=True)
        for f in sorted(src.iterdir()):
            if f.is_file() and f.name.endswith(RECORDS):
                dst.joinpath(f.name).write_text(clean(f.read_text(), []))
        for log in ("dbus.log", "mutter.log", "scenario.err"):
            if (src / log).exists():
                kept = [line for line in (src / log).read_text(errors="replace").splitlines()
                        if KEEP.search(line) and "Monitoring" not in line]
                if kept:
                    dst.joinpath(log.replace(".err", ".log")).write_text(
                        clean("\n".join(kept) + "\n", []))
        shots = src / "shots"
        if shots.is_dir():
            (dst / "shots").mkdir()
            for png in sorted(shots.glob("*.png")):
                shutil.copy(png, dst / "shots" / png.name)


if __name__ == "__main__":
    main()
