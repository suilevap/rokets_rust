import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var metal_sampler: sampler;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let metal = textureSample(atlas, metal_sampler, in.uv).rgb;
    let eye = normalize(view.world_position - in.world_position.xyz);
    // Broad strip reflected in brushed metal. Tilted plates catch it
    // independently as the camera follows the car.
    let ray = reflect(-eye, normalize(in.world_normal));
    let band = max(0.0, 1.0 - abs(ray.x * 0.8 + ray.y * 0.6 + 0.2) * 2.5);
    let sheen = band * band * vec3<f32>(0.32, 0.52, 0.60);

    if in.uv.y < 0.5 {
        // The deck receives the ground light layer after this pass.
        return vec4<f32>(metal * in.color.rgb * (1.0 + sheen), 1.0);
    }

    // Keep the original map hues in the enamel but let the brass and
    // porcelain come through even in strongly coloured rooms.
    let light = in.color.rgb;
    let level = dot(light, vec3<f32>(0.30, 0.55, 0.15));
    let fill = vec3<f32>(0.12, 0.25, 0.30);
    let diffuse = fill + 1.35 * mix(vec3<f32>(level), light, 0.52);

    // The brightest glass in the portholes and strip lights emits even
    // on a dark wall. Cool glass breathes gently, tungsten stays steady.
    let cool = step(metal.r, metal.b);
    let pulse = 0.9 + 0.1 * sin(globals.time * 2.2);
    let bulb = mix(vec3<f32>(1.0, 0.50, 0.12), vec3<f32>(0.08, 0.94, 0.89) * pulse, cool);
    let emission = bulb * smoothstep(0.52, 0.94, metal.g);
    return vec4<f32>(metal * (diffuse + sheen) + emission, 1.0);
}
