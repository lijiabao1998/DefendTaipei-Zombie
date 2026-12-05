#!/usr/bin/env python3
"""Verify the bounded Wave 2 journey from saved renderer and runtime evidence.

This checks decoded PNG pixels, laid-out production UI text, observed broadcast
messages and the actual save bytes. Text evidence is not OCR, and the controlled
clock/final-district fixtures do not demonstrate a complete combat playthrough.
The verifier intentionally works on a downloaded artifact without game sources.
"""

import argparse
import hashlib
import json
import math
from pathlib import Path
import re

from PIL import Image


WORLD_ID = "wanhua-outbreak-v1"
WORLD_REVISION = 1
SAVE_VERSION = 2
LEGACY_SHA256 = "e0efe0a077b02a5976dc1e8fed976fffcdaba6b81db8312365941862e52c1357"
LEGACY_FILE = "save/defendtaipei-zombie-v1.json"
ACTIVE_FILE = "save/defendtaipei-zombie-outbreak-v2.json"
FACTIONS = {"MutualAid", "StreetWatch", "RiverRelief", "CordonMilitia"}
KINDS = (
    ("home", (320, 640), "Title"),
    ("about", (800, 360), "Title"),
    ("briefing", (320, 640), "Title"),
    ("prologue", (390, 844), "Prologue"),
    ("prologue-wide", (800, 360), "Prologue"),
    ("prologue-small", (320, 568), "Prologue"),
    ("radio", (390, 844), "Playing"),
    ("journal", (1280, 720), "Playing"),
    ("saved-title", (320, 640), "Title"),
    ("continued", (390, 844), "Playing"),
    ("ending", (800, 360), "GameOver(Reclaimed)"),
)
LANGUAGES = (("zh", "zh-TW"), ("en", "en"))
RETIRED = (
    "解放軍", "共軍", "國軍", "自衛隊", "佔領軍", "USS Gerald",
    "JSDF", "Republic of China", "PLA ",
)
# Approved bilingual radio contract, independent of the report's own assertions.
STATIONS = {"zh-TW": "萬華互助網 AM765", "en": "Wanhua Mutual Aid AM765"}
FIRST_NOTICE = {
    "zh-TW": "封鎖武裝已占據萬華幾處路口，宣布二十時後禁止通行。這些人類武裝人員正扣留物資；避開他們的哨點，先找到避難處。",
    "en": "Cordon Militia has seized several junctions and announced a curfew after 20:00. These human armed groups are holding supplies. Avoid their checkpoints and find shelter.",
}
FIRST_RADIO = {
    "zh-TW": "封鎖武裝聲稱供應正常，但維修人員已無法進入部分變電所。請先儲水與充電，不要把物資交給來源不明的收繳隊。",
    "en": "Cordon Militia claims services are normal, but repair crews cannot reach some substations. Store water and charge your equipment. Do not surrender supplies to unidentified collection squads.",
}
ALL_CLEAR = {
    "zh-TW": "萬華互助網通報：十五個街區的封鎖哨點已清除，救援走廊重新接通。解除的是路線警報，感染危機仍未結束；請繼續照顧留在城裡的人。",
    "en": "Wanhua Mutual Aid: militia checkpoints in all fifteen districts are cleared and the relief corridor is connected again. This all-clear applies to the route, not the infection disaster. Those still in the city need your help.",
}
BUILD_SCOPE = {
    "zh-TW": "萬華被封鎖後的生存遊戲。搜刮物資、守住避難所、照顧一起住的人，一區一區接通互助路線。夜裡屍群會撞門，同伴可能被咬；封鎖線上的武裝還守著各個街區。",
    "en": "Survival in Wanhua after the cordon. Scavenge, hold your shelter, look after the people who live with you and reconnect the relief routes one area at a time. At night the infected batter the door and companions can be bitten; armed men still hold the cordon in every area.",
}
PREMISE = {
    "zh-TW": "原因未明的感染事件封鎖了萬華。照顧同伴、尋找物資，與街坊接通互助路線。",
    "en": "An unexplained outbreak has sealed off Wanhua. Care for your companions, find supplies and reconnect the neighbourhood relief routes.",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def read_json(path):
    try:
        value = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeError, json.JSONDecodeError) as error:
        raise ValueError(f"Cannot read JSON {path.name}: {error}") from error
    require(isinstance(value, dict), f"{path.name}: expected an object")
    return value


