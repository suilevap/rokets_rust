import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> enamel: vec4<f32>;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let eye = normalize(view.world_position - p);
    let n = normalize(in.world_normal);
    let ray = reflect(-eye, n);
    let surface = in.uv.y;
    let color = in.color.rgb;

    // The deck catches two broad pools of skylight. Keep this area quiet
    // so pickups, pressure plates and the edges of the track read clearly.
    if surface < -1.5 {
        let sun = dot(ray.xy, vec2<f32>(0.85, 0.43)) + 0.17;
        let pool = 1.0 - smoothstep(0.015, 0.32, abs(sun));
        let bounce = 1.0 - smoothstep(0.05, 0.75, abs(sun - 0.58));
        return vec4<f32>(enamel.rgb * (0.76 + 0.36 * bounce) + vec3<f32>(0.019, 0.036, 0.039) * pool, 1.0);
    }
    if surface < 0.5 {
        // Keep the original baked light ramp and diagonal on the shell.
        let light = dot(color, vec3<f32>(0.30, 0.55, 0.15));
        let base = select(vec3<f32>(0.016, 0.039, 0.063), enamel.rgb, surface < -0.5);
        return vec4<f32>(base * (0.44 + light * 0.59 + 0.17 * color), 1.0);
    }
    if surface > 1.5 && surface < 2.5 {
        return vec4<f32>(color * (0.93 + 0.07 * sin(globals.time * 1.6 + p.x)), 1.0);
    }

    // A warm key and a cool reflected strip follow each bevel as the
    // camera moves. Accent the turn from the lit plane to its shadow.
    let key = dot(n, vec3<f32>(-0.52, 0.55, 0.65));
    let key_light = 0.46 * max(0.0, key) + 0.22 * smoothstep(0.15, 0.32, key);
    let sky = max(0.0, dot(ray, vec3<f32>(-0.42, 0.58, 0.69)));
    let edge = max(0.0, dot(ray, vec3<f32>(0.76, -0.61, 0.22)));
    let gloss = sky * sky * sky * sky;
    let glint = gloss * gloss * gloss + 0.33 * edge * edge * edge * edge;
    let shade = vec3<f32>(0.24, 0.31, 0.40) + key_light * vec3<f32>(1.13, 1.0, 0.78);
    var lit = color * shade + glint * (0.67 * color + vec3<f32>(0.055, 0.079, 0.092));

    if surface > 2.5 {
        let r = in.uv.x;
        let pulse = fract(globals.time * 0.24 + (surface - 3.0) * 0.149) * 2.8;
        let wave = max(0.0, 1.0 - abs(pulse - r) * 7.0);
        lit += vec3<f32>(0.027, 0.20, 0.20) * wave * wave * (1.0 - r);
    }
    return vec4<f32>(lit, 1.0);
}
