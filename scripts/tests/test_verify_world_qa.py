"""Mutation tests for the independent world-artifact gate, without running Bevy."""

import copy
import hashlib
import importlib.util
import json
from pathlib import Path
import shutil
import tempfile
import unittest

from PIL import Image


SCRIPT = Path(__file__).resolve().parents[1] / "verify-world-qa.py"
SPEC = importlib.util.spec_from_file_location("verify_world_qa", SCRIPT)
qa = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(qa)
REPO = SCRIPT.parents[1]
REVISION = "6a" * 20
STAGES = [
    ("home", [320, 640], "Title"),
    ("about", [800, 360], "Title"),
    ("briefing", [320, 640], "Title"),
    ("prologue", [390, 844], "Prologue"),
    ("prologue-wide", [800, 360], "Prologue"),
    ("prologue-small", [320, 568], "Prologue"),
    ("radio", [390, 844], "Playing"),
    ("journal", [1280, 720], "Playing"),
    ("saved-title", [320, 640], "Title"),
    ("continued", [390, 844], "Playing"),
    ("ending", [800, 360], "GameOver(Reclaimed)"),
]
COPY = {
    "zh-TW": {
        "station": "萬華互助網 AM765",
        "a": "封鎖武裝已占據萬華幾處路口，宣布二十時後禁止通行。這些人類武裝人員正扣留物資；避開他們的哨點，先找到避難處。",
        "b": "封鎖武裝聲稱供應正常，但維修人員已無法進入部分變電所。請先儲水與充電，不要把物資交給來源不明的收繳隊。",
        "clear": "萬華互助網通報：十五個街區的封鎖哨點已清除，救援走廊重新接通。解除的是路線警報，感染危機仍未結束；請繼續照顧留在城裡的人。",
        "home": ["原因不明的感染讓萬華整區被封鎖。\n你躲在萬華的巷弄裡：守住避難所，照顧一起住的人。", "第一波存檔已保留，跟這裡分開。"],
        "about": ["保衛台北：屍城\n萬華被封鎖後的生存遊戲。搜刮物資、守住避難所、照顧一起住的人，一區一區接通互助路線。夜裡屍群會撞門，同伴可能被咬；封鎖線上的武裝還守著各個街區。\n虛構作品。感染的原因與日期不明。", "地圖資料 © OpenStreetMap contributors（ODbL）"],
        "briefing": ["目標：接通 15 個互助區。\n一天 = 現實 1 小時（1×）。"],
        "prologue": ["07:20　鬧鐘響了", "萬華，異常通報接連傳來", "原因未明的感染事件封鎖了萬華。照顧同伴、尋找物資，與街坊接通互助路線。", "緊急廣播\n原因與起始日期仍未確認。部分封鎖人員正在持槍扣留物資。", "跳過開場 ▶"],
        "continued": ["萬華（封鎖中）\n有電 · 供水 · 陰晴"],
        "ending": ["救援走廊恢復", "你與萬華互助網、街區守望隊接通了 15 個街區的補給路線。", "存活 1 天　已達成的結局 1 / 2\n主要路口的武裝封鎖已解除，感染事件仍未解決。"],
    },
    "en": {
        "station": "Wanhua Mutual Aid AM765",
        "a": "Cordon Militia has seized several junctions and announced a curfew after 20:00. These human armed groups are holding supplies. Avoid their checkpoints and find shelter.",
        "b": "Cordon Militia claims services are normal, but repair crews cannot reach some substations. Store water and charge your equipment. Do not surrender supplies to unidentified collection squads.",
        "clear": "Wanhua Mutual Aid: militia checkpoints in all fifteen districts are cleared and the relief corridor is connected again. This all-clear applies to the route, not the infection disaster. Those still in the city need your help.",
        "home": ["An outbreak nobody can explain has sealed Wanhua off.\nYou are hiding in its lanes: hold your shelter and look after the people who live with you.", "Wave 1 save retained, kept apart from this one."],
        "about": ["Defend Taipei: Zombie\nSurvival in Wanhua after the cordon. Scavenge, hold your shelter, look after the people who live with you and reconnect the relief routes one area at a time. At night the infected batter the door and companions can be bitten; armed men still hold the cordon in every area.\nA work of fiction. The outbreak's cause and date are unknown.", "Map data © OpenStreetMap contributors (ODbL)"],
        "briefing": ["Goal: reconnect 15 aid zones.\nOne day = 1 real hour at 1×."],
        "prologue": ["07:20  The alarm goes off", "Wanhua. Reports of an unexplained outbreak.", "An unexplained outbreak has sealed off Wanhua. Care for your companions, find supplies and reconnect the neighbourhood relief routes.", "Emergency broadcast\nThe cause and starting date remain unknown. Some cordon units are seizing supplies at gunpoint.", "Skip intro ▶"],
        "continued": ["Wanhua (Cordon-held)\nPower · Water on · Dry"],
        "ending": ["Relief corridor restored", "With Wanhua Mutual Aid and Neighbourhood Watch, you reconnected relief routes across all 15 zones.", "Days survived: 1. Endings reached: 1 / 2.\nThe militia cordon is broken; the outbreak remains unresolved."],
    },
}


