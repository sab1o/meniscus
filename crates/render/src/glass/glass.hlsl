// Liquid glass over a picture of what is behind the window, and the contents it carries. Compile with
// dev/shaders.ps1: the bytecode is kept beside this file, nothing is compiled at run time.
//
// Lengths and places are in DIPs, y down, from the corner of the target. The output is premultiplied.

cbuffer Frame : register(b0) {
    float4 box_[2];    // centre, half size; a zero half size means there is none
    float4 form_[2];   // corner radius, width of the bezel, how far it pulls, shorter side
    float4 mood;       // 0 clear or 1 regular, 0 light or 1 dark, how solid it is, how much of the glass is there
    float4 tint;       // a straight colour in the glass
    float4 material;   // blur of the sharp view, of the frosted one (a thumb: how far it looks around itself), shine, 1 for a small thumb
    float4 around;     // shadow, reach in which two shapes merge, pixels per DIP, opacity of all
    float4 behind;     // where the picture lies: x, y, width, height
    float4 from_map;   // the button's face: origin, scale
    float4 into_map;   // the sheet's contents: origin, scale
    float4 fade;       // face opacity and blur, contents opacity and blur
    float4 touch;      // a light in the glass: where, how far it reaches, how bright it is there
    float4 flight;     // how high a lens the glass and what it carries are on their way, how much of the view is the frosted one, how far a thumb splits colours, how calm it is under words
};
Texture2D plate : register(t0);
Texture2D from_face : register(t1);
Texture2D into_face : register(t2);
SamplerState smooth_clamp : register(s0);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
// The least light any glass gives off.
static const float VEIL = 0.1255;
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

// Both shapes as one, and what each point has of either. They run into one only where their edges face each other: where
// one lies in the other nothing swells. After https://github.com/MrFruitDude/liquid-glass
Field field_at(float2 p) {
    Field all;
    float3 f = round_box(p - box_[0].xy, box_[0].zw, form_[0].x);
    all.d = f.x;
    all.n = f.yz;
    all.form = form_[0];
    [branch] if (box_[1].z > 0.0) {
        float3 g = round_box(p - box_[1].xy, box_[1].zw, form_[1].x);
        float reach = max(around.y * (1.0 - dot(f.yz, g.yz)), 0.001);
        float near = max(reach - abs(f.x - g.x), 0.0) / reach;
        float w = 0.5 * near;
        all.d = min(f.x, g.x) - 0.25 * near * near * reach;
        all.n = g.x < f.x ? lerp(g.yz, f.yz, w) : lerp(f.yz, g.yz, w);
        float2 share = exp(-max(float2(f.x, g.x), 0.0) / max(around.y * 0.5, 1.0)) + 1e-5;
        float second = share.y / (share.x + share.y);
        all.form = lerp(form_[0], form_[1], second);
    }
    return all;
}

// 0 up to `from`, then up to 1 at 1.
float past(float v, float from) {
    return saturate((v - from) / (1.0 - from));
}

// Light on the rim: a line on the edge, and a glow that fades inwards.
float rim_at(float depth) {
    return 0.32 * max(1.0 - depth / 1.15, 0.0) + 0.13 * exp(-0.5 * depth);
}

// A tone curve over the brightness of what lies behind, its colour, and some of its detail, more of the bright side of
// it so that highlights still glint. In the middle of a sheet, where `calm` is 1, there is less of that under the words.
float3 regular_glass(float3 wide, float3 sharp, float dark, float calm) {
    float y = dot(wide, LUMA);
    float3 curve = lerp(float3(0.5216, 0.484, 0.0), float3(VEIL, 0.961, -0.361), dark);
    float2 glint = lerp(float2(0.263, 0.045), max(float2(0.325, 0.51) - 0.36 * y, 0.0), dark) * (1.0 - 0.6 * calm);
    float3 detail = sharp - wide;
    return curve.x + y * (curve.y + y * curve.z) + lerp(0.95, 1.07, dark) * (wide - y) + glint.x * max(detail, 0.0) + glint.y * min(detail, 0.0);
}

