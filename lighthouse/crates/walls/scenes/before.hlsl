cbuffer Frame : register(b0) {
    float2 Size;    // pixels
    float Time;     // seconds
    float Aspect;   // width divided by height
    float3 Accent;  // the accent colour, 0 to 1
    float Unused;
};
static const float PI = 3.14159265;
float hash(float2 p) {
    float3 q = frac(float3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}
float2 hash2(float2 p) {
    float3 q = frac(float3(p.xyx) * float3(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return frac((q.xx + q.yz) * q.zy);
}
float noise(float2 p) {
    float2 i = floor(p), f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    return lerp(lerp(hash(i), hash(i + float2(1, 0)), f.x), lerp(hash(i + float2(0, 1)), hash(i + float2(1, 1)), f.x), f.y);
}
float fbm(float2 p) {
    float v = 0.0, a = 0.5;
    [unroll] for (int i = 0; i < 4; i++) {
        v += a * noise(p);
        p = float2(p.x * 1.6 - p.y * 1.2, p.x * 1.2 + p.y * 1.6) + 7.3;
        a *= 0.5;
    }
    return v;
}
// Small stars; `n` of them across the height.
float starfield(float2 p, float n, float rare) {
    float2 g = p * n, c = floor(g);
    float2 h = hash2(c);
    float r = hash(c + 71.7);
    float d = length(frac(g) - 0.2 - 0.6 * h);
    float twinkle = 0.75 + 0.25 * sin(Time * (0.5 + h.x * 1.5) + h.y * 40.0);
    return smoothstep(rare, 1.0, r) * twinkle * exp(-d * d * 260.0);
}
float3 toHsl(float3 c) {
    float hi = max(c.r, max(c.g, c.b)), lo = min(c.r, min(c.g, c.b)), d = hi - lo, l = (hi + lo) * 0.5;
    if (d < 0.0001) return float3(0, 0, l);
    float h = hi == c.r ? (c.g - c.b) / d : hi == c.g ? 2.0 + (c.b - c.r) / d : 4.0 + (c.r - c.g) / d;
    return float3(frac(h / 6.0 + 1.0), d / max(1.0 - abs(2.0 * l - 1.0), 0.0001), l);
}
float3 fromHsl(float3 c) {
    float3 q = saturate(abs(frac(c.x + float3(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0) - 1.0);
    return c.z + c.y * (q - 0.5) * (1.0 - abs(2.0 * c.z - 1.0));
}
