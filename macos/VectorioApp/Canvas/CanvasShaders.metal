#include <metal_stdlib>
using namespace metal;

struct Viewport {
    float2 size;
    float2 origin;
    float2 paper;
    float scale;
    uint paperColor;
    float margin;
    float routeTime;
    uint routeFlags;
};

struct Segment {
    packed_float2 start;
    packed_float2 end;
    float width;
    uint rgba;
    uint flags;
};

struct PaperVertex {
    float4 position [[position]];
    float2 local;
};

struct StrokeVertex {
    float4 position [[position]];
    float2 local [[sample_no_perspective]];
    float2 paperPoint [[sample_no_perspective]];
    float length [[flat]];
    float radius [[flat]];
    uint rgba [[flat]];
};

constant float2 corners[] = {float2(0, 0), float2(1, 0), float2(0, 1), float2(1, 1)};

float4 clip(float2 point, constant Viewport &viewport) {
    return float4(point / viewport.size * float2(2, -2) + float2(-1, 1), 0, 1);
}

half4 color(uint rgba) {
    return half4(rgba & 255, (rgba >> 8) & 255, (rgba >> 16) & 255, (rgba >> 24) & 255) / 255.0h;
}

vertex PaperVertex paperVertex(uint vertexID [[vertex_id]], constant Viewport &viewport [[buffer(0)]]) {
    const float spread = 22.0;
    const float2 size = viewport.paper * viewport.scale;
    const float2 point = corners[vertexID] * (size + 2.0 * spread) - spread;
    return {clip(viewport.origin + point, viewport), point};
}

fragment half4 paperFragment(PaperVertex in [[stage_in]], constant Viewport &viewport [[buffer(0)]]) {
    const float2 point = in.local;
    const float2 size = viewport.paper * viewport.scale;
    const float2 edge = min(point, size - point);
    if (any(edge < 0.0)) {
        const float2 shifted = point - float2(0.0, 5.0);
        const float distance = length(max(max(-shifted, shifted - size), 0.0));
        return half4(0.0h, 0.0h, 0.0h, half(0.26 * (1.0 - smoothstep(0.0, 16.0, distance))));
    }

    const half4 tint = color(viewport.paperColor);
    const half ink = dot(tint.rgb, half3(0.21h, 0.72h, 0.07h)) > 0.5h ? 0.12h : 0.85h;
    const float border = 1.0 - smoothstep(0.0, 0.85, min(edge.x, edge.y));
    const float margin = viewport.margin * viewport.scale;
    float guide = 0.0;
    if (margin >= 2.0 && all(size - 2.0 * margin > 0.0)) {
        const float2 inset = edge - margin;
        const bool vertical = abs(inset.x) < abs(inset.y);
        const float across = vertical ? inset.x : inset.y;
        const float along = (vertical ? point.y : point.x) - margin;
        const float side = (vertical ? size.y : size.x) - 2.0 * margin;
        if (along >= 0.0 && along <= side) {
            const float dash = 1.0 - smoothstep(5.0, 6.0, fmod(along, 9.0));
            guide = dash * (1.0 - smoothstep(0.25, 1.0, abs(across)));
        }
    }
    return mix(tint, half4(ink, ink, ink, 1), half(max(0.24 * border, 0.26 * guide)));
}

vertex StrokeVertex strokeVertex(
    uint vertexID [[vertex_id]], uint instance [[instance_id]],
    constant Viewport &viewport [[buffer(0)]], const device Segment *segments [[buffer(1)]],
    const device float2 *times [[buffer(2)]]
) {
    const Segment segment = segments[instance];
    const float2 start = float2(segment.start);
    float2 travel = float2(segment.end) - start;
    if (viewport.routeFlags & 1u) {
        const float2 timing = times[instance];
        if (viewport.routeTime < timing.x || ((segment.flags & 4u) && !(viewport.routeFlags & 2u))) {
            return {float4(2, 2, 0, 1), float2(0), float2(0), 0, 0, 0};
        }
        const float progress = timing.y > timing.x ? saturate((viewport.routeTime - timing.x) / (timing.y - timing.x)) : 1;
        travel *= progress;
    }
    const float len = length(travel);
    const float2 tangent = len > 0.0 ? travel / len : float2(1, 0);
    const float2 normal = float2(-tangent.y, tangent.x);
    const float radius = segment.width * 0.5;
    const float2 uv = corners[vertexID];
    const float2 local = float2(mix(-radius, len + radius, uv.x), mix(-radius, radius, uv.y));
    const float2 point = start + tangent * local.x + normal * local.y;
    return {clip(viewport.origin + point * viewport.scale, viewport), local, point, len, radius, segment.rgba};
}

// Cada muestra de MSAA evalúa su propia distancia a la cápsula.
fragment half4 strokeFragment(StrokeVertex in [[stage_in]],
                              constant Viewport &viewport [[buffer(0)]]) {
    const float2 local = in.local;
    const float2 distance = float2(local.x - clamp(local.x, 0.0, in.length), local.y);
    if (any(in.paperPoint < 0.0) || any(in.paperPoint > viewport.paper)
        || dot(distance, distance) > in.radius * in.radius) discard_fragment();
    return color(in.rgba);
}

struct PhotoUniforms {
    float4 rect;
    float opacity;
};

struct PhotoVertex {
    float4 position [[position]];
    float2 uv;
    float2 paperPoint;
};

vertex PhotoVertex photoVertex(uint vertexID [[vertex_id]],
                                constant Viewport &viewport [[buffer(0)]],
                                constant PhotoUniforms &photo [[buffer(1)]]) {
    const float2 uv = corners[vertexID];
    const float2 point = photo.rect.xy + uv * photo.rect.zw;
    return {clip(viewport.origin + point * viewport.scale, viewport), uv, point};
}

fragment half4 photoFragment(PhotoVertex in [[stage_in]], texture2d<half> image [[texture(0)]],
                             constant PhotoUniforms &photo [[buffer(1)]]) {
    constexpr sampler imageSampler(coord::normalized, address::clamp_to_edge, filter::linear);
    half4 pixel = image.sample(imageSampler, in.uv);
    pixel.a *= half(photo.opacity);
    return pixel;
}

fragment half4 heatFragment(PhotoVertex in [[stage_in]], texture2d<half> image [[texture(0)]],
                             constant Viewport &viewport [[buffer(0)]],
                             constant PhotoUniforms &photo [[buffer(1)]]) {
    if (any(in.paperPoint > viewport.paper)) discard_fragment();
    constexpr sampler pixelSampler(coord::normalized, address::clamp_to_edge, filter::nearest);
    half4 pixel = image.sample(pixelSampler, in.uv);
    pixel.a *= half(photo.opacity);
    return pixel;
}
