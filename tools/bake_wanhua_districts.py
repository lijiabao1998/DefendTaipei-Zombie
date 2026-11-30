"""Bake the offline Wanhua campaign belt from the Web game's ODbL district tiles."""
import argparse
import io
import json
import math
import subprocess
import tarfile
from collections import defaultdict
from pathlib import Path

SOURCE = "b9b0a2736642b37dd45925a4719dfef08b8f36b4"
PREFIX = "public/data/district/"
SIZE = 200
BOUNDS = (-1800, -600, 600, 2800)
CORE = (-555, -497, 555, 497)
MARKET = (-40, 610)


def inside(p, box):
    return box[0] <= p[0] <= box[2] and box[1] <= p[1] <= box[3]


def footprint(p, ring):
    x, y = p
    odd = False
    for (a, b), (c, d) in zip(ring, ring[1:] + ring[:1]):
        if (b > y) != (d > y) and x < (c - a) * (y - b) / (d - b) + a:
            odd = not odd
    return odd


def tile(p):
    return math.floor(p[0] / SIZE), math.floor(p[1] / SIZE)


def point(p):
    return tuple(round(v, 1) for v in p)


def clip(poly, axis, limit, sign):
    out = []
    for a, b in zip(poly[-1:] + poly[:-1], poly):
        ai = (a[axis] - limit) * sign >= 0
        bi = (b[axis] - limit) * sign >= 0
        if ai != bi:
            t = (limit - a[axis]) / (b[axis] - a[axis])
            out.append(point((a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]))))
        if bi:
            out.append(point(b))
    return out


def main(repo, dest):
    def git(*args):
        return subprocess.check_output(["git", "-C", repo, *args])
    index = json.loads(git("show", SOURCE + ":" + PREFIX + "index.json"))
    assert index["T"] == SIZE
    # Read neighbouring owners too: the source assigns whole ways to tiles.
    keys = [k for k in index["tiles"] if -11 <= int(k.split("_")[0]) <= 4
            and -5 <= int(k.split("_")[1]) <= 15]
    archive = git("archive", SOURCE, *(PREFIX + k + ".json" for k in sorted(keys)))
    tiles = defaultdict(lambda: {"b": [], "r": [], "p": []})
    unique_roads, unique_buildings = set(), set()
    bx = list(range(BOUNDS[0], BOUNDS[2]+1, SIZE))
    bz = list(range(BOUNDS[1], BOUNDS[3]+1, SIZE))

    def road(a, b, kind, name):
        if a == b:
            return
        ts = {0, 1}
        for i, bounds in enumerate(([*bx, CORE[0], CORE[2]], [*bz, CORE[1], CORE[3]])):
            if a[i] != b[i]:
                ts.update(t for v in bounds if 0 < (t := (v-a[i])/(b[i]-a[i])) < 1)
        ts = sorted(ts)
        def at(t):
            return point((a[0]+(b[0]-a[0])*t, a[1]+(b[1]-a[1])*t))
        for s, t in zip(ts, ts[1:]):
            mid, u, v = at((s+t)/2), at(s), at(t)
            if u == v or inside(mid, CORE) or not inside(mid, BOUNDS):
                continue
            key = (min(u, v), max(u, v))
            if key not in unique_roads:
                unique_roads.add(key)
                tiles[tile(mid)]["r"].append([u, v, kind, name])

    pack = tarfile.open(fileobj=io.BytesIO(archive))
    for member in pack:
        if not member.isfile():
            continue
        data = json.load(pack.extractfile(member))
        for b in data["b"]:
            p = [point(v) for v in b["p"]]
            if p and p[-1] == p[0]:
                p.pop()
            if len(p) < 3 or not all(inside(v, BOUNDS) for v in p) or any(inside(v, CORE) for v in p):
                continue
            key = tuple(sorted(p))
            if key in unique_buildings or any(footprint((MARKET[0]+dx, MARKET[1]+dz), p)
                                               for dx in (-4, 0, 4) for dz in (-4, 0, 4)):
                continue
            unique_buildings.add(key)
            center = tuple(sum(v[i] for v in p) / len(p) for i in (0, 1))
            tiles[tile(center)]["b"].append([min(24, max(1, b.get("l", 3))), p])
        for r in data["r"]:
            for a, b in zip(r["p"], r["p"][1:]):
                road(a, b, r["t"], r.get("n", ""))

    for park in index["park"]:
        poly = park["p"]
        if len(poly) < 3:
            continue
        border = [min(p[0] for p in poly), min(p[1] for p in poly),
                  max(p[0] for p in poly), max(p[1] for p in poly)]
        # Split polygons at the core and tile seams. Only the owning tile draws them.
        xs = sorted(set(bx + [CORE[0], CORE[2]]))
        zs = sorted(set(bz + [CORE[1], CORE[3]]))
        for x, x1 in zip(xs, xs[1:]):
            if border[2] <= x or border[0] >= x1:
                continue
            for z, z1 in zip(zs, zs[1:]):
                mid = ((x+x1)/2, (z+z1)/2)
                if inside(mid, CORE) or border[3] <= z or border[1] >= z1:
                    continue
                p = clip(clip(clip(clip(poly, 0, x, 1), 0, x1, -1), 1, z, 1), 1, z1, -1)
                if len(set(p)) >= 3:
                    tiles[tile(mid)]["p"].append(p)
    output = [[x, z, d["b"], d["r"], d["p"]] for (x, z), d in sorted(tiles.items())]
    dest.write_text(json.dumps(output, ensure_ascii=False, separators=(",", ":"))+"\n", encoding="utf-8")
    print(len(output), "tiles;", len(unique_buildings), "buildings;", len(unique_roads), "road segments")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("web_checkout")
    args.add_argument("output", type=Path)
    paths = args.parse_args()
    main(paths.web_checkout, paths.output)
