#!/usr/bin/env python3
"""End-to-end usability test for OpenHero's Flash HUD over the control socket.

Checks:
1. Clean startup (no stray party frames, no Inventory open by default).
2. Opening each major window at normal scale.
3. Dragging each window by its title bar and verifying it moves.
4. Closing each window by clicking its X button and verifying it disappears.
5. Re-opening and closing via toggle.
"""

import json
import os
import socket
import sys
import time

SOCK = os.environ.get("OPENHERO_CONTROL_SOCKET", "/tmp/openhero.sock")


def send(payload: dict) -> dict:
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
        s.settimeout(20.0)
        s.connect(SOCK)
        s.sendall((json.dumps(payload) + "\n").encode("utf-8"))
        buf = bytearray()
        while True:
            chunk = s.recv(65536)
            if not chunk:
                break
            buf.extend(chunk)
            if b"\n" in chunk:
                break
    return json.loads(bytes(buf).splitlines()[0].decode("utf-8"))


def inspect(filt: str | None = None) -> list[dict]:
    p = {"cmd": "ui_inspect"}
    if filt:
        p["filter"] = filt
    return send(p).get("elements", [])


def main() -> int:
    for _ in range(30):
        try:
            st = send({"cmd": "ui_state"})
            if st.get("ok") and st.get("flash_hud", {}).get("shown"):
                break
        except Exception:
            pass
        time.sleep(0.5)
    time.sleep(1.5)

    failures = 0

    print("=== 1. STARTUP CHECK ===")
    els = inspect()
    party_vis = [e["path"] for e in els if "PartyMember" in e["path"] or "PartyTarget" in e["path"]]
    inv_vis = [e["path"] for e in els if "bwaui_layout_inventory" in e["path"]]
    print(f"  Party frames visible: {len(party_vis)} {'PASS' if not party_vis else 'FAIL'}")
    print(f"  Inventory open at startup: {len(inv_vis)} {'PASS' if not inv_vis else 'FAIL'}")
    if party_vis or inv_vis:
        failures += 1

    def test_panel(
        name: str,
        panel_key: str,
        win_filter: str,
        content_filter: str,
        drag_substr: str,
        close_substr: str,
        wait_s: float = 1.2,
    ) -> None:
        nonlocal failures
        print(f"\n=== {name} ===")
        send({"cmd": "ui_panel", "panel": panel_key, "open": True})
        time.sleep(wait_s)
        els = inspect(win_filter)
        content = inspect(content_filter) if content_filter else els
        if not content:
            print(f"  OPEN: FAIL (content_filter={content_filter!r} returned 0)")
            failures += 1
            send({"cmd": "ui_panel", "panel": panel_key, "open": False})
            time.sleep(0.3)
            return

        win_prefix = content[0]["path"].split(".")[0]
        win_els = [e for e in els if e["path"] == win_prefix or e["path"].startswith(win_prefix + ".")]
        win_el = next((e for e in win_els if e["path"] == win_prefix), win_els[0])
        drag_el = next((e for e in win_els if drag_substr in e["path"] and e["width"] > 50), None)
        print(
            f"  OPEN: PASS ({win_el['path']} at ({win_el['x']:.0f},{win_el['y']:.0f}) "
            f"{win_el['width']:.0f}x{win_el['height']:.0f}, {len(content)} elements)"
        )

        # Drag test
        if drag_el:
            dx_from = min(drag_el["x"] + drag_el["width"] * 0.65, 2000.0)
            dy_from = drag_el["y"] + drag_el["height"] * 0.4
            x0, y0 = win_el["x"], win_el["y"]
            send({"cmd": "ui_drag", "from_x": dx_from, "from_y": dy_from, "dx": 160.0, "dy": 90.0, "steps": 10})
            time.sleep(0.4)
            els_after = inspect(win_prefix)
            win_after = next((e for e in els_after if e["path"] == win_prefix), None)
            if win_after:
                ddx, ddy = win_after["x"] - x0, win_after["y"] - y0
                ok = abs(ddx) > 20 or abs(ddy) > 20
                print(f"  DRAG ({dx_from:.0f},{dy_from:.0f} +160,+90): delta=({ddx:.0f},{ddy:.0f}) {'PASS' if ok else 'FAIL'}")
                if not ok:
                    failures += 1
            else:
                print("  DRAG: FAIL (window disappeared)")
                failures += 1
        else:
            print(f"  DRAG: FAIL (no drag bar matching {drag_substr!r})")
            failures += 1

        # Close via X button
        els_now = inspect(win_prefix)
        close_el = next((e for e in els_now if close_substr in e["path"] and e["clickable"]), None)
        if close_el:
            cx, cy = close_el["center"]
            send({"cmd": "ui_click", "x": cx, "y": cy})
            time.sleep(0.6)
            rem = inspect(content_filter) if content_filter else inspect(win_prefix)
            ok = len(rem) == 0
            print(f"  CLOSE X ({cx:.0f},{cy:.0f}): remaining={len(rem)} {'PASS' if ok else 'FAIL'}")
            if not ok:
                failures += 1
                send({"cmd": "ui_panel", "panel": panel_key, "open": False})
                time.sleep(0.4)
        else:
            print(f"  CLOSE X: FAIL (no clickable button matching {close_substr!r})")
            failures += 1
            send({"cmd": "ui_panel", "panel": panel_key, "open": False})
            time.sleep(0.4)

    test_panel("Character Sheet", "character", "panelwindow", "bwaui_layout_charactersheet", ".content.hit", "btnClose")
    test_panel("Inventory", "inventory", "panelsmallwindow", "bwaui_layout_inventory", ".content.hit", "btnClose")
    test_panel("Abilities", "abilities", "panelsmallwindow", "bwaui_panel_abilitylist", ".content.hit", "btnClose")
    test_panel("Mission Log", "missions", "panelwindow", "bwaui_layout_log", ".content.hit", "btnClose")

    # World Map open + toggle close check
    print("\n=== World Map ===")
    send({"cmd": "ui_panel", "panel": "map", "open": True})
    time.sleep(1.0)
    wm = inspect("WorldMap.WorldMap")
    print(f"  OPEN: {'PASS' if wm else 'FAIL'} ({len(wm)} elements)")
    if not wm:
        failures += 1
    send({"cmd": "ui_panel", "panel": "map", "open": False})
    time.sleep(0.6)
    wm_after = inspect("WorldMap.WorldMap")
    print(f"  CLOSE TOGGLE: remaining={len(wm_after)} {'PASS' if not wm_after else 'FAIL'}")
    if wm_after:
        failures += 1

    print(f"\n=== SUMMARY: {failures} failure(s) ===")
    return 0 if failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
