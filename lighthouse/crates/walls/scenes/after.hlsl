#line 1 "Lighthouse"
void vs(uint i : SV_VertexID, out float4 pos : SV_Position, out float2 uv : TEXCOORD0) {
    uv = float2(i & 2, (i << 1) & 2);
    pos = float4(uv * 2.0 - 1.0, 0.0, 1.0);
}
float4 ps(float4 pos : SV_Position, float2 uv : TEXCOORD0) : SV_Target {
    float3 c = saturate(scene(float2((uv.x - 0.5) * Aspect, uv.y - 0.5), uv));
    // A little grain, so that dark gradients show no steps.
    c += (hash(pos.xy) + hash(pos.xy + 17.0) - 1.0) / 255.0;
    return float4(c, 1.0);
}