def artifact_file(root, relative):
    require(isinstance(relative, str) and relative, "Missing artifact path")
    path = (root / relative).resolve()
    require(not Path(relative).is_absolute() and path.is_relative_to(root),
            f"Artifact path escapes its root: {relative}")
    require(path.is_file(), f"Missing artifact: {relative}")
    return path


def finite_number(value):
    return type(value) in (int, float) and math.isfinite(value)


def string_list(value, label):
    require(isinstance(value, list) and all(isinstance(item, str) and item for item in value),
            f"{label}: expected nonempty string entries")
    return value


def normalized(text):
    return " ".join(text.split()).casefold()


def bounds_inside(bounds, container, tolerance):
    return all(bounds[index] >= container[index] - tolerance for index in (0, 1)) and all(
        bounds[index] <= container[index] + tolerance for index in (2, 3))


def critical_text(capture, *phrases):
    """Check allocated bounds only for required, actually presented text.

    Other inherited-visible nodes can legitimately be outside a scroll viewport
    or left over from a resized HUD. They are checked for valid metrics below,
    but cannot establish that these required messages were presented.
    """
    matches = [entry for entry in capture["text_layout"]
               if all(normalized(phrase) in normalized(entry["text"]) for phrase in phrases)]
    label = f"{capture['stage']}: required text {phrases[0]!r}"
    require(matches, f"{label} is absent")
    for entry in matches:
        width, height = entry["node_size"]
        text_width, text_height = entry["layout_size"]
        x, y = entry["center"]
        glyph_bounds = entry["glyph_bounds"]
        clip_rect = entry["clip_rect"]
        viewport_width, viewport_height = capture["size"]
        if (entry["glyphs"] > 0 and text_width > 0 and text_height > 0
                and text_width <= width + 2.0 and text_height <= height + 2.0
                and glyph_bounds[2] > glyph_bounds[0] and glyph_bounds[3] > glyph_bounds[1]
                and clip_rect[2] > clip_rect[0] and clip_rect[3] > clip_rect[1]
                and bounds_inside(glyph_bounds, clip_rect, 1.0)
                and x - width / 2 >= -2.0 and y - height / 2 >= -2.0
                and x + width / 2 <= viewport_width + 2.0
                and y + height / 2 <= viewport_height + 2.0):
            return entry
    metrics = [{key: entry[key] for key in ("node_size", "layout_size", "center", "glyphs", "glyph_bounds", "clip_rect")}
               for entry in matches]
    raise ValueError(f"{label} has no complete on-screen glyph layout: {metrics}")


def separate_text(capture, entries):
    for index, first in enumerate(entries):
        for second in entries[index + 1:]:
            overlap = [
                min(first["center"][axis] + first["node_size"][axis] / 2,
                    second["center"][axis] + second["node_size"][axis] / 2)
                - max(first["center"][axis] - first["node_size"][axis] / 2,
                      second["center"][axis] - second["node_size"][axis] / 2)
                for axis in (0, 1)
            ]
            require(not all(amount > 2.0 for amount in overlap),
                    f"{capture['stage']}: critical prologue text overlaps another required message: "
                    f"{first['text'][:48]!r} and {second['text'][:48]!r}")


