import bevy_pbr::render::{
    forward_io::{Vertex, decompress_vertex},
    mesh_functions::get_world_from_local,
    mesh_view_bindings::{view, globals},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> enamel: vec4<f32>;

struct Surface {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
}

@vertex
fn vertex(input: Vertex) -> Surface {
    let v = decompress_vertex(input, input.instance_index);
    var p = v.position;
    var n = v.normal;
    var uv = v.uv;
    let motion = v.color.a;
    if motion > 1.5 {
        // The same clock drives the blades, pump stroke and current.
        let t = globals.time;
        uv = vec2<f32>(0.0, 1.0);
        if motion < 3.5 {
            let theta = t * select(0.67, -2.4, motion > 2.5);
            let axis = vec2<f32>(cos(theta), sin(theta));
            let spin = mat2x2<f32>(axis, vec2<f32>(-axis.y, axis.x));
            p = vec3<f32>(p.xy - v.uv + spin * v.uv, p.z);
            n = vec3<f32>(spin * n.xy, n.z);
        } else if motion < 4.5 {
            p.z += v.uv.y * (0.5 + 0.5 * sin(t * 2.9 + v.uv.x));
        } else {
            // Both edges of each ribbon move together. The terminals
            // stay fixed as the discharge takes a different path.
            let u = v.uv.x;
            let burst = 1.0 - smoothstep(0.07, 0.18, abs(fract(t * 0.47 - v.uv.y * 0.07) - 0.5));
            // Clip the whole ribbon between discharges. All its vertices
            // share a phase, keeping the opaque fragment path discard-free.
            if burst < 0.02 {
                return Surface(vec4<f32>(2.0, 2.0, 2.0, 1.0), vec4<f32>(0.0), n, uv, v.color);
            }
            let tick = floor(t * 11.0);
            let noise = sin(81.0 * u + 3.5 * tick) + sin(37.0 * u - 1.6 * tick);
            let shift = noise * (u * (1.0 - u)) * 0.39;
            p = p + vec3<f32>(n.xy * shift, shift);
            uv = vec2<f32>(burst, 11.0);
        }
    }
    let transform = get_world_from_local(input.instance_index);
    let world = transform * vec4<f32>(p, 1.0);
    return Surface(view.clip_from_world * world, world, normalize((transform * vec4<f32>(n, 0.0)).xyz), uv, vec4<f32>(v.color.rgb, 1.0));
}

@fragment
fn fragment(in: Surface) -> @location(0) vec4<f32> {
    let p = in.world_position.xyz;
    let eye = normalize(view.world_position - p);
    let n = normalize(in.world_normal);
    let ray = reflect(-eye, n);
    let surface = in.uv.y;
    let color = in.color.rgb;

    if surface > 9.5 {
        if surface > 10.5 {
            return vec4<f32>(color * in.uv.x * 2.1, 1.0);
        }
        let pulse = fract(in.uv.x - globals.time * 0.47);
        let head = 1.0 - smoothstep(0.01, 0.047, abs(pulse - 0.78));
        let tail = smoothstep(0.31, 0.78, pulse) * (1.0 - step(0.78, pulse));
        return vec4<f32>(color * (0.065 + tail * tail + head) + head * vec3<f32>(0.57, 0.77, 0.85), 1.0);
    }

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
