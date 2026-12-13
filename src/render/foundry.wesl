import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var metal_sampler: sampler;

// Sample between texel centres, including at the joins of wrapped strips.
fn paint(p: vec2<f32>) -> vec3<f32> {
    return textureSampleLevel(atlas, metal_sampler, (p + 0.5) / 1024.0, 0.0).rgb;
}

fn brushwork(point: vec2<f32>) -> vec3<f32> {
    return paint(abs(fract(point * 0.5) * 2.0 - 1.0) * 511.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let eye = normalize(view.world_position - p);
    let ray = reflect(-eye, normalize(in.world_normal));
    let row = in.uv.y;
    let light = in.color.rgb;
    let level = dot(light, vec3<f32>(0.30, 0.55, 0.15));
    let band = max(0.0, 1.0 - abs(ray.x * 0.8 + ray.y * 0.6 + 0.2) * 2.6);
    let sheen = band * band * vec3<f32>(0.29, 0.52, 0.62);

    if row < -0.5 {
        // Put the long painted strokes in world space. A second, smaller
        // brush breaks the edge of the skylight into soft, uneven bands.
        let pos = vec2<f32>(p.x + 0.31 * p.y, p.y - 0.31 * p.x);
        let undercoat = brushwork(vec2<f32>(p.x - p.y, p.x + p.y) * 0.046);
        let metal = brushwork(pos * 0.107 + undercoat.rb * 0.12);
        let tone = clamp(0.62 + undercoat.g * 4.7, 0.63, 1.34);
        if row < -1.5 {
            let rim = dot(ray.xy, vec2<f32>(0.85, 0.43)) - metal.g + 0.22;
            let edge_distance = abs(rim + (undercoat.g - 0.08) * 1.3);
            let window = 1.0 - smoothstep(0.055, 0.20, edge_distance);
            let reflection = vec3<f32>(0.018, 0.049, 0.061) * window * tone;
            let coat = metal * vec3<f32>(1.20, 1.05, 0.97) * tone;
            return vec4<f32>(coat * (1.0 + 0.75 * sheen) + reflection, 1.0);
        }
        return vec4<f32>(metal * tone * (0.24 + 0.46 * level + sheen * 0.42), 1.0);
    }

    // A faint travelling pressure wave on each recessed diaphragm. A
    // dormant interval keeps neighbouring speakers from pulsing in unison.
    if row > 5.5 && row < 7.5 {
        let offset = floor((in.uv.x + 0.25) * 0.5);
        let uv = in.uv - vec2<f32>(offset * 2.0, 6.0);
        let relief = paint(vec2<f32>(512.0, 0.0) + 511.0 * uv);
        let r = length(uv - 0.5) * 2.0;
        let pulse = fract(globals.time * 0.24 + offset * 0.149) * 2.8;
        let wake = max(0.0, 1.0 - abs(pulse - r) * 8.0);
        let surround = 1.0 - smoothstep(0.004, 0.024, abs(r - 0.72));
        let signal = vec3<f32>(0.034, 0.24, 0.22) * (wake * wake * (1.0 - r) + 0.36 * surround);
        let led = smoothstep(0.24, 0.58, relief.r - relief.g * 3.3);
        return vec4<f32>(relief * (vec3<f32>(0.66, 0.76, 0.84) + 0.38 * sheen) + signal + vec3<f32>(0.86, 0.07, 0.018) * led, 1.0);
    }

    // The facade fills rows 512..799. The seven following strips hold
    // an organ pipe and the six acoustic casing materials.
    var coord = vec2<f32>(fract(in.uv.x) * 1023.0, 512.0 + row * 287.0);
    if row > 1.5 {
        let strip = max(0., floor(row * 0.5) - 3.);
        let v = row - 2.0 * floor(row * 0.5);
        coord = vec2<f32>(in.uv.x * 1023.0, 800.0 + 32.0 * strip + v * 31.0);
    }
    let metal = paint(coord);
    let diffuse = vec3<f32>(0.22, 0.31, 0.43) + 0.74 * mix(vec3<f32>(level), light, 0.40);
    // Key the lights by hue so the glazed ceramic and brass stay matte.
    let red = smoothstep(0.32, 0.67, metal.r - 3.1 * metal.g);
    let cool = smoothstep(0.26, 0.66, min(metal.g, metal.b) - 0.71 * metal.r);
    let phase = sin(globals.time * 1.4 + p.x * 0.31 + p.y * 0.14);
    let lamp = vec3<f32>(1.0, 0.095, 0.017) * red + vec3<f32>(0.15, 0.93, 0.89) * cool;
    return vec4<f32>(metal * (diffuse + 0.56 * sheen) + lamp * (0.81 + phase * 0.19), 1.0);
}
