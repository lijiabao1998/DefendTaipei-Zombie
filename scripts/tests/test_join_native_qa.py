"""Bind complete captures to one compiled build, world, fixture and actual actor identity."""
import copy
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

from PIL import Image

spec = importlib.util.spec_from_file_location("join_native_qa", Path(__file__).resolve().parents[1] / "join-native-qa.py")
qa = importlib.util.module_from_spec(spec)
spec.loader.exec_module(qa)


class NativeShardTests(unittest.TestCase):
    def make_parts(self, root):
        groups = ["shared"] * 5 + ["campaign"] * 31 + ["scenery"] * 21 + ["campaign"] * 23 + ["encounters"] * 9
        manifest = [[f"stage-{i}", [2, 1], group] for i, group in enumerate(groups)]
        manifest[83][0] = "12w04-river-relief-airdrop-landscape"
        fixture_dir = Path(__file__).resolve().parents[2] / "game" / "tests" / "fixtures"
        provenance = json.loads((fixture_dir / "outbreak-qa-save-v2.provenance.json").read_text(encoding="utf-8"))
        fixture = dict(file=provenance["fixture_file"], sha256=provenance["fixture_sha256"],
                       provenance_file="outbreak-qa-save-v2.provenance.json",
                       reference_sha256=provenance["source_sha256"],
                       kind="mechanical_reference_qa_setup", production_migration=False)
        for shard in ("campaign", "scenery", "encounters"):
            folder = root / shard / "native-qa"
            folder.mkdir(parents=True)
            captures = []
            for name, _, group in manifest:
                if group != shard and not (group == "shared" and shard != "encounters"):
                    continue
                path = folder / (name + ".png")
                Image.new("RGB", (2, 1)).save(path)
                captures.append(dict(stage=name, file=str(path), width=2, height=1))
            checks = [dict(stage=captures[-1]["stage"], actor_component=actor, expected_faction=faction,
                           entities=count, matching=count, human=True)
                      for actor, faction, count in (("Player", "mutual_aid", 1), ("Enemy", "cordon_militia", 8),
                                                    ("RemnantMan", "street_watch", 16), ("LiaisonMan", "river_relief", 1))]
            report = dict(schema_version=2, source="bevy_offscreen_gameplay_qa", build_revision="a" * 40,
                          world_id="wanhua-outbreak-v1", world_revision=1, save_version=2,
                          encounter_fixture=fixture, encounter_fixture_loaded=shard == "encounters",
                          faction_checks=checks, scope=shard, success=True, error=None, stage_manifest=manifest,
                          captures=captures, expected_captures=len(captures), renderer="Vulkan", assertions=["checked"])
            (folder / "qa-report.json").write_text(json.dumps(report), encoding="utf-8")
        return manifest

    def reject_changes(self, mutate):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.make_parts(root)
            for shard in ("campaign", "scenery", "encounters"):
                path = root / shard / "native-qa" / "qa-report.json"
                good = json.loads(path.read_text(encoding="utf-8"))
                for label, changed in mutate(copy.deepcopy(good)):
                    with self.subTest(shard=shard, change=label), self.assertRaises(ValueError):
                        path.write_text(json.dumps(changed), encoding="utf-8")
                        qa.join(root, root / "joined")
                path.write_text(json.dumps(good), encoding="utf-8")

    def test_membership_order_success_and_pngs(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            manifest = self.make_parts(root)
            output = root / "joined"
            qa.join(root, output, "a" * 40)
            joined = json.loads((output / "qa-report.json").read_text(encoding="utf-8"))
            self.assertEqual([c["stage"] for c in joined["captures"]], [item[0] for item in manifest])
            self.assertEqual(joined["source_shards"], {"campaign": 59, "scenery": 26, "encounters": 9})
            self.assertEqual(joined["build_revision"], "a" * 40)
            self.assertEqual(joined["world_id"], "wanhua-outbreak-v1")
            self.assertEqual(joined["stage_manifest"], manifest)
            self.assertIs(joined["encounter_fixture_loaded"], True)
            self.assertIs(joined["encounter_fixture"]["production_migration"], False)
            self.assertEqual(len(joined["faction_checks"]), 12)
            self.assertEqual({c["shard"] for c in joined["faction_checks"]}, {"campaign", "scenery", "encounters"})
            self.assertTrue((output / "12w04-river-relief-airdrop-landscape.png").is_file())
            folder = root / "scenery" / "native-qa"
            path = folder / "qa-report.json"
            good = json.loads(path.read_text(encoding="utf-8"))
            for change in ({"success": False}, {"renderer": "another GPU"}, {"captures": good["captures"][:-1]},
                           {"captures": good["captures"] + good["captures"][:1]}):
                with self.subTest(fields=list(change)), self.assertRaises(ValueError):
                    path.write_text(json.dumps(dict(good, **change)), encoding="utf-8")
                    qa.join(root, output)
            path.write_text(json.dumps(good), encoding="utf-8")
            Image.new("RGB", (1, 1)).save(folder / "stage-36.png")
            with self.assertRaises(ValueError):
                qa.join(root, output)

    def test_identity_and_missing_metadata_are_rejected(self):
        def mutate(good):
            for key, value in (("schema_version", 1), ("schema_version", 3), ("save_version", 1),
                               ("world_id", "old-campaign"), ("world_revision", 2), ("world_revision", True),
                               ("source", "web_canvas"), ("build_revision", "unknown"),
                               ("build_revision", "a" * 39), ("build_revision", "g" * 40),
                               ("build_revision", "b" * 40)):
                yield (key, value), dict(good, **{key: value})
            for key in ("schema_version", "source", "build_revision", "world_id", "world_revision", "save_version"):
                report = copy.deepcopy(good)
                del report[key]
                yield ("missing", key), report
        self.reject_changes(mutate)

    def test_local_consistency_and_expected_ci_revision(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.make_parts(root)
            qa.join(root, root / "joined")
            for expected in ("b" * 40, "short", ""):
                with self.subTest(expected=expected), self.assertRaises(ValueError):
                    qa.join(root, root / "joined", expected)
            for shard in ("campaign", "scenery", "encounters"):
                path = root / shard / "native-qa" / "qa-report.json"
                report = json.loads(path.read_text(encoding="utf-8"))
                path.write_text(json.dumps(dict(report, build_revision="b" * 40)), encoding="utf-8")
            qa.join(root, root / "joined")
            with self.assertRaisesRegex(ValueError, "expected CI source"):
                qa.join(root, root / "joined", "a" * 40)

    def test_fixture_provenance_cannot_claim_player_save_migration(self):
        def mutate(good):
            for key, value in (("file", "wave6-android-save.json"), ("sha256", "0" * 64),
                               ("reference_sha256", "0" * 64), ("kind", "player_save_migration"),
                               ("production_migration", True), ("production_migration", 0)):
                report = copy.deepcopy(good)
                report["encounter_fixture"][key] = value
                yield (key, value), report
            yield "loading path", dict(good, encounter_fixture_loaded=not good["encounter_fixture_loaded"])
        self.reject_changes(mutate)

    def test_actual_actor_evidence_requires_complete_independent_correspondence(self):
        def mutate(good):
            for checks in ([], good["faction_checks"][:-1], good["faction_checks"][:3] + good["faction_checks"][:1]):
                yield "missing or duplicate actor", dict(good, faction_checks=checks)
            for key, value in (("actor_component", "generic_faction_entity"), ("expected_faction", "river_relief"),
                               ("entities", 0), ("entities", True), ("matching", 0),
                               ("human", False), ("stage", "not-captured")):
                report = copy.deepcopy(good)
                report["faction_checks"][0][key] = value
                yield (key, value), report
            report = copy.deepcopy(good)
            report["faction_checks"][1]["matching"] -= 1
            yield "partly missing real Enemy tags", report
        self.reject_changes(mutate)
