"""The full native gate must reject missing stages, failed runs and mismatched images."""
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
    def test_membership_order_success_and_pngs(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            groups = ["shared"] * 5 + ["campaign"] * 31 + ["scenery"] * 21 + ["campaign"] * 23 + ["encounters"] * 9
            manifest = [[f"stage-{i}", [2, 1], group] for i, group in enumerate(groups)]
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
                report = dict(scope=shard, success=True, error=None, stage_manifest=manifest,
                              captures=captures, expected_captures=len(captures), renderer="Vulkan",
                              assertions=["checked"])
                (folder / "qa-report.json").write_text(json.dumps(report), encoding="utf-8")
            output = root / "joined"
            qa.join(root, output)
            joined = json.loads((output / "qa-report.json").read_text(encoding="utf-8"))
            self.assertEqual([c["stage"] for c in joined["captures"]], [item[0] for item in manifest])
            self.assertEqual(joined["source_shards"], {"campaign": 59, "scenery": 26, "encounters": 9})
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
