"""Assemble the full ordered capture set from three successful native game processes."""
import argparse
import hashlib
import json
import re
import shutil
from collections import Counter
from pathlib import Path

from PIL import Image

IDENTITY = {
    "schema_version": 2,
    "source": "bevy_offscreen_gameplay_qa",
    "world_id": "wanhua-outbreak-v1",
    "world_revision": 1,
    "save_version": 2,
}
FACTION_ACTORS = {
    "Player": "mutual_aid",
    "Enemy": "cordon_militia",
    "RemnantMan": "street_watch",
    "LiaisonMan": "river_relief",
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fixture_metadata():
    directory = Path(__file__).resolve().parents[1] / "game" / "tests" / "fixtures"
    provenance = json.loads((directory / "outbreak-qa-save-v2.provenance.json").read_text(encoding="utf-8"))
    require(provenance["fixture_file"] == "outbreak-qa-save-v2.json" and
            provenance["source_file"] == "wave6-android-save.json", "Unexpected encounter fixture provenance")
    for name, digest in ((provenance["fixture_file"], provenance["fixture_sha256"]),
                         (provenance["source_file"], provenance["source_sha256"])):
        require(hashlib.sha256((directory / name).read_bytes()).hexdigest() == digest,
                f"Checked-in fixture hash mismatch: {name}")
    return {
        "file": provenance["fixture_file"],
        "sha256": provenance["fixture_sha256"],
        "provenance_file": "outbreak-qa-save-v2.provenance.json",
        "reference_sha256": provenance["source_sha256"],
        "kind": "mechanical_reference_qa_setup",
        "production_migration": False,
    }


def valid_revision(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-fA-F]{40}", value) is not None


def check_identity(reports, expected_build_revision):
    if expected_build_revision is not None:
        require(valid_revision(expected_build_revision), "Expected build revision must be a full 40-hex SHA")
    fixture = fixture_metadata()
    for shard, report in reports.items():
        for key, value in IDENTITY.items():
            require(type(report.get(key)) is type(value) and report.get(key) == value,
                    f"{shard} {key} does not identify the current Outbreak QA renderer")
        require(valid_revision(report.get("build_revision")), f"{shard} has no valid compiled build revision")
        require(report.get("encounter_fixture") == fixture and
                report["encounter_fixture"].get("production_migration") is False,
                f"{shard} encounter fixture provenance differs or claims a production migration")
        require(report.get("encounter_fixture_loaded") is (shard == "encounters"),
                f"{shard} does not report the correct Outbreak fixture loading path")
    revision = reports["campaign"]["build_revision"]
    require(all(report["build_revision"] == revision for report in reports.values()), "Shard build revisions differ")
    require(expected_build_revision is None or revision == expected_build_revision,
            "Compiled build revision does not match the expected CI source")
    return dict(IDENTITY, build_revision=revision, encounter_fixture=fixture)


def check_factions(shard, report, stages):
    checks = report.get("faction_checks")
    require(isinstance(checks, list) and len(checks) == len(FACTION_ACTORS),
            f"{shard} must verify all four production actor components")
    require(all(isinstance(item, dict) for item in checks), f"{shard} has malformed faction evidence")
    require(Counter(item.get("actor_component") for item in checks) == Counter(FACTION_ACTORS.keys()),
            f"{shard} faction evidence has missing, duplicate or unknown actor components")
    for item in checks:
        actor = item["actor_component"]
        require(item.get("expected_faction") == FACTION_ACTORS[actor] and
                item.get("stage") in stages and item.get("human") is True and
                type(item.get("entities")) is int and item["entities"] > 0 and
                type(item.get("matching")) is int and item["matching"] == item["entities"],
                f"{shard}/{actor} does not prove the actual human actors have the correct faction")


def join(parts, output, expected_build_revision=None):
    reports = {
        name: json.loads((parts / name / "native-qa" / "qa-report.json").read_text(encoding="utf-8"))
        for name in ("campaign", "scenery", "encounters")
    }
    identity = check_identity(reports, expected_build_revision)
    manifest = reports["campaign"]["stage_manifest"]
    require(all(report["stage_manifest"] == manifest for report in reports.values()), "Shard manifests differ")
    stages = [name for name, _, _ in manifest]
    require(len(stages) == len(set(stages)) == 104, "Expected 104 distinct canonical stages")
    require(Counter(group for _, _, group in manifest) == {"campaign": 57, "scenery": 33, "encounters": 9, "shared": 5},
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
        check_factions(shard, report, {name for name, _, _ in expected})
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
        **identity,
        "success": True, "scope": "full_sharded", "expected_captures": len(stages),
        "stage_manifest": manifest,
        "encounter_fixture_loaded": True,
        "faction_checks": [dict(value, shard=name) for name, report in reports.items()
                           for value in report["faction_checks"]],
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
    parser.add_argument("--expected-build-revision", help="Require the compiled 40-hex revision to match the CI source")
    args = parser.parse_args()
    join(args.parts, args.output, args.expected_build_revision)
