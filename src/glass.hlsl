// Liquid glass. Everything happens in theme units; `m0`..`m2` turn window
// pixels into them, so rotated and scaled panels look the same.
struct Shape { float4 rect; float4 par; float4 a; float4 b; };
cbuffer Scene : register(b0) {
    float4 view;   // width, height, time, text fade 0..1
    float4 m0;     // px -> theme: x axis (xy), y axis (zw)
    float4 m1;     // origin (xy), theme size (zw)
    float4 bd;     // backdrop: native?, texels per unit, flow
    float4 cnt;    // glasses, liquids, light angle, wobble
    float4 mel;    // 1 while the page changes, 0 on plain value changes
    float4 rip[4]; // x, y, age, strength
    Shape glass[24];   // rect = centre + half size; par = radius, blur, refraction, opacity; a = tint
    Shape liquid[32];  // par = radius, level, energy, direction (0 up, 1 right); a, b = colours, b.a = wave clock
};
Texture2D backTex : register(t0);
Texture2D textNew : register(t1);
Texture2D textOld : register(t2);
SamplerState smp : register(s0);

float4 vs(uint i : SV_VertexID) : SV_Position { return float4(i == 1 ? 3 : -1, i == 2 ? -3 : 1, 0, 1); }

float hash(float n) { return frac(sin(n * 91.3458) * 47453.5453); }
float box(float2 p, float4 r, float rad) {
    rad = min(rad, min(r.z, r.w));
    float2 q = abs(p - r.xy) - r.zw + rad;
    return min(max(q.x, q.y), 0) + length(max(q, 0)) - rad;
}
// Slow currents that keep even a paused wallpaper flowing.
float2 current(float2 p, float t) {
    float2 q = p / 150, o = q;
    [unroll] for (int i = 0; i < 4; i++)
        q += 0.42 * float2(sin(q.y * 1.35 + t * 0.23 + i * 1.7), cos(q.x * 1.15 - t * 0.19 + i * 2.3));
    return (q - o) * 13 * bd.z;
}
float2 ripples(float2 p) {
    float2 o = 0;
    [unroll] for (int i = 0; i < 4; i++) {
        float2 v = p - rip[i].xy;
        float d = length(v) + 1e-3, age = rip[i].z;
        o += v / d * sin(d * 0.085 - age * 11) * exp(-age * 1.7 - abs(d - age * 330) * 0.016) * 15 * rip[i].w;
    }
    return o;
}
float2 backUv(float2 p) {
    // Native: exactly what is behind this pixel. Otherwise the picture spans the theme.
    if (bd.x > 0.5) {
        float2 v = p - m1.xy;
        float det = m0.x * m0.w - m0.y * m0.z;
        return float2(v.x * m0.w - v.y * m0.z, v.y * m0.x - v.x * m0.y) / det / view.xy;
    }
    return p / m1.zw;
}
float3 back(float2 p, float lod) { return backTex.SampleLevel(smp, backUv(p), lod).rgb; }
float3 blurred(float2 p, float r, float spin) {
    float lod = max(0, log2(max(r, 0.5) * bd.y * 0.55));
    float3 c = 0;
    [unroll] for (int i = 0; i < 9; i++) {
        float a = i * 2.39996 + spin;
        c += back(p + float2(cos(a), sin(a)) * sqrt((i + 0.5) / 9) * r, lod);
    }
    return c / 9;
}

