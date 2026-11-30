#!/usr/bin/env python3
"""Verify explicit Outbreak QA Continue, Dongyuan barter and a cold 14/15 finish on the CI AVD."""
import argparse
import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import time

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("wave5", HERE / "emulator-wave5-smoke.py")
device = importlib.util.module_from_spec(spec)
spec.loader.exec_module(device)
audio = device.audio
LEGACY = HERE.parent / "game/tests/fixtures/wave6-android-save.json"
OLD_SHA = "e0efe0a077b02a5976dc1e8fed976fffcdaba6b81db8312365941862e52c1357"
OUTBREAK = HERE.parent / "game/tests/fixtures/outbreak-qa-save-v2.json"
PROVENANCE = HERE.parent / "game/tests/fixtures/outbreak-qa-save-v2.provenance.json"
FINAL = 100044
# Checked against the baked fifth Shuangyuan post by the native cold-resume test.
FINAL_POST = (-995.8, 2537.2)
END = r"DTUI flow=GameOver\(Reclaimed\)"


def encode(value):
    return (json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False) + "\n").encode()


def display_override(kind, pattern):
    match = re.search(pattern, audio.adb("shell", "wm", kind))
    return match.group(1) if match else "reset"


def resume(out, tag):
    device.launch_continue(out, tag, verify_portrait=True)
    audio.wait_log(r"DTUI flow=Playing viewport=390x844", 1, 20)


def run(out):
    device.require_emulator()
    out.mkdir(parents=True, exist_ok=True)
    original = audio.raw_private(audio.SAVE)
    audio.assert_save_identity(json.loads(original))
    old = LEGACY.read_bytes()
    assert hashlib.sha256(old).hexdigest() == OLD_SHA
    fixture = OUTBREAK.read_bytes()
    provenance = json.loads(PROVENANCE.read_bytes())
    assert provenance['source_sha256'] == OLD_SHA
    assert hashlib.sha256(fixture).hexdigest() == provenance['fixture_sha256']
    audio.assert_save_identity(json.loads(fixture))
    # Explicit scenario setup, never a production migration of the Wave 1 file.
    (out / 'outbreak-qa-provenance.json').write_bytes(PROVENANCE.read_bytes())
    size = display_override("size", r"Override size:\s*(\d+x\d+)")
    density = display_override("density", r"Override density:\s*(\d+)")
    rotation = audio.adb("shell", "settings", "get", "system", "accelerometer_rotation")
    user_rotation = audio.adb("shell", "settings", "get", "system", "user_rotation")
    try:
        audio.adb("shell", "wm", "size", "390x844")
        audio.adb("shell", "wm", "density", "160")
        audio.adb("shell", "settings", "put", "system", "accelerometer_rotation", "1")
        device.rotate(False)
        device.install_exact(fixture, out, "outbreak-qa")
        resume(out, "outbreak-qa")
        prior = json.loads(fixture)
        resumed, _ = device.checkpoint(out, "outbreak-qa-resumed", lambda s:
            s["campaign"]["game_min"] > prior["campaign"]["game_min"])
        assert resumed["role_id"] == prior["role_id"]
        assert set(prior["world"]["dead"]) <= set(resumed["world"]["dead"])
        assert set(prior["map"]["revealed"]) <= set(resumed["map"]["revealed"])

        market = copy.deepcopy(resumed)
        market["player"]["position"] = [-40, 0, 610]
        market["inventory"] = {"items": [["cig", 40]], "equipped": ""}
        device.install_exact(encode(market), out, "market-setup")
        resume(out, "market")
        audio.screenshot(out, "dongyuan-street", device.PORTRAIT)
        device.tap_panel("Interact", "None")
        device.panel("Some(Trade)")
        device.tap_panel('Buy("rice")', "Some(Trade)")
        device.tap_panel("Close", "Some(Trade)")
        bought, _ = device.checkpoint(out, "dongyuan-purchase", lambda s:
            dict(s["inventory"]["items"]).get("rice", 0) == 1)
        assert dict(bought["inventory"]["items"])["cig"] < 40

        # Set up prior encounters, leaving the final defender alive. The game
        # computes the fourteen districts and writes the checkpoint itself.
        setup = copy.deepcopy(bought)
        setup["world"]["dead"] = list(range(64)) + list(range(100000, FINAL))
        setup["player"].update(position=[FINAL_POST[0]-1.3, 0, FINAL_POST[1]], hp=100, bleed=False, stun=0)
        setup["inventory"] = {"items": [["t65k2", 1], ["a556n", 80], ["vest", 1]], "equipped": "t65k2"}
        device.install_exact(encode(setup), out, "prior-encounters")
        resume(out, "last-neighbourhood")
        fourteen, saved = device.checkpoint(out, "fourteen", lambda s: len(s["campaign"]["reclaimed"]) == 14)
        assert "雙園" not in fourteen["campaign"]["reclaimed"]
        assert FINAL not in fourteen["world"]["dead"]
        assert "ending_all_clear" not in fourteen["campaign"]["fired"]
        # Stop the process and continue the exact app-written slot; no fixture
        # replacement or file editing between this checkpoint and victory.
        audio.adb("shell", "am", "force-stop", audio.PKG)
        assert audio.raw_private(audio.SAVE) == saved
        resume(out, "fourteen-cold")
        pad = device.wait_json("DTPAD layout=", lambda v: not v["driving"] and tuple(v["viewport"]) == device.PORTRAIT)
        deadline = time.monotonic() + 50
        while time.monotonic() < deadline and not re.search(END, audio.logs()):
            device.hold(pad["act"], 600)
        audio.wait_log(END, 1, 15)
        final = json.loads(audio.raw_private(audio.SAVE))
        assert len(set(final["campaign"]["reclaimed"])) == 15 and "雙園" in final["campaign"]["reclaimed"]
        assert final["world"]["dead"].count(FINAL) == final["campaign"]["fired"].count("ending_all_clear") == 1
        assert final["player"]["kills"] > fourteen["player"]["kills"]
        assert audio.count(END) == 1
        (out / "victory-save.json").write_bytes(audio.raw_private(audio.SAVE))
        (out / "reclaimed.png").write_bytes(audio.adb("exec-out", "screencap", "-p", binary=True))
        (out / "result.json").write_bytes(encode({"mechanical_reference_sha256": OLD_SHA, "outbreak_qa_sha256": provenance["fixture_sha256"], "scope": "Controlled Outbreak scenario; no Wave 1 production migration", "checkpoint_sha256": hashlib.sha256(saved).hexdigest(),
            "before": len(fourteen["campaign"]["reclaimed"]), "after": len(final["campaign"]["reclaimed"]),
            "final_district": "雙園", "ending": "Reclaimed"}))
    finally:
        (out / "last-logcat.txt").write_text(audio.logs(), encoding="utf8")
        (out / "last-screen.png").write_bytes(audio.adb("exec-out", "screencap", "-p", binary=True))
        device.install_exact(original, out, "restored-baseline")
        audio.adb("shell", "wm", "size", size)
        audio.adb("shell", "wm", "density", density)
        for key, value in [("accelerometer_rotation", rotation), ("user_rotation", user_rotation)]:
            if value in ("", "null"):
                audio.adb("shell", "settings", "delete", "system", key)
            else:
                audio.adb("shell", "settings", "put", "system", key, value)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    run(parser.parse_args().out)
