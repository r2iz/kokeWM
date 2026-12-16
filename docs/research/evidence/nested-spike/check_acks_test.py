#!/usr/bin/env python3
# Tests for check_acks.py (run: python3 check_acks_test.py).
import unittest

from check_acks import check

HEAD = [
    "configure serial=3 size=0x0 states=[] -> target 1280x800 (resize)",
    "commit seq=1 t_ms=3 frame=0 slot=1 buffer=1280x800 dst=1280x800 scale=120 ack=Some(3) timeline=1",
]


def run(lines):
    return check(HEAD + lines + ["SUMMARY commits=1"])


class CheckAcks(unittest.TestCase):
    def test_resize_acked_by_matching_buffer_passes(self):
        r = run([
            "configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)",
            "commit seq=2 dst=1920x1080 ack=Some(4) timeline=2",
        ])
        self.assertEqual(r.failures, [])
        self.assertEqual(r.buffer_acks, 2)

    def test_ack_on_buffer_of_another_size_fails(self):
        r = run([
            "configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)",
            "commit seq=2 dst=1280x800 ack=Some(4) timeline=2",
        ])
        self.assertTrue(any("target 1920x1080" in f for f in r.failures), r.failures)

    def test_ack_of_older_matching_serial_fails(self):
        r = run([
            "configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)",
            "configure serial=5 size=1920x1080 states=[] -> target 1920x1080 (state-only)",
            "commit seq=2 dst=1920x1080 ack=Some(4) timeline=2",
            "bufferless commit ack=5",
        ])
        self.assertTrue(any("newer matching serial 5" in f for f in r.failures), r.failures)

    def test_ack_of_unknown_serial_fails(self):
        r = run(["commit seq=2 dst=1280x800 ack=Some(9) timeline=2"])
        self.assertTrue(any("not pending" in f for f in r.failures), r.failures)

    def test_missed_ack_on_matching_buffer_fails(self):
        r = run([
            "configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)",
            "commit seq=2 dst=1920x1080 ack=None timeline=2",
            "commit seq=3 dst=1920x1080 ack=Some(4) timeline=3",
        ])
        self.assertTrue(any("missed ack" in f for f in r.failures), r.failures)

    def test_bufferless_ack_must_match_current_surface(self):
        ok = run([
            "configure serial=4 size=1280x800 states=[\"fullscreen\"] -> target 1280x800 (state-only)",
            "bufferless commit ack=4",
        ])
        self.assertEqual(ok.failures, [])
        self.assertEqual(ok.bufferless_acks, 1)
        bad = run([
            "configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)",
            "bufferless commit ack=4",
        ])
        self.assertTrue(any("bufferless" in f for f in bad.failures), bad.failures)

    def test_serial_left_pending_at_exit_fails(self):
        r = run(["configure serial=4 size=1920x1080 states=[] -> target 1920x1080 (resize)"])
        self.assertTrue(any("still pending" in f for f in r.failures), r.failures)

    def test_missing_summary_fails(self):
        self.assertTrue(check(HEAD).failures)

    def test_stacked_ack_drops_older_unmatched_serials(self):
        r = run([
            "configure serial=4 size=1600x900 states=[] -> target 1600x900 (resize)",
            "configure serial=5 size=1280x1024 states=[] -> target 1280x1024 (resize)",
            "configure serial=6 size=1280x1024 states=[\"fullscreen\"] -> target 1280x1024 (resize)",
            "commit seq=2 dst=1280x1024 ack=Some(6) timeline=2",
        ])
        self.assertEqual(r.failures, [])
        self.assertEqual(r.stacked, [(6, 6, 3)])  # (line, serial, pending)


if __name__ == "__main__":
    unittest.main()
