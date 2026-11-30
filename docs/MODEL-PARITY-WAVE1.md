# First-wave model alignment

The visual reference is **Defend Taipei Web v24.42.0**, commit
[`b9b0a2736642b37dd45925a4719dfef08b8f36b4`](https://github.com/lijiabao1998/defendtaipei/tree/b9b0a2736642b37dd45925a4719dfef08b8f36b4).
The native starting point is Android
[`6dbfd691cd5c82ffd375da20711533596cd52102`](https://github.com/lijiabao1998/DefendTaipei-Android/tree/6dbfd691cd5c82ffd375da20711533596cd52102).
This first Zombie milestone establishes its own runnable native foundation and
brings specific inherited models closer to that pinned Web source. It does not
establish a finished zombie campaign or complete visual equivalence between
Three.js and Bevy.

## Characters and held objects

Primary sources:

- [Human rig and profession outfits](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/npc/human.ts), especially `makeRig` and `setWeapon`.
- [Shared primitive/material kit](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/packages/character-rig/src/kit.ts), including `Parts`, `pickFabrics`, and `SKIN`.
- [Fabric definitions](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/packages/character-rig/src/fabric.ts), `SPEC`.
- [Shared body dimensions](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/packages/character-rig/src/motion.ts), `bodyDims`.
- [Firearm models and material](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/npc/firearms.ts), `gunModel` and `gunMat`.
- Three.js r170 [LatheGeometry](https://github.com/mrdoob/three.js/blob/r170/src/geometries/LatheGeometry.js), [CapsuleGeometry](https://github.com/mrdoob/three.js/blob/r170/src/geometries/CapsuleGeometry.js), and [Color](https://github.com/mrdoob/three.js/blob/r170/src/math/Color.js).

### Already retained by the native foundation

The faceless mannequin uses the source's joint hierarchy, egg-head profile,
0.45/0.43 m male thigh/shin lengths, 0.95 female leg multiplier, joint offsets,
profession colours and distinctive office/student/courier/nurse/technician
accessories. These have not been replaced with a new art style. The underlying
primitive placement order remains scale, rotate X/Y/Z, then translate. Both
playable genders use the same rig and outfit generator as their cached portraits.

### Corrections in this milestone

| Model property | Prior native behavior | Corrected behavior |
| --- | --- | --- |
| Held bat | Thin generic box | Source tapered 0.85 m cylinder with an eight-sided cross-section and original grip offset |
| Held pipe | Thin generic box | Source 0.9 m cylindrical pipe at its original grip offset |
| Held hammer | Generic long box | Separate 0.34 m wooden handle and 0.16 m wide metal head |
| Held knife | Single enlarged slab | Separate source blade and handle, with their original dimensions and colours |
| Tool grip | Every object reset to a quarter-turn each animation frame | Bat, pipe and hammer retain the Web's additional 0.3 rad forward tilt, including movement and death poses |
| Muzzle flash ownership | Every held mesh could allocate a flash entity | Only firearms allocate the muzzle flash |
| Garment material | One roughness value for all cloth, boots and equipment | Source selection of cotton, denim, plaid, leather and gear, merged per joint and family |
| Garment roughness | Uniform 0.88 | Cotton 0.90, denim 0.82, plaid 0.88, leather 0.45, gear 0.85 |
| Firearm surface | Roughness 0.50 / metalness 0.30 | Source `gunMat`: roughness 0.55 / metalness 0.35; hand tools retain their separate 0.50 / 0.30 material |
| Head/torso lighting normals | Generic triangle-area smoothing, including a visible seam risk | Three.js profile-derived lathe normals, including both sides of the wrap seam and open jacket profiles |
| Finger/shoe capsules | Three intervals per half-cap | Three.js `Path.getPoints` arc sampling: six intervals for source `capSegments = 3` |
| White shoe detail | Threshold evaluated on encoded sRGB bytes | Source `Color.getHSL` threshold evaluated in linear working colour |
| Female office/student skirt shell | Source descending lathe profile produced inward-facing triangles, hiding the outer shell | Only the skirt primitive reverses triangle winding and normals; the original vertices, profile, dimensions, placement and pleats remain intact |
| Female office briefcase in rest/ordinary idle | Original hand attachment intersects the skirt and left thigh | The unarmed carrying shoulder has a minimum outward Z angle of 0.15 rad; the hand, handle and case move together, preserving their original local geometry |

The hand-tool corrections affect presentation, not damage, range, carried weight,
inventory identity or combat collision. Source garment grouping can produce more
material batches than the former one-material-per-joint approximation; it is not
a measured performance improvement. The skin, fabric, gun and hand-tool material
constructors are shared by gameplay and the model-verification gallery.

The skirt correction intentionally fixes an original Web asset defect. In the
first actual native gallery, the office skirt shell was missing and the student
skirt showed disconnected pleat strips over the trouser legs. Executing the
original descending profile with Three.js r170 confirmed inward-facing winding.
The native correction flips that skirt primitive's faces and normals without
enabling double-sided materials or changing other lathes. Preserving the source
silhouette does not require preserving its incorrect surface orientation; this
deliberate correction is not a claim of pixel parity with the original defect.

Once the skirt exterior was visible, the office woman's case showed a grey
triangle from the skirt crossing its side. Testing the actual source triangles
through the shoulder/elbow/hand hierarchy confirmed a real surface intersection,
not merely overlapping bounding boxes or a camera occlusion. The case remains
0.08 × 0.28 × 0.36 m at hand-local `(0, -0.2, 0)`, and its handle stays at
`(0, -0.05, 0)`. A minimum 0.15 rad (about 8.6°) left-shoulder outward angle
moves the hand and case together without shrinking the skirt or separating the
handle from the hand. The model rest pose, cached portrait and runtime idle
share that correction. This deliberately fixes another source asset defect;
it does not preserve the source's intersecting pose or claim pixel equivalence.

The runtime correction is limited to the unarmed female office role in ordinary
idle. It skips riding and dismount blending, hurt, melee actions, and the active
or fading aim/carry/crouch layers. Other roles, soldiers and equipped-weapon
poses retain their original shoulder angles. Walking, running, crouching,
combat and death have not gained general clothing/attachment collision
avoidance. The original male office rest pose also has a small case/thigh
intersection; this narrowly scoped correction does not change that model.

### Character presentation boundaries

Fabric family selection and roughness are aligned. The Web's canvas-generated
weave normal maps, random wear maps and plaid colour texture remain unported.
The Web skin's separate sheen lobe is not reproduced by the native standard
material; its base roughness and clearcoat parameters are retained. Three.js and
Bevy tone mapping, exposure, lighting and normal interpolation can still produce
different pixels. Fine detail remains merged into the native rig rather than
using the Web's separate distance-hidden detail objects. Animation retains the
native implemented gait/combat layers; this work does not claim every Web
melee, carrying, vaulting or other animation state.

## Vehicle geometry

The source builders are Web
[`src/systems/drive.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/systems/drive.ts)
and [`src/systems/armor.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/systems/armor.ts).
The vehicle reference fixture is generated by executing those original builders
with Three.js 0.170.0. It records transformed source vertices rather than taking
expected values from the Rust implementation. See
[`tools/generate_model_reference.cjs`](../tools/generate_model_reference.cjs)
and [`game/tests/fixtures/model-reference.json`](../game/tests/fixtures/model-reference.json).

The scoped comparisons include scooter front shields, bicycle frames and forks,
motorcycle fork/handlebar/exhaust, van cabin and windshield, the garbage-truck
cab and front windshield, and armored-vehicle bows/windshield. Armor is authored
along the Web's +X forward axis; the native +Z conversion is `(-z, y, x)`.
The reference fixture does not measure pixel, canvas-label, material or lighting
equivalence. Existing source differences between static parked scenery and the
driveable fleet remain as documented in [GROUND-VEHICLES-WAVE5.md](GROUND-VEHICLES-WAVE5.md).

## Streets and buildings

The imported native scene retains the existing Wanhua road/building data,
district geometry, facades, commercial fronts, road markings, city light pool,
interiors and original save identities. First-wave character and vehicle model
changes do not relocate doors or fixtures, rebuild the city layout, or change
the saved district identities. The earlier native visual adaptations remain
described in [exterior wave 1](WANHUA-EXTERIOR-WAVE1.md),
[commercial wave 2](WANHUA-COMMERCIAL-WAVE2.md),
[street wave 3](WANHUA-STREETS-WAVE3.md),
[lighting wave 4](WANHUA-LIGHTING-WAVE4.md) and
[street-detail wave 5](WANHUA-STREET-DETAIL-WAVE5.md).

Native deterministic furnishing/prop placement and renderer-specific city
lighting remain bounded adaptations of the Web scene. The original source's
interleaved random placement is not asserted to match every object position.
Outer district geometry and upper-floor presentation also retain the inherited
native scope. A character/vehicle gallery alone does not verify complete scene
parity, night visibility, cutaway behavior, or physical-phone performance.

The later Android [PR #29](https://github.com/lijiabao1998/DefendTaipei-Android/pull/29)
includes broader lighting, shadows, resolution-policy and interior-range changes.
It is not imported into this first-wave model baseline. Its renderer and device
costs require their own review, as recorded in [MIGRATION-WAVE1.md](MIGRATION-WAVE1.md).

## Verification scope

The targeted character regressions check source hand-tool bounds and distinct
colours, garment material ownership, grip angle through animation, the linear
shoe threshold, executed Three.js head-normal reference samples, wrap-seam
continuity, and source capsule sampling. The head-normal and capsule expected
values were independently evaluated with Three.js r170. Vehicle regressions use
the executed-Web fixture described above.

The skirt regression independently checks the two source waist-to-hem profiles,
unchanged vertex/index counts, outward geometric face winding and outward
lighting normals. Both office and student lengths are covered; the source's
inward shell fails the orientation checks.

The briefcase regressions use the production merged cloth triangles and their
joint transforms. They detect the original case/body surface intersection and
reject it in the corrected rest pose, while independently checking the original
case/handle bounds and hand attachment. They also run the actual `animate_rigs`
system for 900 frames each with two animation seeds, sampling startup and several
breathing cycles; the uncorrected shoulder reproduces the defect and the corrected
idle must remain clear. Separate checks exercise the unchanged role, weapon,
movement, combat and riding/pose-transition exclusions. These are scoped geometry
checks, not a guarantee that every animation frame or accessory is collision-free.

Use the current revision's test logs and model-gallery/native-QA artifacts for
observed results. This document defines the comparisons and limitations; it is
not evidence that a particular build, Android emulator run or physical-phone
test completed successfully.