def check_text(capture, kind, language):
    stage = capture["stage"]
    texts = string_list(capture.get("visible_text"), f"{stage} visible_text")
    require(texts, f"{stage}: no production UI text")
    layouts = capture.get("text_layout")
    require(isinstance(layouts, list) and layouts, f"{stage}: missing text layout evidence")
    for entry in layouts:
        require(isinstance(entry, dict) and isinstance(entry.get("text"), str),
                f"{stage}: malformed text layout")
        for key in ("node_size", "layout_size", "center"):
            values = entry.get(key)
            require(isinstance(values, list) and len(values) == 2
                    and all(finite_number(value) for value in values),
                    f"{stage}: invalid {key}")
            if key != "center":
                require(all(value >= 0 for value in values), f"{stage}: negative {key}")
        require(type(entry.get("glyphs")) is int and entry["glyphs"] >= 0,
                f"{stage}: invalid glyph count")
        for key in ("clip_rect", "glyph_bounds"):
            require(key in entry, f"{stage}: missing {key} evidence")
            values = entry[key]
            if key == "glyph_bounds" and entry["glyphs"] == 0:
                require(values is None, f"{stage}: glyph bounds without glyphs")
                continue
            require(isinstance(values, list) and len(values) == 4
                    and all(finite_number(value) for value in values)
                    and values[0] <= values[2] and values[1] <= values[3],
                    f"{stage}: invalid {key}")
        clip_rect = entry["clip_rect"]
        # An offscreen ancestor can yield an empty intersection represented by
        # a zero-area rectangle at that ancestor. It cannot prove visible ink.
        if clip_rect[2] > clip_rect[0] and clip_rect[3] > clip_rect[1]:
            require(bounds_inside(clip_rect, [0, 0, *capture["size"]], 1.0),
                    f"{stage}: clip rectangle is outside the viewport")
    require([entry["text"] for entry in layouts] == texts,
            f"{stage}: visible text is not backed by the reported layouts")
    displayed = "\n".join(texts)
    for retired in RETIRED:
        require(retired.casefold() not in displayed.casefold(),
                f"{stage}: retired war narrative {retired!r}")
    zh = language == "zh-TW"
    if kind in ("home", "saved-title"):
        if not zh:
            require(all(text in ("繁中", "繁體中文") or not re.search(r"[\u3400-\u9fff]", text)
                        for text in texts), f"{stage}: English title retained a Chinese notice")
        critical_text(capture, "原因不明的感染" if zh else "An outbreak nobody can explain",
                      "萬華整區被封鎖" if zh else "sealed Wanhua off",
                      "守住避難所" if zh else "hold your shelter",
                      "照顧一起住的人" if zh else "look after the people")
        critical_text(capture, "第一波存檔已保留" if zh else "Wave 1 save retained")
    elif kind == "about":
        critical_text(capture, BUILD_SCOPE[language])
        critical_text(capture, "感染的原因與日期不明" if zh else "cause and date are unknown")
        critical_text(capture, "OpenStreetMap")
    elif kind == "briefing":
        critical_text(capture, "接通 15 個互助區" if zh else "reconnect 15 aid zones",
                      "一天 = 現實" if zh else "One day =")
    elif kind in ("prologue", "prologue-wide", "prologue-small"):
        emergency = critical_text(capture, "緊急廣播" if zh else "Emergency broadcast",
                                  "原因與起始日期仍未確認" if zh else "cause and starting date remain unknown",
                                  "持槍扣留物資" if zh else "seizing supplies at gunpoint")
        heading = critical_text(capture, "07:20", "鬧鐘響了" if zh else "The alarm goes off")
        introduction = critical_text(capture, "萬華，異常通報接連傳來" if zh else "Wanhua. Reports of an unexplained outbreak.")
        premise = critical_text(capture, PREMISE[language])
        skip = critical_text(capture, "跳過開場" if zh else "Skip intro")
        separate_text(capture, [heading, introduction, premise, emergency, skip])
    elif kind == "radio":
        critical_text(capture, STATIONS[language], FIRST_RADIO[language])
    elif kind == "journal":
        critical_text(capture, FIRST_RADIO[language])
        critical_text(capture, FIRST_NOTICE[language])
    elif kind == "continued":
        critical_text(capture, "封鎖中" if zh else "Cordon-held",
                      "有電" if zh else "Power", "供水" if zh else "Water on")
    elif kind == "ending":
        critical_text(capture, "救援走廊恢復" if zh else "Relief corridor restored")
        critical_text(capture, "萬華互助網" if zh else "Wanhua Mutual Aid",
                      "街區守望隊" if zh else "Neighbourhood Watch", "15")
        critical_text(capture, "感染事件仍未解決" if zh else "outbreak remains unresolved",
                      "已達成的結局" if zh else "Endings reached")


def check_png(root, capture, size):
    stage = capture["stage"]
    require(capture.get("file") == f"{stage}.png", f"{stage}: unexpected PNG path")
    path = artifact_file(root, capture["file"])
    try:
        with Image.open(path) as image:
            require(image.format == "PNG", f"{stage}: image is not a PNG")
            require(image.size == size, f"{stage}: PNG dimensions differ from the manifest")
            image.load()
            rgb = image.convert("RGB")
            pixels = rgb.tobytes()
            colors = len({pixels[offset:offset + 3] for offset in range(0, len(pixels), 37 * 3)})
            if "A" in image.getbands():
                require(image.getchannel("A").getextrema()[1] > 0,
                        f"{stage}: PNG is completely transparent")
    except (OSError, SyntaxError) as error:
        raise ValueError(f"{stage}: cannot decode PNG: {error}") from error
    require(colors >= 8, f"{stage}: blank or nearly uniform PNG")
    require(type(capture.get("sampled_colors")) is int and capture["sampled_colors"] == colors,
            f"{stage}: reported color count does not match PNG pixels")
    return colors


