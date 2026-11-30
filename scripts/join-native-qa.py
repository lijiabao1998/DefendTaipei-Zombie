"""Assemble the full ordered capture set from three successful native game processes."""
import argparse
import json
import shutil
from collections import Counter
from pathlib import Path

from PIL import Image


def require(condition, message):
    if not condition:
        raise ValueError(message)


def join(parts, output):
    reports = {
        name: json.loads((parts / name / "native-qa" / "qa-report.json").read_text(encoding="utf-8"))
        for name in ("campaign", "scenery", "encounters")
    }
    manifest = reports["campaign"]["stage_manifest"]
    require(all(report["stage_manifest"] == manifest for report in reports.values()), "Shard manifests differ")
    stages = [name for name, _, _ in manifest]
    require(len(stages) == len(set(stages)) == 89, "Expected 89 distinct canonical stages")
    require(Counter(group for _, _, group in manifest) == {"campaign": 54, "scenery": 21, "encounters": 9, "shared": 5},
            "Unexpected stage partition")
    renderer = reports["campaign"]["renderer"]
    require(renderer and all(report["renderer"] == renderer for report in reports.values()), "Native renderers differ")

    output.mkdir(parents=True, exist_ok=True)
    selected = {}
    for shard, report in reports.items():
        require(report["scope"] == shard and report["success"] is True and report["error"] is None,
                f"{shard} did not complete successfully")
        groups = (shard,) if shard == "encounters" else (shard, "shared")
        expected = [(name, size, group) for name, size, group in manifest if group in groups]
        captures = report["captures"]
        require(report["expected_captures"] == len(expected) and
                [item["stage"] for item in captures] == [name for name, _, _ in expected],
                f"{shard} captures do not match its ordered stages")
        directory = parts / shard / "native-qa"
        require({p.stem for p in directory.glob("*.png")} == {name for name, _, _ in expected},
                f"{shard} screenshot files differ from its report")
        for (name, size, group), item in zip(expected, captures):
            filename = name + ".png"
            require(Path(name).name == name and Path(item["file"]).name == filename and
                    [item["width"], item["height"]] == size, f"{shard}/{name} metadata mismatch")
            source = directory / filename
            with Image.open(source) as image:
                require(image.format == "PNG" and list(image.size) == size, f"{shard}/{name} PNG mismatch")
                image.verify()
            if group == "shared" and shard == "scenery":
                continue
            target = output / filename
            shutil.copyfile(source, target)
            selected[name] = dict(item, file=str(target.resolve()))
        shutil.copyfile(directory / "qa-report.json", output / f"qa-report-{shard}.json")

    result = {
        "success": True, "scope": "full_sharded", "expected_captures": len(stages),
        "source_shards": {name: report["expected_captures"] for name, report in reports.items()},
        "renderer": renderer, "captures": [selected[name] for name in stages],
        "assertions": [f"[{name}] {value}" for name, report in reports.items() for value in report["assertions"]],
        "error": None,
    }
    (output / "qa-report.json").write_text(json.dumps(result, indent=2), encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("parts", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    join(args.parts, args.output)