float3 clear_glass(float3 c) {
    return VEIL + 0.953 * lerp(dot(c, LUMA).xxx, c, 1.115);
}

// The least of a dark or a light veil that words need over glass this bright: white ones in the dark, black ones else.
float scrim_at(float bright, float dark) {
    return lerp(max((0.52 - bright) / max(0.98 - bright, 0.01), 0.0), max((bright - 0.44) / max(bright - 0.06, 0.01), 0.0), dark);
}

float4 pixel(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy / SCALE;
    Field field = field_at(p);
    float presence = mood.w, regular = mood.x, dark = mood.y;
    float large = saturate((field.form.w - 56.0) / 60.0);
    float cover = saturate(0.5 - field.d * SCALE);
    // Around it: its shadow, and the hairline that sets it off from what it lies on along its sides.
    float4 ground = 0.0;
    [branch] if (cover < 1.0) {
        float shadow = around.x * regular * lerp(0.012, lerp(0.11, 0.175, dark), large) / (1.0 + exp(0.1 * (field.d - 8.0 * field.n.y)));
        float line_ = saturate(1.0 - max(field.d, 0.0) / 0.9);
        [branch] if (line_ > 0.0) {
            // A bright picture needs less of it, except around dark glass.
            float bright = smoothstep(0.5, 1.0, dot(plate.SampleLevel(smooth_clamp, to_plate(p + field.n), 0.0).rgb, LUMA));
            float ink = lerp(0.62, 0.3, regular * dark) * (1.0 - 0.5 * bright * (1.0 - regular * dark)) * max(past(abs(field.n.x), 0.5), 0.3 * regular * (1.0 - dark));
            shadow = 1.0 - (1.0 - shadow) * (1.0 - line_ * ink * material.z);
        }
        ground.a = shadow * presence;
    }
    // Where the glass goes, what the button carries is not cut to its outline any more.
    float loose = fade.x > 0.0 ? 1.0 - presence : 0.0;
    [branch] if (cover <= 0.0 && loose <= 0.0) return ground * around.w;

    float inside = max(-field.d, 0.0);
    float ball = min(flight.x, 0.5 * field.form.w);
    float bevel = max(field.form.y, ball);
    float pull = bend_at(inside + 0.6, bevel + 0.6, max(field.form.z * presence, ball));
    float2 bent = to_plate(p) - field.n * pull / behind.zw;
    // The rim of a frosted sheet is as clear as a control; its words begin further in.
    // Very soft glass is soft there as well, or what is bright behind its edge would end in a blot.
    float calm = max(large, flight.w) * smoothstep(lerp(6.0, -14.0, flight.w), lerp(28.0, 24.0, flight.w), inside);
    float soft = material.x * lerp(1.0, calm, regular * flight.y) * presence * SCALE;
    float3 sharp, wide;
    [branch] if (soft < 0.65) {
        // Where the bezel squeezes the picture, as much of it is taken in.
        float change = bend_at(inside + 0.6 + 1.0 / SCALE, bevel + 0.6, max(field.form.z * presence, ball)) - pull;
        float2 dx = (float2(1.0 / SCALE, 0.0) + field.n * field.n.x * change) / behind.zw;
        float2 dy = (float2(0.0, 1.0 / SCALE) + field.n * field.n.y * change) / behind.zw;
        sharp = plate.SampleGrad(smooth_clamp, bent, dx, dy).rgb;
        sharp = lerp(sharp, spline(plate, bent, 0.0).rgb, soft / 0.65);
    } else {
        sharp = frosted(plate, bent, soft).rgb;
    }
    wide = sharp;
    [branch] if (flight.y > 0.0) wide = frosted(plate, bent, material.y * presence * SCALE).rgb;
    float3 through = lerp(sharp, wide, flight.y * (1.0 - regular));
    float3 glass = lerp(clear_glass(through), regular_glass(lerp(sharp, wide, flight.y), sharp, dark, calm), regular);
    // Tinted glass takes its shade from what is behind it: it stays a dye, not a coat of paint.
    [branch] if (tint.a > 0.0) {
        float y = dot(lerp(through, wide, regular * lerp(0.65, 1.0, calm)), LUMA);
        float3 thin = tint.rgb * (0.62 + 0.38 * y);
        thin = max(lerp(dot(thin, LUMA).xxx, thin, 1.17 - 0.17 * y), 0.0);
        float3 dyed = lerp(tint.rgb * (0.79 + 0.21 * y), lerp(tint.rgb, 0.97, 0.127 * y), dark);
        glass = lerp(glass, lerp(thin, dyed, regular), tint.a);
    }
    // What the words need where it is too bright behind them, or too dark: told from all that is around, so that it
    // follows no outlines.
    float there = dot(frosted(plate, bent, 20.0 * SCALE).rgb, LUMA), dye = dot(tint.rgb, LUMA);
    dye = lerp(dye * (0.62 + 0.38 * there), lerp(dye * (0.79 + 0.21 * there), lerp(dye, 0.97, 0.127 * there), dark), regular);
    there = lerp(VEIL + 0.953 * there, lerp(0.5216 + 0.484 * there, VEIL + there * (0.961 - 0.361 * there), dark), regular);
    there = lerp(there, dye, tint.a);
    glass = lerp(glass, lerp(0.98, float3(0.047, 0.063, 0.102), dark), scrim_at(there, dark));
    glass = lerp(glass, lerp(1.0, float3(0.092, 0.096, 0.115), dark), mood.z * presence);

    // Lit where the rim faces the light: clear glass passes on more of it the brighter it is, regular glass less.
    float rim = rim_at(inside) * material.z * presence;
    float3 over = glass - VEIL;
    // All the way round there is a little of it, in the colour of the glass: an edge of light, not of ink.
    float round_ = max(past(abs(field.n.y), 0.5), 0.42);
    glass += rim * round_ * lerp(1.0 + 1.1 * over, 0.9 * (1.0 - 0.55 * over) * (0.7 + 0.9 * saturate(glass)), regular);
    [branch] if (touch.w > 0.0) {
        float2 away = (p - touch.xy) / touch.z;
        glass += touch.w * exp(-0.5 * dot(away, away)) * (1.0 - min(glass, 1.0) + 0.25 * rim);
    }
    glass += (grain(at.xy) - 0.5) / 255.0;

    // It comes and goes with less and less of what makes it glass, and what it carries stays whole.
    float seen = smoothstep(0.0, 0.35, presence);
    float4 ink = 0.0;
    [branch] if (fade.x > 0.0) ink = carried(from_face, from_map, p - field.n * bend_at(inside, ball, 0.5 * ball * (1.0 - loose)), fade.y) * fade.x;
    float4 beside = ink * loose * (1.0 - cover);
    [branch] if (fade.z > 0.0) {
        float4 top = carried(into_face, into_map, p - field.n * bend_at(inside, ball, ball), fade.w) * fade.z;
        ink = top + ink * (1.0 - top.a);
    }
    float4 all = ink + float4(saturate(glass), 1.0) * seen * (1.0 - ink.a);
    all = all * cover + beside;
    return (all + ground * (1.0 - all.a)) * around.w;
}