def check_broadcasts(capture, kind, language):
    stage = capture["stage"]
    broadcasts = capture.get("broadcasts")
    require(isinstance(broadcasts, list), f"{stage}: missing observed broadcasts")
    for item in broadcasts:
        require(isinstance(item, dict)
                and all(isinstance(item.get(key), str) and item[key]
                        for key in ("id", "station", "text"))
                and item.get("language") == language,
                f"{stage}: malformed or wrong-language broadcast")
    require(not any(item["id"] == "a" for item in broadcasts),
            f"{stage}: the non-radio notice was reported as a broadcast")
    if kind in ("radio", "journal", "saved-title", "continued", "ending"):
        matches = [item for item in broadcasts if item["id"] == "b"]
        require(len(matches) == 1, f"{stage}: radio b is missing or replayed")
        require(matches[0]["station"] == STATIONS[language]
                and matches[0]["text"] == FIRST_RADIO[language],
                f"{stage}: radio b does not match its localized station and script")
    clear = [item for item in broadcasts if item["id"] == "am765_all_clear"]
    require(len(clear) == (1 if kind == "ending" else 0),
            f"{stage}: all-clear broadcast is missing, early or duplicated")
    if clear:
        require(clear[0]["station"] == STATIONS[language] and clear[0]["text"] == ALL_CLEAR[language],
                f"{stage}: all-clear changed the scope of the relief-corridor ending")


def check_save(root, relative):
    path = artifact_file(root, relative)
    saved = read_json(path)
    require(type(saved.get("version")) is int and saved["version"] == SAVE_VERSION
            and saved.get("world_id") == WORLD_ID
            and type(saved.get("world_revision")) is int and saved["world_revision"] == WORLD_REVISION,
            f"{relative}: wrong save schema or world identity")
    campaign = saved.get("campaign")
    require(isinstance(campaign, dict), f"{relative}: missing campaign")
    fired = string_list(campaign.get("fired"), f"{relative} campaign.fired")
    require(len(fired) == len(set(fired)), f"{relative}: duplicate stored story events")
    require(all(fired.count(event) == 1 for event in ("a", "b")),
            f"{relative}: stored narrative checkpoint lacks a or b")
    require(finite_number(campaign.get("game_min")) and campaign["game_min"] >= 720,
            f"{relative}: stored clock precedes the observed radio event")
    return saved, hashlib.sha256(path.read_bytes()).hexdigest()


