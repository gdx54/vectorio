#include <metal_stdlib>
using namespace metal;

struct OrbitUniforms {
    float4 right, up, away, light, fit, depth;
};

struct OrbitPoint {
    float4 clip [[position]];
    float3 world;
};

vertex OrbitPoint orbitVertex(uint index [[vertex_id]], const device packed_float3 *positions [[buffer(0)]],
                              constant OrbitUniforms &u [[buffer(1)]]) {
    const float3 p = float3(positions[index]);
    const float depth = dot(p, u.away.xyz);
    float2 xy = float2(dot(p, u.right.xyz), dot(p, u.up.xyz)) * u.fit.xy;
    if (u.depth.z > 0) {
        const float w = u.fit.z + depth;
        const float z = u.depth.y * (w - u.depth.x) / (u.depth.y - u.depth.x);
        return {float4(xy * u.fit.z, z, w), p};
    }
    return {float4(xy, 0.5 + depth / (4.0 * u.fit.w), 1.0), p};
}

fragment half4 orbitFragment(OrbitPoint in [[stage_in]], uint face [[primitive_id]],
                             constant OrbitUniforms &u [[buffer(1)]],
                             const device uint *roles [[buffer(2)]]) {
    const float3 d = cross(dfdx(in.world), dfdy(in.world));
    float3 n = d * rsqrt(max(dot(d, d), 1e-18));
    if (dot(n, u.away.xyz) > 0) n = -n;
    const float facing = max(0.0, -dot(n, u.away.xyz));
    const float diffuse = max(0.0, dot(n, u.light.xyz));
    const half3 materials[] = {half3(0.48h, 0.55h, 0.73h), half3(0.52h, 0.66h, 0.73h),
                              half3(0.66h, 0.58h, 0.72h), half3(0.60h, 0.64h, 0.72h)};
    const half3 base = materials[roles[face] % 4];
    const half shade = half(0.34 + 0.49 * diffuse + 0.18 * facing);
    return half4(base * shade + half(0.10 + 0.04 * u.light.w), 1);
}
