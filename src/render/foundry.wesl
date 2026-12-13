import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var metal_sampler: sampler;

// First and last texel centres of each region stay inside the atlas.
// Fixed LOD avoids derivative discontinuities at wrapped strip seams.
fn paint(p: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(atlas, metal_sampler, (p + 0.5) / vec2<f32>(1024.0, 768.0), 0.0).rgb;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let eye = normalize(view.world_position - p);
    let ray = reflect(-eye, normalize(in.world_normal));
    let band = max(0.0, 1.0 - abs(ray.x * 0.8 + ray.y * 0.6 + 0.2) * 2.6);
    let sheen = band * band * vec3<f32>(0.31, 0.49, 0.61);
    let row = in.uv.y;
    let light = in.color.rgb;
    let level = dot(light, vec3<f32>(0.30, 0.55, 0.15));

    if row < -0.5 {
        // Two oblique scales of the same patina conceal the original
        // cell size even in rooms wider than a screen.
        let pos = vec2<f32>(p.x + 0.37*p.y, p.y - 0.37*p.x);
        let metal = paint(fract(pos * 0.076) * 511.0);
        let wear = paint(fract(vec2<f32>(p.x - p.y, p.x + p.y) * 0.036) * 511.0);
        let grain = clamp(0.55 + wear.g * 3.5, 0.6, 1.35);
        if row < -1.5 {
            // Cool reflected skylight in the brushed finish.
            let coat = metal * grain * vec3<f32>(0.87, 0.98, 1.0);
            return vec4<f32>(coat * (1.0 + sheen * grain), 1.0);
        }
        let enamel = vec3<f32>(0.20, 0.34, 0.39) + 0.36 * mix(vec3<f32>(level), light, 0.32);
        return vec4<f32>(metal * grain * (enamel + 0.44 * sheen), 1.0);
    }

    if row > 5.5 {
        let relief = paint(vec2<f32>(512.0 + 511.0 * in.uv.x, 511.0 * (row - 6.0)));
        return vec4<f32>(relief * (0.8 + sheen), 1.0);
    }

    // Full-width horizontal strips in the bottom third of the atlas.
    var y = 512.0 + row * 143.0;
    if row > 3.5 {
        y = 712.0 + (row - 4.0) * 55.0;
    } else if row > 1.5 {
        y = 656.0 + (row - 2.0) * 55.0;
    }
    let metal = paint(vec2<f32>(fract(in.uv.x) * 1023.0, y));
    let fill = vec3<f32>(0.16, 0.25, 0.30);
    let diffuse = fill + mix(vec3<f32>(level), light, 0.5);
    let cool = step(metal.r, metal.b);
    let pulse = 0.89 + 0.11 * sin(globals.time * 2.2);
    let lamp = mix(vec3<f32>(1.0, 0.5, 0.15), vec3<f32>(0.06, 0.91, 0.86) * pulse, cool);
    let emission = lamp * smoothstep(0.52, 0.94, metal.g);
    return vec4<f32>(metal * (diffuse + sheen) + emission, 1.0);
}
