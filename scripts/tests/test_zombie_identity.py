"""Cross-layer packaging contracts for the independently installed Zombie app.

These are source-level checks, not a substitute for building/launching either ABI.
They catch mismatched Gradle, manifest, JNI and Cargo identities before CI spends
time compiling Bevy, and guard the storage boundary with the original app.
"""

from pathlib import Path
import re
import hashlib
import json
import tomllib
import unittest
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[2]
ANDROID = "{http://schemas.android.com/apk/res/android}"
PACKAGE = "tw.lijiabao.defendtaipei.zombie"


def read(path):
    return (ROOT / path).read_text(encoding="utf-8")


class ZombieIdentityTests(unittest.TestCase):
    def test_cargo_android_loader_and_manifest_share_the_same_library(self):
        game = tomllib.loads(read("game/Cargo.toml"))
        mobile = tomllib.loads(read("mobile/Cargo.toml"))
        lock = tomllib.loads(read("Cargo.lock"))["package"]
        game_name = game["package"]["name"]
        mobile_name = mobile["package"]["name"]
        self.assertEqual(game_name, "defend_taipei_zombie")
        self.assertEqual(game["lib"]["name"], game_name)
        self.assertEqual(game["bin"][0]["name"], "defend-taipei-zombie")
        self.assertEqual(mobile_name, "defend_taipei_zombie_android")
        self.assertEqual(mobile["lib"]["name"], mobile_name)
        self.assertEqual(mobile["lib"]["crate-type"], ["cdylib"])
        self.assertEqual(mobile["dependencies"][game_name]["path"], "../game")
        locked = {p["name"]: p for p in lock if p["name"].startswith("defend_taipei")}
        self.assertEqual(set(locked), {game_name, mobile_name})
        self.assertIn(game_name, locked[mobile_name]["dependencies"])
        java = read("android/app/src/main/java/" + PACKAGE.replace(".", "/") + "/MainActivity.java")
        self.assertEqual(re.findall(r'System\.loadLibrary\("([^"]+)"\)', java), [mobile_name])
        manifest = ET.fromstring(read("android/app/src/main/AndroidManifest.xml"))
        libraries = [node.attrib[ANDROID + "value"] for node in manifest.findall(".//meta-data")
                     if node.attrib.get(ANDROID + "name") == "android.app.lib_name"]
        self.assertEqual(libraries, [mobile_name])

    def test_every_java_native_callback_resolves_in_the_new_namespace(self):
        java = read("android/app/src/main/java/" + PACKAGE.replace(".", "/") + "/MainActivity.java")
        declared = set(re.findall(r"private static native \w+ (native\w+)\(", java))
        self.assertEqual(len(declared), 6)
        rust = read("mobile/src/lib.rs")
        symbols = set(re.findall(r'pub extern "system" fn (Java_\w+)\(', rust))
        prefix = "Java_" + PACKAGE.replace(".", "_") + "_MainActivity_"
        self.assertEqual(symbols, {prefix + name for name in declared})

    def test_application_id_and_components_are_independent(self):
        gradle = read("android/app/build.gradle")
        self.assertEqual(re.findall(r"applicationId\s+[\"']([^\"']+)[\"']", gradle), [PACKAGE])
        self.assertEqual(re.findall(r"namespace\s+[\"']([^\"']+)[\"']", gradle), [PACKAGE])
        manifest = ET.fromstring(read("android/app/src/main/AndroidManifest.xml"))
        self.assertNotIn(ANDROID + "sharedUserId", manifest.attrib)
        app = manifest.find("application")
        for component in (*app.findall("activity"), *app.findall("provider")):
            name = component.attrib[ANDROID + "name"]
            self.assertTrue(name.startswith("."), name)
            source = "android/app/src/main/java/" + PACKAGE.replace(".", "/") + "/" + name[1:] + ".java"
            self.assertRegex(read(source), r"^package " + re.escape(PACKAGE) + r";")
        self.assertFalse((ROOT / "android/app/src/main/java/tw/lijiabao/defendtaipei/MainActivity.java").exists())

    def test_storage_never_selects_the_original_game_names_or_overrides(self):
        save = read("game/src/save.rs")
        lore = read("game/src/world_lore.rs")
        settings = read("game/src/settings.rs")
        self.assertEqual(re.findall(r'const SAVE_NAME: &str = "([^"]+)";', lore),
                         ["defendtaipei-zombie-outbreak-v2.json"])
        self.assertEqual(re.findall(r'const LEGACY_SAVE_NAME: &str = "([^"]+)";', lore),
                         ["defendtaipei-zombie-v1.json"])
        self.assertIn("use crate::world_lore::", save)
        self.assertIn('directory.join("DefendTaipeiZombie").join(SAVE_NAME)', save)
        self.assertIn('path.join("DefendTaipeiZombie/settings.json")', settings)
        app_overrides = {name for code in (save, settings)
                         for name in re.findall(r'std::env::var_os\("([^"]+)"\)', code)
                         if name.startswith("DEFEND_TAIPEI")}
        self.assertEqual(app_overrides, {"DEFEND_TAIPEI_ZOMBIE_SAVE_DIR",
                                        "DEFEND_TAIPEI_ZOMBIE_SETTINGS_DIR",
                                        "DEFEND_TAIPEI_ZOMBIE_QA_OUT"})
        self.assertNotIn('join("DefendTaipei")', save)
        self.assertNotIn('join("DefendTaipei/settings.json")', settings)
        for code in (save, settings):
            self.assertIn("app.internal_data_path()", code)
        self.assertIn("crate::settings::settings_path()", read("game/src/performance/report.rs"))

    def test_outbreak_qa_fixture_preserves_the_pinned_source_and_declares_deliberate_setup(self):
        root = ROOT / "game/tests/fixtures"
        source = (root / "wave6-android-save.json").read_bytes()
        fixture = (root / "outbreak-qa-save-v2.json").read_bytes()
        provenance = json.loads((root / "outbreak-qa-save-v2.provenance.json").read_bytes())
        self.assertEqual(hashlib.sha256(source).hexdigest(),
                         "e0efe0a077b02a5976dc1e8fed976fffcdaba6b81db8312365941862e52c1357")
        self.assertEqual(provenance["source_sha256"], hashlib.sha256(source).hexdigest())
        self.assertEqual(provenance["fixture_sha256"], hashlib.sha256(fixture).hexdigest())
        old, new = json.loads(source), json.loads(fixture)
        self.assertEqual(old["version"], 1)
        self.assertNotIn("world_id", old)
        self.assertEqual((new["version"], new["world_id"], new["world_revision"]),
                         (2, "wanhua-outbreak-v1", 1))
        self.assertIn("not a production save migration", provenance["purpose"])
        self.assertEqual(new["campaign"]["notice"], "")
        self.assertEqual(new["campaign"]["fired"], [])
        self.assertEqual(new["shelter"]["event"], "")
        self.assertEqual(new["shelter"]["log"], [])
        for key in old.keys() - {"version", "campaign", "shelter"}:
            self.assertEqual(new[key], old[key], key)
        for key in ("game_min", "clock_remainder", "day_hours"):
            self.assertEqual(new["campaign"][key], old["campaign"][key], key)
        for key in old["shelter"].keys() - {"event", "log"}:
            self.assertEqual(new["shelter"][key], old["shelter"][key], key)

    def test_share_provider_exposes_only_this_apps_report_cache(self):
        manifest = ET.fromstring(read("android/app/src/main/AndroidManifest.xml"))
        provider = manifest.find("application/provider")
        self.assertEqual(provider.attrib[ANDROID + "authorities"], "${applicationId}.performance_reports")
        self.assertEqual(provider.attrib[ANDROID + "exported"], "false")
        paths = ET.fromstring(read("android/app/src/main/res/xml/perf_report_paths.xml"))
        self.assertEqual([(node.tag, node.attrib["path"]) for node in paths],
                         [("cache-path", "performance_reports/")])
        java = read("android/app/src/main/java/" + PACKAGE.replace(".", "/") + "/MainActivity.java")
        self.assertIn('getPackageName() + ".performance_reports"', java)

    def test_launcher_names_distinguish_both_installed_games(self):
        manifest = ET.fromstring(read("android/app/src/main/AndroidManifest.xml"))
        self.assertEqual(manifest.find("application").attrib[ANDROID + "label"], "@string/app_name")
        for directory, title in (("values", "Defend Taipei: Zombie"), ("values-zh-rTW", "保衛台北：屍城")):
            strings = ET.fromstring(read(f"android/app/src/main/res/{directory}/strings.xml"))
            self.assertEqual(strings.find("string[@name='app_name']").text, title)


if __name__ == "__main__":
    unittest.main()