def verify(report_path, expected_build_revision):
    require(isinstance(expected_build_revision, str)
            and re.fullmatch(r"[0-9a-f]{40}", expected_build_revision),
            "Expected build revision must be a full lowercase Git SHA")
    report_path = Path(report_path).resolve()
    root = report_path.parent
    report = read_json(report_path)
    require(report.get("success") is True and report.get("error") is None,
            "World runtime did not finish successfully")
    require(report.get("scope") == "world_wave2", "Wrong QA scope")
    require(report.get("build_revision") == expected_build_revision, "Wrong tested build revision")
    require(report.get("world_id") == WORLD_ID
            and type(report.get("world_revision")) is int and report["world_revision"] == WORLD_REVISION
            and type(report.get("save_version")) is int and report["save_version"] == SAVE_VERSION,
            "Wrong report world identity or save schema")
    renderer = report.get("renderer")
    require(isinstance(renderer, str) and "Vulkan" in renderer
            and any(driver in renderer.casefold() for driver in ("llvmpipe", "lavapipe")),
            "World evidence must come from the CI software Vulkan renderer")
    require(type(report.get("expected_captures")) is int and report["expected_captures"] == 22,
            "World manifest must contain 22 captures")
    captures = report.get("captures")
    require(isinstance(captures, list) and len(captures) == 22, "Incomplete world capture sequence")
    fixtures = string_list(report.get("fixtures"), "fixture disclosures")
    require(len(fixtures) == 3, "Missing controlled-fixture disclosures")
    legacy = artifact_file(root, LEGACY_FILE)
    require(hashlib.sha256(legacy.read_bytes()).hexdigest() == LEGACY_SHA256,
            "The preserved Wave 1 save bytes changed")
    hashes = {}
    minimum_colors = None
    seen_files = set()
    for language_index, (prefix, language) in enumerate(LANGUAGES):
        by_kind = {}
        saved_campaigns = {}
        for index, (kind, size, flow) in enumerate(KINDS):
            capture = captures[language_index * len(KINDS) + index]
            stage = f"{prefix}-{index + 1:02}-{kind}"
            require(isinstance(capture, dict) and capture.get("stage") == stage,
                    f"Expected capture {stage} in canonical order")
            require(capture.get("language") == language and capture.get("size") == list(size)
                    and capture.get("flow") == flow, f"{stage}: wrong language, dimensions or game flow")
            require(capture.get("legacy_preserved") is True, f"{stage}: legacy file was not preserved")
            require(type(capture.get("continue_available")) is bool, f"{stage}: missing Continue state")
            if kind == "home":
                require(capture["continue_available"] is (prefix == "en"),
                        f"{stage}: Continue must use only this world's available save")
            if kind == "saved-title":
                require(capture["continue_available"], f"{stage}: the new world save cannot be continued")
            factions = capture.get("human_actor_factions")
            require(isinstance(factions, list) and len(factions) == len(FACTIONS)
                    and all(isinstance(pair, list) and len(pair) == 2 and isinstance(pair[0], str)
                            and type(pair[1]) is int and pair[1] >= 0 for pair in factions)
                    and {pair[0] for pair in factions} == FACTIONS,
                    f"{stage}: invalid actual human-faction inventory")
            if kind in ("radio", "continued"):
                require(dict(factions)["CordonMilitia"] > 0, f"{stage}: no actual Cordon Militia humans")
            fired = string_list(capture.get("fired"), f"{stage} fired")
            require(len(fired) == len(set(fired)), f"{stage}: duplicated dispatched story event")
            if kind in ("radio", "journal", "continued", "ending"):
                require(all(fired.count(event) == 1 for event in ("a", "b")),
                        f"{stage}: story a and radio b must each fire once")
            if kind == "saved-title":
                require(not fired, f"{stage}: returning to the title did not reset the live campaign")
            require(fired.count("ending_all_clear") == (1 if kind == "ending" else 0),
                    f"{stage}: incorrect all-clear story dispatch")
            check_broadcasts(capture, kind, language)
            check_text(capture, kind, language)
            colors = check_png(root, capture, size)
            minimum_colors = colors if minimum_colors is None else min(minimum_colors, colors)
            seen_files.add(capture["file"])
            if kind in ("saved-title", "continued"):
                relative = f"checkpoints/{prefix}-{kind}.json"
                require(capture.get("save_file") == relative and capture.get("save_identity_verified") is True,
                        f"{stage}: missing real save checkpoint")
                saved, hashes[relative] = check_save(root, relative)
                if kind == "continued":
                    require(saved["campaign"]["fired"] == fired,
                            f"{stage}: runtime story progress differs from the saved bytes")
                saved_campaigns[kind] = saved["campaign"]
            else:
                require(capture.get("save_file") is None and capture.get("save_identity_verified") is False,
                        f"{stage}: unrecognized save-checkpoint claim")
            by_kind[kind] = capture
        before, after = (by_kind[kind] for kind in ("saved-title", "continued"))
        require(before["broadcasts"] == after["broadcasts"], f"{prefix}: Continue replayed a radio broadcast")
        saved_before, saved_after = (saved_campaigns[kind] for kind in ("saved-title", "continued"))
        require(saved_before["fired"] == after["fired"],
                f"{prefix}: Continue changed or replayed the saved story progress")
        require(saved_before["game_min"] <= saved_after["game_min"] <= saved_before["game_min"] + 5,
                f"{prefix}: Continue reset or skipped the stored clock")
    require({path.name for path in root.glob("*.png")} == seen_files,
            "The artifact contains missing or unexpected root PNGs")
    final_save, hashes[ACTIVE_FILE] = check_save(root, ACTIVE_FILE)
    final_campaign = final_save["campaign"]
    connected = string_list(final_campaign.get("reclaimed"), "final campaign.reclaimed")
    require(len(connected) == len(set(connected)) == 15
            and final_campaign["fired"].count("ending_all_clear") == 1,
            "Successful corridor ending was not saved with all 15 connected districts")
    return {
        "success": True, "scope": "world_wave2", "captures": len(captures),
        "build_revision": expected_build_revision, "world_id": WORLD_ID,
        "world_revision": WORLD_REVISION, "save_version": SAVE_VERSION,
        "legacy_sha256": LEGACY_SHA256, "save_sha256": hashes,
        "minimum_sampled_colors": minimum_colors,
        "text_evidence": "production TextLayoutInfo, atlas glyph bounds and inherited clip rectangles, not OCR",
        "scenario_scope": "controlled clock and final district; not a complete combat playthrough",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", required=True, type=Path)
    parser.add_argument("--expected-build-revision", required=True)
    args = parser.parse_args()
    try:
        result = verify(args.report, args.expected_build_revision)
    except ValueError as error:
        parser.exit(1, f"World QA verification failed: {error}\n")
    print(json.dumps(result, ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
