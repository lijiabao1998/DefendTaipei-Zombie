// Execute the pinned Web builders with real three.js geometry; canvas labels are
// geometry-only placeholders. This does not compare lighting, textures or pixels.
// Usage: node tools/generate_model_reference.cjs WEB_ROOT [THREE_ROOT]
// THREE_ROOT defaults to WEB_ROOT/node_modules/three and must be three.js 0.170.0.
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const { execFileSync } = require('node:child_process');
const { stripTypeScriptTypes } = require('node:module');
const { pathToFileURL } = require('node:url');

async function main() {
  const root = process.argv[2];
  if (!root) throw new Error('A pinned Web checkout is required.');
  const commit = 'b9b0a2736642b37dd45925a4719dfef08b8f36b4';
  const actual = execFileSync('git', ['-C', root, 'rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
  if (actual !== commit) throw new Error(`Wrong Web reference commit: ${actual}`);
  const threeRoot = path.resolve(process.argv[3] || path.join(root, 'node_modules/three'));
  const threeVersion = JSON.parse(fs.readFileSync(path.join(threeRoot, 'package.json'), 'utf8')).version;
  if (threeVersion !== '0.170.0') throw new Error(`Expected three.js 0.170.0, got ${threeVersion}`);
  const THREE = await import(pathToFileURL(path.join(threeRoot, 'build/three.module.js')).href);
  const { mergeGeometries } = await import(pathToFileURL(path.join(threeRoot, 'examples/jsm/utils/BufferGeometryUtils.js')).href);
  const document = {
    createElement(tag) {
      if (tag !== 'canvas') throw new Error(`Unexpected DOM dependency: ${tag}`);
      return { getContext: () => ({ fillRect() {}, fillText() {} }) };
    },
  };
  const files = {};
  function source(file) {
    const text = fs.readFileSync(path.join(root, file), 'utf8');
    files[file] = crypto.createHash('sha256').update(text).digest('hex');
    return stripTypeScriptTypes(text.replace(/^import[^\n]*\n/gm, '').replace(/\bexport /g, ''), { mode: 'transform' });
  }
  // Retain part boundaries from the actual merge input for precise bow checks.
  const merge = parts => {
    const merged = mergeGeometries(parts);
    merged.userData.sourceParts = parts;
    return merged;
  };
  const armor = new Function('THREE', 'tr', 'document', 'mergeGeometries',
    source('src/systems/armor.ts') + ';return {makeMesh};')
    (THREE, (_zh, en) => en, document, merge);
  const drive = new Function('THREE', 'tr', 'document', 'HELI_NAME',
    source('src/systems/drive.ts') + ';return {SPEC,scooterModel,motoModel,bikeModel,carModel};')
    (THREE, (_zh, en) => en, document, { uh60: 'UH-60' });
  const round = value => Number(value.toFixed(8));
  function uniquePoints(points) {
    return [...new Map(points.map(point => {
      const rounded = point.map(round);
      return [JSON.stringify(rounded), rounded];
    })).values()].sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
  }
  function vertices(geometry, matrix, armorAxes = false) {
    const positions = geometry.getAttribute('position');
    const result = [];
    for (let i = 0; i < positions.count; i++) {
      const v = new THREE.Vector3().fromBufferAttribute(positions, i);
      if (matrix) v.applyMatrix4(matrix);
      result.push(armorAxes ? [-v.z, v.y, v.x] : [v.x, v.y, v.z]);
    }
    return uniquePoints(result);
  }
  function boxes(model) {
    const result = [];
    model.g.updateMatrixWorld(true);
    model.g.traverse(node => {
      if (node.geometry?.type === 'BoxGeometry') result.push(node);
    });
    return result;
  }
  const parts = [];
  function select(kind, name, model, dimensions) {
    const matches = boxes(model).filter(node => {
      const p = node.geometry.parameters;
      return [p.width, p.height, p.depth].every((n, i) => Math.abs(n - dimensions[i]) < 1e-7);
    });
    if (matches.length !== 1) throw new Error(`${kind}/${name}: found ${matches.length} matching boxes`);
    const node = matches[0];
    parts.push({ kind, name, source_file: 'src/systems/drive.ts',
      source_dimensions: dimensions, points: vertices(node.geometry, node.matrixWorld) });
  }
  for (const kind of ['scooter', 'escooter', 'delivery']) {
    const model = drive.scooterModel(kind, () => 0.8);
    select(kind, 'sloped_front_shield', model, [0.32, 0.6, 0.18]);
    select(kind, 'front_hook', model, [0.04, 0.12, 0.02]);
  }
  for (const kind of ['ubike', 'basket']) {
    const model = drive.bikeModel(kind, () => 0.8);
    select(kind, 'sloped_frame_tube', model, [0.05, 0.05, 0.85]);
    select(kind, 'sloped_front_fork', model, [0.05, 0.55, 0.05]);
    select(kind, 'handlebar', model, [0.55, 0.04, 0.04]);
    select(kind, 'seat', model, [0.2, 0.06, 0.26]);
    select(kind, 'basket', model, kind === 'ubike' ? [0.36, 0.22, 0.28] : [0.36, 0.24, 0.3]);
  }
  const moto = drive.motoModel(() => 0.8);
  select('moto', 'sloped_front_fork', moto, [0.05, 0.6, 0.05]);
  select('moto', 'handlebar', moto, [0.7, 0.04, 0.04]);
  select('moto', 'exhaust', moto, [0.06, 0.06, 0.9]);
  const van = drive.carModel('van', () => 0.8);
  select('van', 'sloped_windshield', van, [drive.SPEC.van.W * 0.92, 0.6, 0.05]);
  select('van', 'long_cabin', van, [drive.SPEC.van.W, 1.55, drive.SPEC.van.L * 0.88]);
  const garbage = drive.carModel('garbage', () => 0.8);
  select('garbage', 'front_cab', garbage, [drive.SPEC.garbage.W, 1.7, 1.8]);
  select('garbage', 'front_windshield', garbage, [drive.SPEC.garbage.W * 0.9, 0.6, 0.04]);
  const garbageGlass = boxes(garbage).filter(node => node.material.color.getHex() === 0x1e2a30);
  if (garbageGlass.length !== 1) throw new Error('Garbage reference must have only its front windshield');
  for (const kind of ['zbd05', 'ztd05', 'zbl08']) {
    const model = armor.makeMesh(kind);
    const bow = model.g.children[0].geometry.userData.sourceParts[1];
    parts.push({ kind, name: 'sloped_bow', source_file: 'src/systems/armor.ts',
      points: vertices(bow, null, true) });
  }
  const mengshi = armor.makeMesh('mengshi');
  const windshield = mengshi.g.children[1].geometry.userData.sourceParts[0];
  parts.push({ kind: 'mengshi', name: 'sloped_windshield', source_file: 'src/systems/armor.ts',
    points: vertices(windshield, null, true) });
  const result = {
    source: `lijiabao1998/defendtaipei@${commit}`,
    three_version: threeVersion,
    files,
    method: 'Original TypeScript builders executed with real three.js geometry. Canvas drawing is stubbed; no image/material parity is measured. Civilian +Z forward is unchanged; armor +X forward is rotated to native +Z as (-z,y,x). Unique transformed primitive vertices are recorded, independent of Rust output.',
    parts,
    garbage_glass: {
      meshes: garbageGlass.length,
      points: vertices(garbageGlass[0].geometry, garbageGlass[0].matrixWorld),
    },
  };
  fs.writeFileSync(path.resolve(__dirname, '../game/tests/fixtures/model-reference.json'), JSON.stringify(result, null, 2) + '\n');
  console.log(`${parts.length} Web model components across ${new Set(parts.map(part => part.kind)).size} vehicle kinds`);
}
main().catch(error => { console.error(error); process.exitCode = 1; });