// Where a mark in the hand looks to, `q` from its middle. Words float higher in it and are drawn in more along its ends;
// what it lies on is drawn in a little and looks around its edge, which shows above and below.
float2 through_mark(float2 q) {
    float2 h = box_[0].zw;
    float r = form_[0].x;
    float3 f = round_box(q, h, r);
    [branch] if (f.x >= 0.0) return q;
    float2 word = q - f.yz * bend_at(-f.x, form_[0].y, form_[0].z);
    float3 at = round_box(word, h, r);
    word -= at.yz * bend_at(-at.x, 11.2, 17.5 * min(mood.w, 1.0));
    float2 page = q - f.yz * bend_at(-f.x, 0.625 * form_[0].y, 0.75 * form_[0].z);
    at = round_box(page, h, r);
    page += at.yz * bend_at(-at.x, 36.0, material.y);
    return float2(word.x, page.y);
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
    [branch] if (material.w < 0.5) a = to_plate(box_[0].xy + through_mark(q));
    float haze = material.x * SCALE;
    float3 color;
    [branch] if (haze < 0.3) color = plate.SampleLevel(smooth_clamp, a, 0.0).rgb;
    else color = frosted(plate, a, haze).rgb;
    // Near the lip it splits colours: a small one along the bend, a mark in a line of reads across what it shows, red at
    // one end and blue at the other.
    [branch] if (flight.z > 0.0 && material.w > 0.5) {
        float2 apart = f.yz * inner * flight.z * bend_at(inside, form_[0].y, 1.0) / behind.zw;
        color.r = (haze < 0.3 ? plate.SampleLevel(smooth_clamp, a - apart, 0.0) : frosted(plate, a - apart, haze)).r;
        color.b = (haze < 0.3 ? plate.SampleLevel(smooth_clamp, a + apart, 0.0) : frosted(plate, a + apart, haze)).b;
    } else if (flight.z > 0.0) {
        float high = form_[0].w, share = saturate(1.0 - 5.0 * inside / high);
        [branch] if (share > 0.0) {
            float2 along = float2(-0.258819 * f.y + 0.965926 * f.z, 0.965926 * f.y + 0.258819 * f.z) * flight.z * high / 19.0;
            float3 split = 0.0;
            [unroll] for (int i = -3; i <= 3; i++) {
                float t = i / 3.0;
                split += float3(0.5 * max(t, 0.0), (1.0 - abs(t)) / 3.0, 0.5 * max(-t, 0.0)) * plate.SampleLevel(smooth_clamp, to_plate(box_[0].xy + through_mark(q + along * t)), 0.0).rgb;
            }
            color = lerp(color, split, share);
        }
    }
    color = (color + 0.1 * material.w * (1.0 - dot(color, LUMA)) * lift) * (1.0 - ring);
    color *= max(1.0 - edge * 0.3 * (3.0 - 2.0 * color), 0.0);
    color = lerp(color, tint.rgb, tint.a);
    // Its shoulder shades what is right below it, and the far edge catches a light.
    float under = round_box(q - float2(0.0, 7.0 * lift), h, form_[0].x).x;
    color *= 1.0 - 0.06 * lift * tail(-under / max(3.0 * lift, 0.01));
    color += 0.35 * (1.0 - color) * 0.45 * gleam(max(inside, 0.0), f.z) * material.z * lift;
    return float4(saturate(color) * cover, cover + (1.0 - cover) * around_it) * around.w;
}

