// Liquid glass over a picture of what is behind the window, and the contents it carries. Compile with
// dev/shaders.ps1: the bytecode is kept beside this file, nothing is compiled at run time.
//
// Lengths and places are in DIPs, y down, from the corner of the target. The output is premultiplied.

cbuffer Frame : register(b0) {
    float4 box_[2];    // centre, half size; a zero half size means there is none
    float4 form_[2];   // corner radius, height of the bevel, how far it bends, shorter side
    float4 mood;       // how much of a veil it has, 0 light or 1 dark, how solid it is, how much of the glass is there
    float4 tint;       // a straight colour in the lens
    float4 material;   // how soft what is behind it gets, how far a thumb looks around itself, shine, 1 for a small thumb
    float4 around;     // shadow, reach in which two shapes merge, pixels per DIP, opacity of all
    float4 behind;     // where the picture lies: x, y, width, height
    float4 from_map;   // the button's face: origin, scale
    float4 into_map;   // the sheet's contents: origin, scale
    float4 fade;       // face opacity and blur, contents opacity and blur
    float4 touch;      // a light in the glass: where, how far it reaches, how bright it is there
    float4 flight;     // how high a lens the glass and what it carries are on their way, and how much all of it is lit
};
Texture2D plate : register(t0);
Texture2D from_face : register(t1);
Texture2D into_face : register(t2);
SamplerState smooth_clamp : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
static const float2 LIGHT = float2(0.0, -1.0);
#define SCALE around.z

float4 vertex(uint id : SV_VertexID) : SV_Position {
    // Clockwise: the default rasterizer drops the other side.
    float2 p = float2(id & 2, (id << 1) & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

// Distance to a box whose corners set in gradually, and the direction out of it. Where two of them meet they are circles.
float3 round_box(float2 p, float2 half_size, float radius) {
    float r = clamp(radius, 0.001, max(min(half_size.x, half_size.y), 0.001));
    float wide = 1.528665 * r;
    // How little room each side has for that.
    float2 tight = saturate(2.891557 - 2.891557 * half_size / wide);
    float2 edge = abs(p) - half_size;
    float2 q = edge + lerp(wide, r, max(tight.x, tight.y));
    float2 z = max(edge / wide + 1.0, 0.0);
    float most = max(z.x, z.y);
    float t = most > 0.0 ? min(z.x, z.y) / most : 0.0;
    float l = length(z);
    float dent = ((((-0.926054 * t + 3.15601) * t - 3.64122) * t + 1.26803) * t + 0.268531) * t * t;
    float gradual = l + 1.0 - 1.0 / (1.0 - dent * min(l, 1.0));
    float circle = 0.345834 + 0.654166 * length(max(1.528665 * z - 0.528665, 0.0));
    float2 each = lerp(gradual, circle, tight);
    float reach = lerp(each.x, each.y, saturate((z.y > z.x ? t - 1.0 : 1.0 - t) + 0.5));
    float2 n = max(q, 0.0);
    n = n.x + n.y > 0.0 ? normalize(n) : q.x > q.y ? float2(1.0, 0.0) : float2(0.0, 1.0);
    return float3(min(max(q.x, q.y), 0.0) + wide * (reach - 1.0), p < 0.0 ? -n : n);
}

// How far a round shoulder of this height shifts what is seen through it.
float bend_at(float inside, float bevel, float amount) {
    float v = 1.0 - saturate(inside / max(bevel, 0.001));
    return amount * v * v / (1.0 + sqrt(max(1.0 - v * v, 0.0)));
}

float3 vivid(float3 color, float amount) {
    return lerp(dot(color, LUMA).xxx, color, amount);
}

// What is left of something soft this far past its edge: half of it there, nothing two further out.
float tail(float x) {
    float d = clamp(x, -2.0, 2.0);
    float d2 = d * d;
    return saturate(0.5 - d * (0.560546 - d2 * (0.168213 - d2 * (0.0344543 - 0.00295448 * d2))));
}

// The light on the rim: a thin bright line where it looks up or down, and a faint wide one behind it.
float gleam(float depth, float along) {
    float up = abs(along);
    float line_ = depth < 1.0 ? saturate(0.5 + (1.0 - depth) * SCALE) * (1.0 - 0.75 * max(depth, 0.0)) : 0.0;
    float wide = saturate((up - 0.615661) / 0.384339) * saturate(1.0 - depth * 0.125);
    return min(line_ * saturate((up - 0.173648) / 0.826352) + wide / (1.0 + 11.333333 * (1.0 - wide)), 1.0);
}

// A picture read smoothly, whatever its size: its small copies show no steps this way.
float4 spline(Texture2D map, float2 uv, float lod) {
    float2 size;
    float levels;
    map.GetDimensions(uint(lod), size.x, size.y, levels);
    float2 p = uv * size - 0.5;
    float2 f = frac(p);
    p -= f;
    float2 f2 = f * f;
    float2 f3 = f2 * f;
    float2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    float2 w1 = (4.0 - 6.0 * f2 + 3.0 * f3) / 6.0;
    float2 w3 = f3 / 6.0;
    float2 w2 = 1.0 - w0 - w1 - w3;
    float2 a = w0 + w1;
    float2 b = w2 + w3;
    float2 u = (p - 0.5 + w1 / a) / size;
    float2 v = (p + 1.5 + w3 / b) / size;
    return (map.SampleLevel(smooth_clamp, u, lod) * a.x + map.SampleLevel(smooth_clamp, float2(v.x, u.y), lod) * b.x) * a.y +
        (map.SampleLevel(smooth_clamp, float2(u.x, v.y), lod) * a.x + map.SampleLevel(smooth_clamp, v, lod) * b.x) * b.y;
}

// The same with a gaussian of `sigma` pixels, out of the two small copies nearest to it.
float4 frosted(Texture2D map, float2 uv, float sigma) {
    float lod = clamp(log2(max(sigma / 0.65, 1.0)), 0.0, 7.0);
    float low = floor(lod);
    float4 soft = spline(map, uv, low);
    [branch] if (lod > low) soft = lerp(soft, spline(map, uv, low + 1.0), lod - low);
    [branch] if (sigma < 0.65) soft = lerp(map.SampleLevel(smooth_clamp, uv, 0.0), soft, sigma / 0.65);
    return soft;
}

float2 to_plate(float2 p) {
    return (p - behind.xy) / behind.zw;
}

float grain(float2 p) {
    return frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715))));
}

