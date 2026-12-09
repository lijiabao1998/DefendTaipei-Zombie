import bevy_pbr::{
    render::{
        pbr_types,
        pbr_functions::alpha_discard,
        pbr_fragment::pbr_input_from_standard_material,
    },
    decal::clustered::apply_decals,
};

@if(PREPASS_PIPELINE)
import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    deferred::functions::deferred_output,
};
@else
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

@if(MESHLET_MESH_MATERIAL_PASS)
import bevy_pbr::meshlet::visibility_buffer_resolve::resolve_vertex_output;

@if(MATERIAL_OIT_ENABLED)
import bevy_core_pipeline::oit::draw::oit_draw;

@if(FORWARD_DECAL)
import bevy_pbr::decal::forward::get_forward_decal_info;

struct OcclusionCutawayUniform {
    // xyz = player focus point (ground + 1.1 m), w = cutaway cylinder radius (0 = off).
    player_radius: vec4<f32>,
    // xyz = normalized camera look-from offset, w = minimum world Y to cut (0.35 m keeps ground solid).
    cam_dir_miny: vec4<f32>,
    // x = glow of the painted wall windows that are lit tonight (0 = none; walls only).
    lit_windows: vec4<f32>,
}

// PCG hash; integer so a phone GPU gives the same pattern as a desktop one.
fn lit_pcg(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn lit_rnd(seed: u32, k: u32) -> f32 {
    return f32(lit_pcg(seed ^ lit_pcg(k)) >> 8u) / 16777216.0;
}

// The Web's v24.32 lit windows: one painted window per wall tile (u: a 3.2 m
// bay, v: a storey), glass at (66, 52, 124, 96) / 256. A fifth of them are lit
// at night while there is power: a bulb's yellow, a tube's white, now and then
// a television's blue, some behind a curtain or a blind, iron bars across.
fn lit_window(uv: vec2<f32>, world: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    if abs(normal.y) > 0.5 {
        return vec3(0.0);
    }
    let f = fract(uv);
    let g = (f - vec2(66.0, 52.0) / 256.0) / (vec2(124.0, 96.0) / 256.0);
    if any(g < vec2(0.0)) || any(g > vec2(1.0)) {
        return vec3(0.0);
    }
    // which wall: its facing and its plane, so neighbouring walls differ
    let n = normalize(normal.xz);
    let plane = i32(round(dot(world.xz, n) * 2.0));
    let facing = i32(round(atan2(n.y, n.x) * 1.2732395));
    let tile = vec2<i32>(floor(uv));
    let seed = lit_pcg(bitcast<u32>(tile.x) ^ lit_pcg(bitcast<u32>(tile.y) ^ lit_pcg(bitcast<u32>(plane * 8 + facing))));
    if lit_rnd(seed, 1u) > 0.2 {
        return vec3(0.0);
    }
    let k = lit_rnd(seed, 2u);
    var col = vec3(0.3231, 0.4793, 0.8070); // #9ab8e8
    if k < 0.5 {
        col = vec3(1.0, 0.6939, 0.3515); // #ffd9a0
    } else if k < 0.88 {
        col = vec3(0.7913, 0.9047, 0.8550); // #e6f4ee
    }
    let alpha = 0.55 + lit_rnd(seed, 3u) * 0.45;
    var light = col * pow(alpha, 2.2);
    let curtain = lit_rnd(seed, 4u);
    let cover = 0.3 + lit_rnd(seed, 5u) * 0.3;
    if (curtain < 0.35 && g.x < cover) || (curtain >= 0.35 && curtain < 0.55 && g.y < cover) {
        light = light * 0.16;
    }
    // the frame between the two panes and the transom
    if abs(g.x - 0.5) < 0.017 || abs(g.y - 0.45) < 0.011 {
        light = vec3(0.0);
    }
    return light;
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> cutaway: OcclusionCutawayUniform;

@fragment
fn fragment(
@if(MESHLET_MESH_MATERIAL_PASS)
    @builtin(position) frag_coord: vec4<f32>,
@if(!MESHLET_MESH_MATERIAL_PASS)
    vertex_output: VertexOutput,
@if(!MESHLET_MESH_MATERIAL_PASS)
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
@if(MESHLET_MESH_MATERIAL_PASS)
    let vertex_output = resolve_vertex_output(frag_coord);
@if(MESHLET_MESH_MATERIAL_PASS)
    let is_front = true;

    var in = vertex_output;

@if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

@if(FORWARD_DECAL)
    let forward_decal_info = get_forward_decal_info(in);
@if(FORWARD_DECAL)
    in.world_position = forward_decal_info.world_position;
@if(FORWARD_DECAL)
    in.uv = forward_decal_info.uv;

    var pbr_input = pbr_input_from_standard_material(in, is_front);

    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color
    );

@if(!PREPASS_PIPELINE) {
    let occ_r_max = cutaway.player_radius.w;
    if occ_r_max > 0.01 && in.world_position.y > cutaway.cam_dir_miny.w {
        let occ_d = in.world_position.xyz - cutaway.player_radius.xyz;
        let occ_a = dot(occ_d, cutaway.cam_dir_miny.xyz);
        if occ_a > 0.9 {
            let occ_r = length(occ_d - cutaway.cam_dir_miny.xyz * occ_a);
            if occ_r < occ_r_max {
                let occ_e = smoothstep(occ_r_max * 0.7, occ_r_max, occ_r);
                let px = u32(floor(in.position.x));
                let py = u32(floor(in.position.y));
                let bayer = f32(((px & 1u) ^ (py & 1u)) * 2u + (px & 1u)) * 0.25 + 0.125;
                if occ_e < 0.08 || occ_e < bayer {
                    discard;
                }
            }
        }
    }
}

    apply_decals(&pbr_input);

@if(PREPASS_PIPELINE)
    let out = deferred_output(in, pbr_input);
@if(!PREPASS_PIPELINE)
    var out: FragmentOutput;
@if(!PREPASS_PIPELINE)
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        out.color = apply_pbr_lighting(pbr_input);
    } else {
        out.color = pbr_input.material.base_color;
    }

@if(!PREPASS_PIPELINE && VERTEX_UVS_A) {
    if cutaway.lit_windows.x > 0.0 {
        let lit = lit_window(in.uv, in.world_position.xyz, in.world_normal);
        out.color = vec4(out.color.rgb + lit * cutaway.lit_windows.x, out.color.a);
    }
}

@if(!PREPASS_PIPELINE)
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);

@if(MATERIAL_OIT_ENABLED) {
    let alpha_mode = pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
    if alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_BLEND {
        oit_draw(in.position, vec4(out.color.rgb * out.color.a, out.color.a));
        discard;
    }
    if alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_PREMULTIPLIED
        || alpha_mode == pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_ADD {
        oit_draw(in.position, out.color);
        discard;
    }
}

@if(FORWARD_DECAL)
    out.color.a = min(forward_decal_info.alpha, out.color.a);

    return out;
}
