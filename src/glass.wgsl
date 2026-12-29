// Signed distance to the rounded rim, in logical points. Only the rim bends light.
@fragment
fn fs_main(input: RuneShaderIn) -> @location(0) vec4f {
    let size = u_rune.size;
    let p = input.uv * size;
    let sidebar = rune_param(0u);
    let left = sidebar > 0.0 && p.x < sidebar + 9.0;
    let enabled = select(rune_param(3u), rune_param(2u), left);
    let start = select(sidebar + 12.0, 6.0, left);
    let end = select(size.x - 6.0, sidebar + 6.0, left);
    let lo = vec2f(start, rune_param(1u));
    let hi = vec2f(end, size.y - 6.0);
    let q = p - (lo + hi) * 0.5;
    let corner = abs(q) - (hi - lo) * 0.5 + 18.0;
    let outward = max(corner, vec2f(0.0));
    let depth = 18.0 - length(outward);
    if (enabled < 0.5 || depth <= 0.0 || depth >= 18.0) {
        return rune_sample(input.uv);
    }
    let normal = sign(q) * outward / length(outward);
    let curve = 1.0 - smoothstep(0.0, 18.0, depth);
    let refracted = rune_sample_srgb((p - normal * (curve * 11.0)) / size);
    let light = abs(dot(normal, vec2f(0.47, 0.88)));
    let glint = (0.04 * curve + 0.28 * exp(-depth * 0.75)) * light;
    return rune_from_srgb(vec4f(refracted.rgb + glint, refracted.a));
}