// Contents of our own, `soft` DIPs blurred. Beside them there is nothing.
float4 carried(Texture2D map, float4 at, float2 p, float soft) {
    float2 size;
    map.GetDimensions(size.x, size.y);
    float2 zoom = max(abs(at.zw), 1e-4);
    float2 uv = (p - at.xy) / zoom * SCALE / size;
    float shrink = max(max(1.0 / zoom.x, 1.0 / zoom.y), 1.0);
    float sigma = soft * SCALE * shrink;
    float2 off = (abs(uv - 0.5) - 0.5) * size;
    float there = saturate(0.5 - max(off.x, off.y) / max(2.0 * sigma, 1.0));
    [branch] if (there <= 0.0) return 0.0;
    [branch] if (soft <= 0.05) return map.SampleLevel(smooth_clamp, uv, log2(shrink)) * step(max(off.x, off.y), 0.0);
    return frosted(map, uv, max(sigma, 0.5 * shrink)) * there;
}

struct Field {
    float d;
    float2 n;
    float4 form;
};

// Both shapes as one, and what each point has of either.
Field field_at(float2 p) {
    Field all;
    float3 f = round_box(p - box_[0].xy, box_[0].zw, form_[0].x);
    all.d = f.x;
    all.n = f.yz;
    all.form = form_[0];
    [branch] if (box_[1].z > 0.0) {
        float3 g = round_box(p - box_[1].xy, box_[1].zw, form_[1].x);
        float reach = max(around.y * 3.0, 0.001);
        float gap = max(reach - abs(f.x - g.x), 0.0) / reach;
        float w = 0.5 * gap * gap;
        all.d = min(f.x, g.x) - gap * gap * gap * reach / 6.0;
        all.n = g.x < f.x ? lerp(g.yz, f.yz, w) : lerp(f.yz, g.yz, w);
        float2 share = exp(-max(float2(f.x, g.x), 0.0) / max(around.y * 0.5, 1.0)) + 1e-5;
        float second = share.y / (share.x + share.y);
        all.form = lerp(form_[0], form_[1], second);
    }
    return all;
}

