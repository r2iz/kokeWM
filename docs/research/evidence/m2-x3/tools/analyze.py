#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Spike X3: summarizes the client-side WAYLAND_DEBUG traces of one scenario (fcitx5's and
# foot's) into the numbers the M2 plan asks for.
#   analyze.py OUT_DIR SCENARIO
import collections, re, sys

out, name = sys.argv[1], sys.argv[2]
LINE = re.compile(r"^\[(?P<t>[0-9:.]+)\] \{[^}]*\} (?P<dir> -> )?(?P<obj>[a-z0-9_]+)#(?P<id>\d+)\.(?P<msg>[a-z_]+)\((?P<args>.*)\)$")


def events(path):
    for raw in open(path, errors="replace"):
        m = LINE.match(raw.rstrip("\n"))
        if m:
            yield m["t"], bool(m["dir"]), m["obj"], m["msg"], m["args"]


def nums(args):
    return [int(x) for x in re.findall(r"-?\d+", args)]


def fcitx(path):
    c = collections.Counter()
    vk_keymaps, grab_keymaps, repeat, created, commits = [], [], [], [], collections.Counter()
    vk_down = collections.Counter()
    vk_unmatched, vk_pairs, vk_matched = 0, 0, 0
    last_vk = None
    for t, req, obj, msg, args in events(path):
        key = f"{'->' if req else '<-'} {obj}.{msg}"
        c[key] += 1
        if req and obj == "wl_display" and msg == "get_registry":
            c["connections (get_registry on wl_display#1)"] += 1
        if req and msg == "create_virtual_keyboard":
            created.append(t)
        if req and obj == "zwp_virtual_keyboard_v1" and msg == "keymap":
            vk_keymaps.append(nums(args)[-1])
        if not req and obj == "zwp_input_method_keyboard_grab_v2" and msg == "keymap":
            grab_keymaps.append(nums(args)[-1])
        if not req and obj == "zwp_input_method_keyboard_grab_v2" and msg == "repeat_info":
            repeat.append(tuple(nums(args)))
        if req and obj == "zwp_input_method_v2" and msg == "commit_string":
            commits[args] += 1
        if req and obj == "zwp_virtual_keyboard_v1" and msg == "key":
            time, code, state = nums(args)
            if state == 1:
                if last_vk == (time, code, 0):
                    vk_pairs += 1
                vk_down[code] += 1
            elif vk_down[code] > 0:
                vk_down[code] -= 1
                vk_matched += 1
            else:
                vk_unmatched += 1
            last_vk = (time, code, state)
        if req and obj == "zwp_virtual_keyboard_v1" and msg == "destroy":
            vk_down.clear()
    return c, vk_keymaps, grab_keymaps, repeat, created, commits, vk_unmatched, vk_pairs, vk_matched


def client(path):
    c = collections.Counter()
    down = collections.Counter()
    unmatched, keymaps, repeat, commits = 0, [], [], collections.Counter()
    enters = []
    for t, req, obj, msg, args in events(path):
        if req or not (obj.startswith("wl_keyboard") or obj.startswith("zwp_text_input_v3")):
            if req and obj == "zwp_text_input_v3":
                c[f"-> text_input.{msg}"] += 1
            continue
        c[f"<- {obj}.{msg}"] += 1
        if obj == "wl_keyboard" and msg == "keymap":
            keymaps.append(nums(args)[-1])
        if obj == "wl_keyboard" and msg == "repeat_info":
            repeat.append(tuple(nums(args)))
        if obj == "wl_keyboard" and msg == "enter":
            enters.append(args.split(", ")[-1])
            down.clear()
        if obj == "wl_keyboard" and msg == "leave":
            down.clear()
        if obj == "wl_keyboard" and msg == "key":
            _serial, _time, code, state = nums(args)
            if state == 1:
                down[code] += 1
            elif down[code] > 0:
                down[code] -= 1
            else:
                unmatched += 1
        if obj == "zwp_text_input_v3" and msg == "commit_string":
            commits[args] += 1
    return c, keymaps, repeat, commits, unmatched, enters


def show(title, counter, keys):
    print(f"  {title}:")
    for k in keys:
        if counter.get(k):
            print(f"    {k}: {counter[k]}")


print(f"== {name}")
(c, vk_keymaps, grab_keymaps, repeat, created, commits, vk_unmatched, vk_pairs,
 vk_matched) = fcitx(f"{out}/{name}.fcitx5.log")
print("  fcitx5:")
print(f"    Wayland connections (get_registry): {c['connections (get_registry on wl_display#1)']}")
print(f"    activate / deactivate / done: {c['<- zwp_input_method_v2.activate']} / "
      f"{c['<- zwp_input_method_v2.deactivate']} / {c['<- zwp_input_method_v2.done']}")
print(f"    grab_keyboard / grab release: {c['-> zwp_input_method_v2.grab_keyboard']} / "
      f"{c['-> zwp_input_method_keyboard_grab_v2.release']}")
print(f"    grab keymap sizes: {grab_keymaps}; repeat_info: {repeat}; "
      f"grab modifiers events: {c['<- zwp_input_method_keyboard_grab_v2.modifiers']}")
print(f"    grab key events: {c['<- zwp_input_method_keyboard_grab_v2.key']}")
print(f"    VK created: {len(created)} at {created}; VK destroyed: "
      f"{c['-> zwp_virtual_keyboard_v1.destroy']}; VK keymap uploads (sizes): {vk_keymaps}")
print(f"    VK key requests: {c['-> zwp_virtual_keyboard_v1.key']} (matched releases {vk_matched}, "
      f"releases with no VK press {vk_unmatched}, release+press repeat pairs {vk_pairs}); "
      f"VK modifiers: {c['-> zwp_virtual_keyboard_v1.modifiers']}")
print(f"    commit_string: {sum(commits.values())} {dict(commits)}")
print(f"    set_preedit_string: {c['-> zwp_input_method_v2.set_preedit_string']}; commit: "
      f"{c['-> zwp_input_method_v2.commit']}; popup surfaces: "
      f"{c['-> zwp_input_method_v2.get_input_popup_surface']} (text_input_rectangle "
      f"{c['<- zwp_input_popup_surface_v2.text_input_rectangle']})")
print(f"    own wl_keyboard keymap events: {c['<- wl_keyboard.keymap']}")
fc, keymaps, frepeat, fcommits, unmatched, enters = client(f"{out}/{name}.foot.log")
print("  foot:")
print(f"    wl_keyboard keymap events: {len(keymaps)} {keymaps}; repeat_info: {frepeat}")
print(f"    enter: {enters}; leave: {fc['<- wl_keyboard.leave']}")
print(f"    key events: {fc['<- wl_keyboard.key']} (releases with no press since enter: {unmatched}); "
      f"modifiers: {fc['<- wl_keyboard.modifiers']}")
print(f"    text_input enter / leave: {fc['<- zwp_text_input_v3.enter']} / "
      f"{fc['<- zwp_text_input_v3.leave']}; enable / disable: {fc['-> text_input.enable']} / "
      f"{fc['-> text_input.disable']}; commit_string: {sum(fcommits.values())}; preedit: "
      f"{fc['<- zwp_text_input_v3.preedit_string']}")
