// Logical-point coordinates keep the grid and scan lines aligned at any display scale.
fn matrix(p: vec2f, spacing: vec2f, radius: f32) -> f32 {
    let d = abs(fract(p / spacing + 0.5) - 0.5) * spacing;
    return 1.0 - smoothstep(radius - 0.45, radius + 0.45, max(d.x, d.y));
}

fn ramp(x: f32, middle: f32, left: vec3f, center: vec3f, right: vec3f) -> vec3f {
    return mix(mix(left, center, min(x / middle, 1.0)), right, max((x - middle) / (1.0 - middle), 0.0));
}

fn sparkle(p: vec2f, t: f32) -> f32 {
    var light = 0.0;
    for (var i = 0u; i < 16u; i++) {
        let speed = 0.035 + f32(i % 4u) * 0.015;
        let x = fract(f32((i * 37u + 13u) % 100u) * 0.01 + t * speed);
        let y = 0.18 + f32((i * 37u + 7u) % 64u) * 0.01;
        let d = abs(p - vec2f(x, y) * u_rune.size);
        let radius = 1.8 + f32(i % 3u) * 0.85;
        let edge = d.x + d.y + 2.0 * sqrt(d.x * d.y);
        let glow = 0.575 + 0.275 * sin(t * 3.4 + f32(i) * 1.15);
        light = max(light, glow * (1.0 - smoothstep(radius - 0.65, radius + 0.65, edge)));
    }
    return light;
}

@fragment
fn fs_main(in: RuneShaderIn) -> @location(0) vec4f {
    let p = in.uv * u_rune.size;
    let x = in.uv.x;
    let t = u_rune.time * rune_param(3u);
    let end = rune_param(0u) * u_rune.size.x;
    let level = rune_param(1u);
    let elapsed = rune_param(2u);
    let white = vec3f(255.0);
    let grid = matrix(p - vec2f(6.0), vec2f(10.0), 0.65);
    let dark = rune_param(4u) > 0.5;
    var rgb = select(vec3f(241.0 - grid * 14.0), mix(vec3f(22.0), white, grid * 0.03), dark);
    if (p.x < end) {
        if (level < 1.0) {
            rgb = select(vec3f(182.0 - grid * 23.0), mix(vec3f(37.0, 48.0, 69.0), vec3f(148.0, 163.0, 184.0), grid * 0.22), dark);
        } else if (level < 2.0) {
            rgb = ramp(x, 0.6, vec3f(3, 105, 161), vec3f(2, 132, 199), vec3f(56, 189, 248));
            let dots = matrix(p - vec2f(t * 16.0, 7.0), vec2f(12, 11), 0.8);
            rgb = mix(rgb, vec3f(224, 242, 254), 0.26 * dots);
        } else {
            let gold = level >= 3.0;
            let spacing = select(20.0, 24.0, gold);
            let phase = p.x + p.y * select(0.6, 0.55, gold) - t * select(42.0, 48.0, gold);
            let distance = abs(fract(phase / spacing + 0.5) - 0.5) * spacing;
            let stripe = 1.0 - smoothstep(1.1, 2.6, distance);
            if (gold) {
                rgb = ramp(x, 0.52 + sin(t * 0.9) * 0.07, vec3f(56, 189, 248), vec3f(99, 102, 241), vec3f(253, 230, 138));
                var texture = stripe * 0.11;
                if (level >= 4.0) {
                    let wave = sin(x * 13.0 - 3.0 * t);
                    let y = in.uv.y - 0.5;
                    let ribbon = exp(-abs(y - 0.26 * wave) * 13.0);
                    rgb = ramp(x, 0.48 + wave * 0.06, vec3f(35, 178, 234), vec3f(115, 83, 236), vec3f(238, 142, 219));
                    texture = 0.24 * ribbon + 0.06 * stripe;
                    if (level >= 5.0) {
                        rgb = ramp(x, 0.42, vec3f(62, 101, 241), vec3f(170, 74, 232), vec3f(255, 182, 128));
                        let beam = fract(x * 5.0 - t * 1.7 + y * 0.17);
                        texture = 0.16 * ribbon + 0.16 * stripe + 0.19 * pow(beam, 11.0);
                    }
                    if (level >= 6.0) {
                        rgb = ramp(x, 0.58 + 0.08 * sin(t), vec3f(31, 159, 220), vec3f(87, 73, 194), vec3f(156, 98, 223));
                        let loop = sin(x * 12.566 - t * 1.9) * 0.31;
                        let distance_to_loop = min(abs(y - loop), abs(y + loop));
                        texture = 0.24 * exp(-distance_to_loop * 32.0) + 0.13 * exp(-distance_to_loop * 6.0);
                    }
                }
                rgb = mix(mix(rgb, white, texture), white, sparkle(p, t));
                let progress = min(1.0, elapsed * 2.2);
                let front = (1.0 - pow(1.0 - progress, 3.0)) * (u_rune.size.x + 120.0) - 60.0;
                rgb = mix(rgb, white, max(0.0, 1.0 - abs(p.x - front) / 54.0) * (1.0 - progress) * 0.55);
            } else {
                rgb = ramp(x, 0.55, vec3f(14, 165, 233), vec3f(59, 130, 246), vec3f(99, 102, 241));
                let dots = matrix(p - vec2f(t * 24.0, 8.0), vec2f(14, 11), 0.9);
                let pulse = 0.16 + 0.14 * sin(t * 4.0 + p.x * 0.08 + p.y * 0.2);
                rgb = mix(mix(rgb, white, stripe * 0.12), vec3f(224, 242, 254), dots * pulse);
            }
        }
        let sweep = -40.0 + min(1.0, elapsed * 3.0) * (end + 80.0);
        rgb = mix(rgb, white, 0.24 * max(0.0, 1.0 - abs(p.x - sweep) / 36.0));
        if (p.y < 1.0) { rgb = mix(rgb, white, 0.14); }
    }
    return rune_from_srgb(vec4f(rgb / 255.0, 1.0));
}