float fall_at(float2 p) {
    float fall = round_box(p - box_[0].xy, box_[0].zw, form_[0].x).x;
    if (box_[1].z > 0.0) fall = min(fall, round_box(p - box_[1].xy, box_[1].zw, form_[1].x).x);
    return fall;
}

float4 pixel(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy / SCALE;
    Field field = field_at(p);
    float presence = mood.w;
    float veil = mood.x * presence;
    float shade = mood.y;
    float bulk = saturate((field.form.w - 64.0) / 96.0);
    float cover = saturate(0.5 - field.d * SCALE);
    float4 ground = 0.0;
    [branch] if (cover < 1.0) {
        float weight = 0.6 * around.x * veil * lerp(0.04, 0.6, bulk);
        [branch] if (weight > 0.0) ground.a = weight * tail(fall_at(p - float2(0.0, 8.0)) / lerp(4.0, 24.0, bulk));
    }
    // Where the glass goes, what the button carries is not cut to its outline any more.
    float loose = fade.x > 0.0 ? 1.0 - presence : 0.0;
    [branch] if (cover <= 0.0 && loose <= 0.0) return ground * around.w;

    float inside = max(-field.d, 0.0);
    float ball = min(flight.x, 0.5 * field.form.w);
    float bevel = max(field.form.y, ball);
    float rise = 1.0 - saturate(inside / max(bevel, 0.001));
    rise *= rise;

    // A light in it: where the rim stands against it, it bends more and shines.
    float spot = 0.0;
    float front = 0.0;
    [branch] if (touch.w > 0.0) {
        float2 away = (touch.xy - p) / touch.z;
        spot = touch.w * exp2(-0.564 * dot(away, away));
        front = spot * saturate(0.5 - dot(field.n, away));
    }

    float amount = max(field.form.z * presence, ball) * (1.0 + 0.17 * front);
    float shifted = bend_at(inside, bevel, amount);
    float2 bent = to_plate(p) - field.n * shifted / behind.zw;
    float haze = material.x * presence * SCALE;
    float3 body;
    [branch] if (haze < 0.65) {
        // Where the bevel squeezes the picture, as much of it is taken in.
        float change = bend_at(inside + 1.0 / SCALE, bevel, amount) - shifted;
        float2 dx = (float2(1.0 / SCALE, 0.0) + field.n * field.n.x * change) / behind.zw;
        float2 dy = (float2(0.0, 1.0 / SCALE) + field.n * field.n.y * change) / behind.zw;
        body = plate.SampleGrad(smooth_clamp, bent, dx, dy).rgb;
        body = lerp(body, spline(plate, bent, 0.0).rgb, haze / 0.65);
    } else {
        body = frosted(plate, bent, haze).rgb;
    }

    // Dark glass holds what is bright down, light glass lifts what is dark, and both keep its colour.
    float luma = dot(body, LUMA);
    float3 chroma = body - luma;
    float hold = 1.0 - 0.73 * luma;
    float slope = lerp(0.955, lerp(0.504, hold, shade), veil);
    float keen = lerp(1.06, lerp(0.96, hold * (1.69 - 0.39 * hold), shade), veil);
    float3 glass = 0.125 + 0.395 * (1.0 - shade) * veil + luma * slope + keen * chroma;
    // A large sheet scatters more, less so toward its rim.
    float shoulder = lerp(0.015, 0.05 * shade, abs(field.n.y)) * rise;
    glass += bulk * veil * (lerp(0.03 - 0.032 * luma, -0.009, shade) - shoulder - 0.032 * (1.0 - shade) * chroma);
    glass = lerp(glass, lerp(1.0, float3(0.092, 0.096, 0.115), shade), mood.z * presence);

    float lit = gleam(inside, field.n.y) * material.z * presence;
    glass = saturate(lerp(glass, glass * lerp(1.267, 0.912, veil) + lerp(0.2, 0.147, veil), lit));
    [branch] if (touch.w > 0.0) {
        // It does not lie on the glass as white would: the glass itself gets brighter and more colourful.
        float dodge = 1.0 - lerp(0.7, lerp(0.4, 0.75, shade), veil);
        glass = lerp(glass, saturate(vivid(glass, 1.2) + 0.05), flight.y);
        glass = lerp(glass, saturate(vivid(glass, 1.5) / dodge), saturate(0.3935 * spot + front * (0.29 * rise * rise + 0.23 * lit)));
    }
    glass += (grain(at.xy) - 0.5) / 255.0;

    // It comes and goes with less and less of what makes it glass, and what it carries stays whole.
    float there = smoothstep(0.0, 0.35, presence);
    float4 ink = 0.0;
    [branch] if (fade.x > 0.0) ink = carried(from_face, from_map, p - field.n * bend_at(inside, ball, 0.5 * ball * (1.0 - loose)), fade.y) * fade.x;
    float4 beside = ink * loose * (1.0 - cover);
    [branch] if (fade.z > 0.0) {
        float4 top = carried(into_face, into_map, p - field.n * bend_at(inside, ball, ball), fade.w) * fade.z;
        ink = top + ink * (1.0 - top.a);
    }
    float4 all = ink + float4(saturate(glass), 1.0) * there * (1.0 - ink.a);
    all = all * cover + beside;
    return (all + ground * (1.0 - all.a)) * around.w;
}