def write_json(path, data):
    path.write_text(json.dumps(data, ensure_ascii=False), encoding="utf-8")


def text_layout(texts, size):
    return [dict(text=text, node_size=[size[0] - 24, 60], layout_size=[size[0] - 30, 40],
                 center=[size[0] / 2, 50 + index * 70], glyphs=len(text.replace("\n", "")),
                 glyph_bounds=[12, 20 + index * 70, size[0] - 18, 60 + index * 70],
                 clip_rect=[0, 0, *size])
            for index, text in enumerate(texts)]


def fixture(root):
    (root / "save").mkdir()
    (root / "checkpoints").mkdir()
    shutil.copyfile(REPO / "game/tests/fixtures/wave6-android-save.json",
                    root / "save/defendtaipei-zombie-v1.json")
    saved = json.loads((REPO / "game/tests/fixtures/outbreak-qa-save-v2.json").read_text(encoding="utf-8"))
    saved["campaign"].update(game_min=720.25, fired=["a", "b"])
    palette = Image.new("RGB", (16, 1))
    palette.putdata([(index * 15, (15 - index) * 15, index * 41 % 256) for index in range(16)])
    captures = []
    for prefix, language in (("zh", "zh-TW"), ("en", "en")):
        words = COPY[language]
        for index, (kind, size, flow) in enumerate(STAGES):
            stage = f"{prefix}-{index + 1:02}-{kind}"
            png = f"{stage}.png"
            palette.resize(size, Image.Resampling.NEAREST).save(root / png)
            if kind == "radio":
                texts = [words["station"] + "\n" + words["b"]]
            elif kind == "journal":
                texts = [words["b"], words["a"]]
            elif kind in ("prologue-wide", "prologue-small"):
                texts = words["prologue"]
            else:
                texts = words["home" if kind == "saved-title" else kind]
            texts = list(texts)
            broadcasts = []
            fired = []
            if index >= 6:
                fired = ["a", "b"]
                broadcasts.append(dict(id="b", station=words["station"], text=words["b"], language=language))
            if kind == "saved-title":
                fired = []  # SaveAndMenu resets the live Campaign after writing the file.
            if kind == "ending":
                fired.append("ending_all_clear")
                broadcasts.append(dict(id="am765_all_clear", station=words["station"], text=words["clear"], language=language))
            checkpoint = kind in ("saved-title", "continued")
            save_file = f"checkpoints/{prefix}-{kind}.json" if checkpoint else None
            if checkpoint:
                write_json(root / save_file, saved)
            captures.append(dict(
                stage=stage, language=language, size=size, flow=flow, visible_text=texts,
                text_layout=text_layout(texts, size), fired=fired, broadcasts=broadcasts,
                human_actor_factions=[["MutualAid", 0], ["StreetWatch", 0], ["RiverRelief", 0], ["CordonMilitia", 3]],
                legacy_preserved=True, save_identity_verified=checkpoint, save_file=save_file,
                continue_available=kind == "saved-title" or (prefix == "en" and kind == "home"),
                sampled_colors=16, file=png,
            ))
    saved["campaign"].update(reclaimed=[f"district-{index}" for index in range(15)],
                             fired=["a", "b", "ending_all_clear"])
    write_json(root / "save/defendtaipei-zombie-outbreak-v2.json", saved)
    return dict(success=True, error=None, scope="world_wave2", build_revision=REVISION,
                world_id="wanhua-outbreak-v1", world_revision=1, save_version=2,
                expected_captures=22, renderer="llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)",
                captures=captures, fixtures=["Preservation/rejection fixture", "Clock advance", "Final-district fixture"])


class WorldArtifactTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.base_temp = tempfile.TemporaryDirectory()
        cls.base = Path(cls.base_temp.name)
        cls.report_template = fixture(cls.base)

    @classmethod
    def tearDownClass(cls):
        cls.base_temp.cleanup()

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name) / "world-qa"
        shutil.copytree(self.base, self.root)
        self.report = copy.deepcopy(self.report_template)
        self.path = self.root / "world-qa-report.json"

    def verify(self):
        write_json(self.path, self.report)
        return qa.verify(self.path, REVISION)

    def change_text(self, capture_index, text_index, text):
        capture = self.report["captures"][capture_index]
        capture["visible_text"][text_index] = text
        capture["text_layout"][text_index]["text"] = text

    def capture(self, stage):
        return next(capture for capture in self.report["captures"] if capture["stage"] == stage)

    def test_complete_artifact_has_independent_save_digests(self):
        result = self.verify()
        self.assertEqual(result["captures"], 22)
        self.assertEqual(result["minimum_sampled_colors"], 16)
        self.assertEqual(len(result["save_sha256"]), 5)
        self.assertEqual(result["legacy_sha256"],
                         "e0efe0a077b02a5976dc1e8fed976fffcdaba6b81db8312365941862e52c1357")
        for relative, digest in result["save_sha256"].items():
            self.assertEqual(digest, hashlib.sha256((self.root / relative).read_bytes()).hexdigest())

    def test_title_runtime_reset_is_distinct_from_preserved_saved_progress(self):
        self.assertEqual(self.capture("zh-09-saved-title")["fired"], [])
        checkpoint = json.loads((self.root / "checkpoints/zh-saved-title.json").read_text(encoding="utf-8"))
        self.assertEqual(checkpoint["campaign"]["fired"], ["a", "b"])
        self.assertEqual(self.capture("zh-10-continued")["fired"], ["a", "b"])
        self.assertTrue(self.verify()["success"])

    def test_source_world_schema_and_success_are_required(self):
        changes = ({"success": False}, {"error": "capture failed"}, {"scope": "model_qa"},
                   {"build_revision": "7b" * 20}, {"world_id": "original-game"},
                   {"world_revision": 2}, {"world_revision": True}, {"save_version": 1},
                   {"expected_captures": 16}, {"expected_captures": 18}, {"expected_captures": 20},
                   {"renderer": "hardware (Vulkan, DiscreteGpu)"})
        for change in changes:
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report = dict(copy.deepcopy(self.report_template), **change)
                self.verify()

    def test_expected_build_revision_cannot_be_omitted_or_shortened(self):
        write_json(self.path, self.report)
        for expected in (None, "unknown", REVISION[:8], "${GITHUB_SHA}"):
            with self.subTest(expected=expected), self.assertRaises(ValueError):
                qa.verify(self.path, expected)

    def test_missing_duplicated_or_reordered_capture_is_rejected(self):
        for transform in (lambda items: items[:-1], lambda items: items[:1] + items[:-1],
                          lambda items: items[1:2] + items[:1] + items[2:]):
            with self.subTest(transform=transform), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.report["captures"] = transform(self.report["captures"])
                self.verify()

    def test_manifest_language_and_flow_cannot_drift(self):
        for change in ({"size": [640, 320]}, {"language": "en"}, {"flow": "Playing"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.report["captures"][0].update(change)
                self.verify()

    def test_actual_png_dimensions_are_checked(self):
        Image.new("RGB", (640, 320)).save(self.root / "zh-01-home.png")
        with self.assertRaisesRegex(ValueError, "PNG dimensions"):
            self.verify()

    def test_actual_blank_png_is_rejected_despite_success_flag(self):
        Image.new("RGB", (320, 640), "white").save(self.root / "zh-01-home.png")
        with self.assertRaisesRegex(ValueError, "blank or nearly uniform"):
            self.verify()

    def test_png_color_claim_is_recomputed(self):
        self.report["captures"][0]["sampled_colors"] += 1
        with self.assertRaisesRegex(ValueError, "color count"):
            self.verify()

    def test_missing_and_extra_pngs_are_rejected(self):
        path = self.root / "zh-01-home.png"
        original = path.read_bytes()
        path.unlink()
        with self.assertRaisesRegex(ValueError, "Missing artifact"):
            self.verify()
        path.write_bytes(original)
        (self.root / "unexpected.png").write_bytes(original)
        with self.assertRaisesRegex(ValueError, "unexpected root PNGs"):
            self.verify()

    def test_png_symlink_cannot_escape_the_artifact(self):
        path = self.root / "zh-01-home.png"
        outside = self.root.parent / "outside.png"
        path.rename(outside)
        path.symlink_to(outside)
        with self.assertRaisesRegex(ValueError, "escapes its root"):
            self.verify()

    def test_checkpoint_path_cannot_be_replaced_by_a_claim(self):
        self.capture("zh-09-saved-title")["save_file"] = "../unrelated-save.json"
        with self.assertRaisesRegex(ValueError, "real save checkpoint"):
            self.verify()

    def test_legacy_bytes_are_checked_independently_of_preserved_flags(self):
        path = self.root / "save/defendtaipei-zombie-v1.json"
        path.write_bytes(path.read_bytes() + b"\n")
        with self.assertRaisesRegex(ValueError, "Wave 1 save bytes changed"):
            self.verify()

    def test_every_capture_must_preserve_legacy(self):
        self.capture("en-11-ending")["legacy_preserved"] = False
        with self.assertRaisesRegex(ValueError, "legacy file was not preserved"):
            self.verify()

    def test_first_home_does_not_continue_legacy_but_second_keeps_successful_save(self):
        for index, invalid in ((0, True), (11, False), (8, False)):
            with self.subTest(index=index), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.report["captures"][index]["continue_available"] = invalid
                self.verify()

    def test_production_text_cannot_be_removed_or_replaced_with_retired_copy(self):
        for text in ("Welcome", "第二波，解放軍進入城市"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.change_text(0, 0, text)
                self.verify()

    def test_english_journal_must_render_english_timeline(self):
        self.change_text(18, 0, COPY["zh-TW"]["b"])
        with self.assertRaisesRegex(ValueError, "required text"):
            self.verify()

    def test_english_home_cannot_retain_a_chinese_save_notice(self):
        capture = self.capture("en-01-home")
        capture["visible_text"].append("已載入進度。")
        capture["text_layout"] = text_layout(capture["visible_text"], capture["size"])
        with self.assertRaisesRegex(ValueError, "Chinese notice"):
            self.verify()

    def test_english_home_keeps_its_chinese_language_selector(self):
        capture = self.capture("en-01-home")
        capture["visible_text"].append("繁中")
        capture["text_layout"] = text_layout(capture["visible_text"], capture["size"])
        self.assertTrue(self.verify()["success"])

    def test_portrait_and_wide_prologue_messages_cannot_cover_the_heading(self):
        for stage in ("zh-04-prologue", "en-05-prologue-wide", "en-06-prologue-small"):
            with self.subTest(stage=stage), self.assertRaisesRegex(ValueError, "prologue text overlaps"):
                self.report = copy.deepcopy(self.report_template)
                entries = self.capture(stage)["text_layout"]
                entries[3]["center"] = entries[0]["center"][:]
                self.verify()

    def test_prologue_heading_and_premise_must_fit_their_allocated_height(self):
        for text_index in (0, 2):
            with self.subTest(text_index=text_index), self.assertRaisesRegex(ValueError, "on-screen glyph layout"):
                self.report = copy.deepcopy(self.report_template)
                self.capture("en-04-prologue")["text_layout"][text_index]["layout_size"][1] = 77
                self.verify()

    def test_displayed_text_must_be_backed_by_layout_evidence(self):
        self.report["captures"][0]["text_layout"][0]["text"] = "Other text"
        with self.assertRaisesRegex(ValueError, "not backed"):
            self.verify()

    def test_critical_text_needs_visible_glyphs_and_fitting_bounds(self):
        for change in ({"glyphs": 0}, {"layout_size": [900, 40]}, {"layout_size": [200, 80]},
                       {"center": [1000, 50]}, {"node_size": [float("nan"), 60]}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.report["captures"][0]["text_layout"][0].update(change)
                self.verify()

    def test_unrelated_offscreen_node_does_not_make_valid_critical_text_fail(self):
        capture = self.report["captures"][0]
        capture["visible_text"].append("Inactive scroll content")
        capture["text_layout"].append(dict(text="Inactive scroll content", node_size=[50, 20],
                                            layout_size=[80, 20], center=[3000, 3000], glyphs=20,
                                            glyph_bounds=[2975, 2990, 3055, 3010], clip_rect=[0, 0, 320, 640]))
        self.assertTrue(self.verify()["success"])
        capture["text_layout"][-1]["clip_rect"] = [3000, 3000, 3000, 3000]
        self.assertTrue(self.verify()["success"])

    def test_notice_text_alone_does_not_prove_an_actual_radio_broadcast(self):
        self.capture("zh-07-radio")["broadcasts"] = []
        with self.assertRaisesRegex(ValueError, "radio b is missing"):
            self.verify()

    def test_radio_station_body_and_language_are_exact(self):
        for change in ({"station": "Other station"}, {"text": "Militia says everything is fine"},
                       {"language": "en"}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.capture("zh-07-radio")["broadcasts"][0].update(change)
                self.verify()

    def test_radio_body_cannot_be_clipped_below_the_banner(self):
        entry = self.capture("en-07-radio")["text_layout"][0]
        entry.update(node_size=[339, 59], layout_size=[339, 72])
        with self.assertRaisesRegex(ValueError, "on-screen glyph layout"):
            self.verify()

    def test_natural_height_text_must_fit_the_inherited_parent_clip(self):
        entry = self.capture("en-07-radio")["text_layout"][0]
        entry.update(node_size=[339, 72], layout_size=[339, 72], center=[196.5, 244],
                     glyph_bounds=[27, 208, 366, 280], clip_rect=[27, 208, 366, 267])
        with self.assertRaisesRegex(ValueError, "on-screen glyph layout"):
            self.verify()

    def test_glyph_and_clip_evidence_cannot_be_missing_or_forged(self):
        for change in ({"glyph_bounds": None}, {"clip_rect": None},
                       {"clip_rect": [0, 0, 900, 900]}, {"glyph_bounds": [10, 20, 30, float("inf")]}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                self.capture("zh-01-home")["text_layout"][0].update(change)
                self.verify()

    def test_only_one_pixel_of_glyph_clip_rounding_is_allowed(self):
        entry = self.capture("zh-01-home")["text_layout"][0]
        entry["clip_rect"] = [12, 20, 302, 59]
        self.assertTrue(self.verify()["success"])
        entry["clip_rect"][3] = 58.9
        with self.assertRaisesRegex(ValueError, "on-screen glyph layout"):
            self.verify()

    def test_continue_cannot_replay_radio_or_story(self):
        for field in ("broadcasts", "fired"):
            with self.subTest(field=field), self.assertRaises(ValueError):
                self.report = copy.deepcopy(self.report_template)
                capture = self.capture("zh-10-continued")
                capture[field].append(copy.deepcopy(capture[field][-1]))
                self.verify()

    def test_new_broadcast_on_continue_is_not_silently_accepted(self):
        self.capture("zh-10-continued")["broadcasts"].append(
            dict(id="am765_drill_01", station=COPY["zh-TW"]["station"], text="Opening replay", language="zh-TW"))
        with self.assertRaisesRegex(ValueError, "Continue replayed"):
            self.verify()

    def test_checkpoint_json_identity_and_progress_are_read_from_bytes(self):
        path = self.root / "checkpoints/zh-saved-title.json"
        good = json.loads(path.read_text(encoding="utf-8"))
        for change in ({"version": 1}, {"world_id": "legacy"},
                       {"campaign": dict(good["campaign"], fired=["a"])},
                       {"campaign": dict(good["campaign"], game_min=449)}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                write_json(path, dict(good, **change))
                self.verify()

    def test_continue_checkpoint_cannot_skip_clock(self):
        path = self.root / "checkpoints/zh-continued.json"
        saved = json.loads(path.read_text(encoding="utf-8"))
        saved["campaign"]["game_min"] += 6
        write_json(path, saved)
        with self.assertRaisesRegex(ValueError, "stored clock"):
            self.verify()

    def test_runtime_progress_must_match_checkpoint_bytes(self):
        self.capture("zh-10-continued")["fired"].append("unexpected-event")
        with self.assertRaisesRegex(ValueError, "differs from the saved bytes"):
            self.verify()

    def test_real_human_actors_are_required_after_continue(self):
        self.capture("zh-10-continued")["human_actor_factions"][-1][1] = 0
        with self.assertRaisesRegex(ValueError, "no actual Cordon Militia"):
            self.verify()

    def test_ending_requires_localized_all_clear_broadcast(self):
        self.capture("zh-11-ending")["broadcasts"][-1]["text"] = "Infection eradicated"
        with self.assertRaisesRegex(ValueError, "all-clear changed the scope"):
            self.verify()

    def test_final_successful_ending_must_be_saved_with_fifteen_distinct_zones(self):
        path = self.root / "save/defendtaipei-zombie-outbreak-v2.json"
        saved = json.loads(path.read_text(encoding="utf-8"))
        saved["campaign"]["reclaimed"][-1] = saved["campaign"]["reclaimed"][0]
        write_json(path, saved)
        with self.assertRaisesRegex(ValueError, "all 15 connected districts"):
            self.verify()


if __name__ == "__main__":
    unittest.main()