float3 liquidIn(float3 c, float2 p, Shape s, float d, float t) {
    float2 v = p - s.rect.xy;
    bool up = s.par.w < 0.5;
    float len = (up ? s.rect.w : s.rect.z) * 2, wide = (up ? s.rect.z : s.rect.w) * 2;
    float along = up ? s.rect.w - v.y : v.x + s.rect.z;
    float across = up ? v.x : v.y;
    float lv = s.par.y, e = s.par.z, seed = s.rect.x * 0.013 + s.rect.y * 0.021;
    float calm = 1 - pow(abs(lv * 2 - 1), 8);
    float amp = clamp(wide * 0.034, 1.3, 7) * (0.45 + e) * calm;
    float f = 6.5 / max(wide, 60);
    float w1 = sin(across * f + t * 1.7 + s.b.a + seed) + 0.55 * sin(across * f * 1.9 - t * 1.25 + seed * 3);
    float w2 = sin(across * f * 1.2 - t * 1.35 + 2.1 + seed) + 0.5 * sin(across * f * 2.3 + t * 1.6);
    float edge = lv * len, soft = 0.8;
    float g1 = edge + w1 * amp - along, g2 = edge + w2 * amp * 1.15 + amp * 0.7 - along;
    float gone = smoothstep(0.0, 0.012, lv);
    float back2 = smoothstep(-soft, soft, g2) * gone, front = smoothstep(-soft, soft, g1) * gone;
    float k = saturate(along / max(edge, 1));
    float3 body = lerp(s.b.rgb, s.a.rgb, k);
    // Light bending inside the fluid.
    float2 q = p * 0.045 + float2(0, up ? t * 0.35 : 0) - float2(up ? 0 : t * 0.35, 0);
    float ca = sin(q.x + sin(q.y * 1.4 + t * 0.5)) * sin(q.y * 1.2 + sin(q.x * 1.3 - t * 0.4));
    body *= 0.86 + 0.20 * ca;
    body += s.a.rgb * exp(-max(g1, 0) / (len * 0.10 + 4)) * 0.42;
    c = lerp(c, lerp(s.b.rgb, s.a.rgb, 0.5) * 0.75, back2 * 0.5);
    c = lerp(c, body, front * 0.86);
    // Bubbles rise faster the harder the sensor works.
    [unroll] for (int i = 0; i < 7; i++) {
        float h = hash(i + seed * 17), h2 = hash(i * 3.7 + seed * 29);
        float n = frac(h + (t * 0.6 + s.b.a) * (0.05 + 0.10 * h2));
        float a = n * edge, r = min(1.2 + 2.6 * h2, wide * 0.10) * smoothstep(0, 0.15, n);
        float x = (h2 - 0.5) * wide * 0.62 + sin(t * 1.3 + i * 2) * wide * 0.02;
        float2 bp = float2(across - x, along - a);
        float bd2 = length(bp) - r;
        float ring = smoothstep(1.1, 0, abs(bd2)) * 0.45 + smoothstep(0.8, -0.8, bd2) * 0.10;
        c += ring * front * smoothstep(0, 5, g1) * smoothstep(0, -4, d);
    }
    // Bright line where the surface meets the glass.
    c += lerp(s.a.rgb, 1, 0.65) * smoothstep(1.6, 0, abs(g1)) * gone * 0.75 * calm;
    return c;
}