// The edge of a page under which what is scrolled goes: blurred more and more toward it, in the page's colour.
// `box_[0]`: the strip; `form_[0]`: 1 where its edge is above and -1 where it is below, and how far from there nothing
// more of the page is to be read; `tint`: the page's colour.
float4 edge(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy / SCALE;
    float deep = box_[0].w + (p.y - box_[0].y) * form_[0].x;
    float t = saturate((deep - form_[0].y) / max(2.0 * box_[0].w - form_[0].y, 1.0));
    // Three layers, each shorter and softer than the one before.
    float3 there = 1.0 - saturate((t / float3(1.0, 0.74, 0.48) - float3(0.42, 0.34, 0.28)) / float3(0.58, 0.66, 0.72));
    float sigma = sqrt(dot(there, float3(1.44, 9.0, 42.0))) * SCALE;
    float3 c = frosted(plate, to_plate(p), sigma).rgb;
    c = max(lerp(dot(c, LUMA).xxx, c, 1.0 + 0.2 * dot(there, 1.0 / 3.0)), 0.0);
    float much = t < 0.44 ? lerp(0.88, 0.5, t / 0.44) : t < 0.78 ? lerp(0.5, 0.13, (t - 0.44) / 0.34) : lerp(0.13, 0.0, (t - 0.78) / 0.22);
    much = lerp(much, 1.0, saturate(3.3 - 3.3 * deep / max(form_[0].y, 0.001)) * step(0.001, form_[0].y));
    c = lerp(c, tint.rgb, much) + (grain(at.xy) - 0.5) / 255.0;
    return float4(saturate(c), 1.0) * around.w;
}