// A solid thumb in the hand is a clear lens: all of what lies beneath it is there, bent hard at the rim.
// `form_[0]`: radius, bevel, bend; `mood.w`: how far it is lifted.
float4 lens(float4 at : SV_Position) : SV_Target {
    float lift = min(mood.w, 1.0);
    float2 p = at.xy / SCALE, q = p - box_[0].xy, h = box_[0].zw;
    float3 f = round_box(q, h, form_[0].x);
    float inside = -f.x;
    float cover = saturate(0.5 + inside * SCALE);
    // Two soft edges, four apart, make the light that comes back from below.
    float low = round_box(q - float2(0.0, 8.0), h, form_[0].x).x;
    float ring = max(tail(low * 0.2357) - tail((low + 4.0) * 0.2357), 0.0) * lift * lerp(0.1, lerp(0.15, 0.4, mood.y), material.w);
    // The line around it lies on its outline, and is stronger at the sides.
    float deep = inside + 2.0 / 3.0;
    float band = saturate(0.5 + deep * SCALE) * saturate(0.5 + (1.0 - deep) * SCALE);
    float edge = deep < 1.0 ? band * (1.0 - 0.75 * max(deep, 0.0)) * lift * max(2.0 / 3.0, (abs(f.y) + 0.5) * 2.0 / 3.0) : 0.0;
    float around_it = ring + (1.0 - ring) * 0.34 * edge;
    [branch] if (cover <= 0.0) return float4(0.0, 0.0, 0.0, around_it) * around.w;
    // It looks around itself, and less so the further it is lifted.
    float inner = bend_at(inside, form_[0].y, form_[0].z);
    float2 a = to_plate(p + f.yz * (bend_at(max(inside + inner, 0.0), 36.0, material.y) - inner));
    float haze = material.x * SCALE;
    float3 color;
    [branch] if (haze < 0.3) color = plate.SampleLevel(smooth_clamp, a, 0.0).rgb;
    else color = frosted(plate, a, haze).rgb;
    color = (color + 0.1 * material.w * (1.0 - dot(color, LUMA)) * lift) * (1.0 - ring);
    color *= max(1.0 - edge * 0.3 * (3.0 - 2.0 * color), 0.0);
    color = lerp(color, tint.rgb, tint.a);
    // Its shoulder shades what is right below it, and the far edge catches a light.
    float under = round_box(q - float2(0.0, 7.0 * lift), h, form_[0].x).x;
    color *= 1.0 - 0.06 * lift * tail(-under / max(3.0 * lift, 0.01));
    float shine = gleam(max(inside, 0.0), f.z) * material.z * lift;
    color += shine * (0.176 * color + 0.147 - 0.264 * dot(color, LUMA));
    return float4(saturate(color) * cover, cover + (1.0 - cover) * around_it) * around.w;
}