float4 ps(float4 pos : SV_Position) : SV_Target {
    float t = view.z;
    float2 p = pos.x * m0.xy + pos.y * m0.zw + m1.xy;
    float2 rp = ripples(p);
    float2 flow = current(p, t) + rp;
    // Between cards the wallpaper is untouched, except for the ripples of a tap.
    float3 c = back(p + rp, max(0, log2(max(bd.y * length(m0.xy), 1)) - 0.3));

    // Edges breathe a little, like surface tension.
    float2 gp = p + rp * 0.35 + cnt.w * float2(sin(p.y * 0.021 + t * 0.8), cos(p.x * 0.017 - t * 0.7));
    float2 light = float2(cos(cnt.z), sin(cnt.z));

    [loop] for (int i = 0; i < (int)cnt.x; i++) {
        Shape g = glass[i];
        float d = box(gp, g.rect, g.par.x);
        if (d > 16 || g.par.w <= 0) continue;
        if (d > 0) c *= 1 - 0.16 * g.par.w * smoothstep(10, 0, box(gp - float2(0, 3), g.rect, g.par.x));
        if (d > 1) continue;
        float2 e = float2(0.75, 0);
        float2 n = float2(box(gp + e.xy, g.rect, g.par.x) - box(gp - e.xy, g.rect, g.par.x), box(gp + e.yx, g.rect, g.par.x) - box(gp - e.yx, g.rect, g.par.x));
        n /= max(length(n), 1e-3);
        float in_ = max(-d, 0);
        float rim = clamp(min(g.rect.z, g.rect.w) * 0.7, 6, 30);
        float bend = pow(saturate(1 - in_ / rim), 2.6);
        float2 lens = -n * bend * 46 * g.par.z;
        float spin = hash(dot(floor(pos.xy), float2(1, 57)) * 0.013) * 1.2;
        float br = g.par.y * (1 - 0.65 * bend);
        float2 bp = p + rp + (flow - rp) * 0.5;
        float3 k;
        if (bend > 0.004) { // dispersion: each colour bends its own way
            k.r = blurred(bp + lens * 0.86, br, spin).r;
            k.g = blurred(bp + lens, br, spin).g;
            k.b = blurred(bp + lens * 1.14, br, spin).b;
        } else k = blurred(bp, br, spin);
        float l = dot(k, float3(0.3, 0.59, 0.11));
        k = max(lerp(l, k, 1.12), 0);
        k *= lerp(1, 0.66, smoothstep(0.35, 0.95, l)); // white text must stay readable
        k = lerp(k, g.a.rgb, g.a.a);
        float facing = dot(n, light);
        k += pow(saturate(1 - in_ / (rim * 0.9)), 2) * (0.05 + 0.10 * saturate(facing));
        k += 0.02 * smoothstep(1, -1, (gp.y - g.rect.y) / g.rect.w);
        float shine = pow(abs(facing), 2.5) * (facing > 0 ? 1 : 0.6);
        k += smoothstep(2.4, 0.2, abs(in_ - 0.9)) * (0.13 + 0.72 * shine);
        c = lerp(c, k, smoothstep(0.7, -0.7, d) * g.par.w);
    }

    [loop] for (int j = 0; j < (int)cnt.y; j++) {
        Shape s = liquid[j];
        float2 v = p + rp * 0.5;
        float ld = box(v, s.rect, s.par.x);
        if (ld > 1) continue;
        float2 e = float2(0.6, 0);
        float2 n = float2(box(v + e.xy, s.rect, s.par.x) - box(v - e.xy, s.rect, s.par.x), box(v + e.yx, s.rect, s.par.x) - box(v - e.yx, s.rect, s.par.x));
        n /= max(length(n), 1e-3);
        float in_ = max(-ld, 0), size = min(s.rect.z, s.rect.w);
        float edge = saturate(1 - in_ / (size * 0.45));
        float3 k = blurred(p + flow - n * pow(edge, 2) * size * 0.5, 3, 0) * 0.66;
        k = liquidIn(k, v, s, ld, t);
        k *= 1 - 0.38 * pow(edge, 3);
        float facing = dot(n, light);
        k += pow(edge, 4) * 0.30 * saturate(-facing) * lerp(s.a.rgb, 1, 0.3);
        k += smoothstep(1.9, 0.1, abs(in_ - 0.8)) * (0.16 + 0.62 * pow(abs(facing), 2));
        // Soft window reflection on the upper side.
        float2 h = (v - s.rect.xy) / s.rect.zw;
        float cap = smoothstep(0.90, 0.35, length((h - float2(-0.10, -0.62)) * float2(0.85, 2.3)));
        k += cap * 0.13;
        c = lerp(c, k, smoothstep(0.7, -0.7, ld) * s.a.a);
    }

    // Text layers. New numbers cross-fade; on a new page the old text goes
    // first. What both have in common (the clock, the title) stays put.
    float2 uv = pos.xy / view.xy;
    float2 tuv = uv + rp * 0.22 / view.xy;
    float4 diff = abs(textOld.SampleLevel(smp, tuv, 3) - textNew.SampleLevel(smp, tuv, 3));
    float turn = mel.x * smoothstep(0.004, 0.03, max(max(diff.r, diff.g), max(diff.b, diff.a)));
    float cross = smoothstep(0, 1, view.w);
    float was = lerp(1 - cross, smoothstep(0.42, 0, view.w), turn), is = lerp(cross, smoothstep(0.38, 1, view.w), turn);
    float3 texel = float3(1 / view.xy, 0);
    float sh = textOld.SampleLevel(smp, tuv - texel.zy, 1.7).a * was + textNew.SampleLevel(smp, tuv - texel.zy, 1.7).a * is;
    c *= 1 - 0.5 * saturate(sh * 1.3);
    float4 txt = textOld.SampleLevel(smp, tuv, 0) * was + textNew.SampleLevel(smp, tuv, 0) * is;
    c = c * (1 - txt.a) + txt.rgb;
    c += (hash(dot(pos.xy, float2(0.0671, 0.0583))) - 0.5) / 255;
    return float4(saturate(c), 1);
}
