// Liquid glass over a picture of what is behind the window, and the contents it carries.
//
// The outline (continuous corners, two droplets joined by a gaussian), the recipe (refraction in a
// bevel, face, luminance cap, rim light, shadow) and the bending of the contents follow UiUi and
// IPR (MIT, https://github.com/ktiays/IPR), by way of Fluent Player's shaders. Compile with
// dev/shaders.ps1: the bytecode is kept beside this file, nothing is compiled at run time.
//
// Every position is in window pixels, y down. The output is premultiplied.

cbuffer Frame : register(b0) {
    float4 sheet_;     // centre, half size
    float4 button_;    // the same; a zero half size means there is none
    float4 outline;    // sheet radius, button radius, joining gaussian, pixels per DIP
    float4 refraction; // amount, bevel height, blur radius (DIPs), rim light
    float4 face;       // black, white, saturation, maximum luminance
    float4 fill;       // straight colour over the face
    float4 shade;      // shadow opacity, radius, drop (DIPs), opacity of the whole
    float4 behind;     // where the picture lies: x, y, width, height
    float4 from_map;   // the button's face: origin, scale
    float4 into_map;   // the sheet's contents: origin, scale
    float4 fade;       // face opacity and gaussian, contents opacity and gaussian (pixels)
    float4 bend;       // displacement and bevel of the contents (DIPs), highlight radius, how
                       // much of the glass is gone from around what it carries
    float4 glow;       // the highlight in the contents' own pixels: x, y, width, height
    float4 glow_ink;   // its straight colour
};
Texture2D scene : register(t0);
Texture2D from_face : register(t1);
Texture2D into_face : register(t2);
SamplerState smooth_clamp : register(s0);

static const float SPAN = 1.516390;
static const float TURN = 2.39996323; // the golden angle

float4 vertex(uint id : SV_VertexID) : SV_Position {
    // Clockwise: the default rasterizer drops the other side.
    float2 p = float2(id & 2, (id << 1) & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

float circular(float2 u) {
    return length(max(SPAN * u - SPAN + 1.0, 0.0)) / SPAN + 1.0 - 1.0 / SPAN;
}

// Distance to one rounded rectangle, then the outward direction.
float3 plate(float2 at, float4 s, float r, float oval) {
    float2 p = at - s.xy, h = s.zw;
    float2 side = float2(p.x < 0.0 ? -1.0 : 1.0, p.y < 0.0 ? -1.0 : 1.0);
    r = max(r, 0.01);
    float extent = r * SPAN;
    // Corners that would meet fall back to circles, so a capsule stays a capsule.
    float2 blend = saturate((SPAN - h / r) / (SPAN - 1.0));
    float2 a = abs(p) - h;
    float2 q = a + lerp(extent, r, max(blend.x, blend.y));
    float2 u = max(0.0, (a + extent) / extent);
    float m = length(u), hi = max(u.x, u.y), t = hi > 0.0 ? min(u.x, u.y) / hi : 0.0;
    float curve = (((-0.5398552 * t + 1.8142069) * t - 1.9336953) * t + 0.3369532) * t + 0.4460091;
    float continuous = m + 1.0 - 1.0 / (1.0 - t * t * saturate(m) * curve);
    float circle = circular(u);
    float turn = u.y > u.x ? 1.0 : -1.0;
    float edge = lerp(lerp(continuous, circle, blend.x), lerp(continuous, circle, blend.y), saturate(0.5 - turn + turn * t)) - 1.0;
    float2 o = max(q, 0.0);
    float2 n = dot(o, o) > 0.0 ? normalize(o) : (q.x > q.y ? float2(1.0, 0.0) : float2(0.0, 1.0));
    n *= side;
    if (oval > 0.0) {
        float2 e = float2(p.x, h.x * p.y / max(h.y, 0.001));
        if (dot(e, e) > 0.0) n = normalize(lerp(n, normalize(e), oval) + 1e-5);
    }
    return float3(min(max(q.x, q.y), 0.0) + extent * edge, n);
}

float3 nearer(float2 p, float oval) {
    float3 a = plate(p, sheet_, outline.x, oval);
    if (button_.z <= 0.0) return a;
    float3 b = plate(p, button_, outline.y, oval);
    return a.x < b.x ? a : b;
}

// The outline with both shapes melted together.
float3 melted(float2 p, float oval) {
    const uint N = 44;
    float3 sum = 0.0;
    [loop] for (uint i = 0; i < N; i++) {
        float2 way;
        sincos(i * TURN, way.y, way.x);
        sum += nearer(p + way * outline.z * sqrt(-2.0 * log(1.0 - (i + 0.5) / N)), oval);
    }
    return float3(sum.x / N, sum.yz / max(length(sum.yz), 0.0001));
}

float3 field(float2 p, float oval) {
    float3 f = nearer(p, oval);
    [branch] if (outline.z >= 0.25) f = melted(p, oval);
    return f;
}

float3 look(float2 p, float lod) {
    float2 edge = 0.5 / behind.zw;
    return scene.SampleLevel(smooth_clamp, clamp((p - behind.xy) / behind.zw, edge, 1.0 - edge), lod).rgb;
}

// The glass itself at a point `d` from its outline, `n` pointing out of it.
float3 body(float2 p, float d, float2 n) {
    float dpi = outline.w;
    // A quarter-circle bevel: flat inside, bending hardest at the rim.
    float t = saturate(1.0 + d / max(refraction.y * dpi, 0.001));
    float2 at = p + n * (1.0 - sqrt(max(1.0 - t * t, 0.0))) * refraction.x * dpi;
    float radius = refraction.z * dpi;
    float3 col = 0.0;
    if (radius > 0.5) {
        float lod = max(log2(radius * 0.55), 0.0), sum = 0.0;
        [loop] for (uint i = 0; i < 16; i++) {
            float g = (i + 0.5) / 16.0, w = exp(-2.0 * g);
            float2 way;
            sincos(i * TURN, way.y, way.x);
            col += look(at + way * sqrt(g) * radius * 1.7, lod) * w;
            sum += w;
        }
        col /= sum;
    } else {
        col = look(at, 0.0);
    }
    const float3 LUMA = float3(0.2126, 0.7152, 0.0722);
    col = lerp(dot(col, LUMA).xxx, col, face.z);
    col = saturate(face.x + col * (face.y - face.x));
    // Compress rather than clip, so a bright picture keeps some shape behind the glass.
    float l = dot(col, LUMA), knee = face.w * 0.72;
    if (l > knee) {
        float kept = knee + (face.w - knee) * (1.0 - exp(-(l - knee) / max(face.w - knee, 0.001)));
        // White held back is grey, and pale colours turn dull. Where the fill has a colour they get as much
        // deeper as they get darker, and white takes a little of the fill.
        float hue = saturate((max(fill.r, max(fill.g, fill.b)) - min(fill.r, min(fill.g, fill.b)) - 0.04) * 6.7);
        float back = (1.0 - kept / l) * hue;
        col *= kept / l;
        // A strong colour is left as it is.
        float pale = 1.0 - saturate(2.0 * (max(col.r, max(col.g, col.b)) - min(col.r, min(col.g, col.b))));
        col = max(lerp(kept.xxx, col, 1.0 + 4.0 * back * pale), 0.0);
        col = lerp(col, fill.rgb * kept / max(dot(fill.rgb, LUMA), 0.001), saturate(1.4 * back) * pale * pale);
    }
    col = lerp(col, fill.rgb, fill.a);
    // Light from above, and its echo along the bottom.
    float rim = smoothstep(-1.5 * max(dpi, 1.0), -0.2, d);
    float key = smoothstep(0.12, 1.0, -n.y) + 0.75 * smoothstep(0.12, 1.0, n.y);
    return saturate(col + refraction.w * rim * (0.16 + key));
}

float4 over(float4 top, float4 under) {
    return top + under * (1.0 - top.a);
}

// The highlight under the contents, in their own pixels.
float4 highlight(float2 c) {
    if (glow_ink.a <= 0.0) return 0.0;
    float2 h = glow.zw * 0.5, q = abs(c - glow.xy - h) - h + bend.z;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - bend.z;
    float a = glow_ink.a * saturate(0.5 - d);
    return float4(glow_ink.rgb * a, a);
}

float4 show(Texture2D s, float4 map, float2 p, float sigma, bool lit) {
    float2 size;
    s.GetDimensions(size.x, size.y);
    float2 zoom = max(abs(map.zw), 1e-4);
    uint n = sigma > 0.3 ? 28 : 1;
    float lod = log2(max(max(1.0 / zoom.x, 1.0 / zoom.y) * max(1.0, sigma * 0.55), 1.0));
    float4 sum = 0.0;
    [loop] for (uint i = 0; i < n; i++) {
        float2 o = 0.0;
        if (n > 1) {
            sincos(i * TURN, o.y, o.x);
            o *= sigma * sqrt(-2.0 * log(1.0 - (i + 0.5) / n));
        }
        float2 c = (p + o - map.xy) / zoom;
        if (all(c > 0.0) && all(c < size)) {
            float4 ink = s.SampleLevel(smooth_clamp, c / size, lod);
            sum += lit ? over(ink, highlight(c)) : ink;
        }
    }
    return sum / n;
}

float4 pixel(float4 at : SV_Position) : SV_Target {
    float2 p = at.xy;
    float dpi = outline.w;
    float3 f = field(p, 0.0);
    float cover = saturate(0.5 - f.x), shadow = 0.0;
    if (shade.x > 0.0 && cover < 1.0) {
        float s = field(p - float2(0.0, shade.z * dpi), 0.0).x / (shade.y * dpi);
        shadow = shade.x * (1.0 - smoothstep(-1.0, 1.6, s));
    }
    if (cover <= 0.0) return float4(0.0, 0.0, 0.0, shadow) * shade.w;
    float3 col = body(p, f.x, f.yz);
    // The contents bend under the edge they are passing.
    float2 q = p;
    float whole = 1.0;
    if (bend.x < -0.002) {
        float3 g = field(p, 0.5);
        float t = saturate(-g.x / max(bend.y * dpi, 0.001));
        q += g.yz * (1.0 - sqrt(max(1.0 - (1.0 - t) * (1.0 - t), 0.0))) * dpi * bend.x;
        // Words pulled far apart are no words: they go before they get there.
        whole = 1.0 - smoothstep(1.5, 9.0, length(q - p) / dpi);
    }
    float4 ink = 0.0;
    if (fade.x > 0.0) ink = show(from_face, from_map, q, fade.y, false) * fade.x;
    if (fade.z > 0.0) ink = over(show(into_face, into_map, q, fade.w, true) * fade.z, ink);
    ink *= whole;
    float a = 1.0 - (1.0 - ink.a) * bend.w;
    col = ink.rgb + col * (1.0 - ink.a) * (1.0 - bend.w);
    // Half a step of noise keeps the blurred picture from showing bands.
    float noise = frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715)))) - 0.5;
    col = saturate(col + noise / 255.0 * a);
    return float4(col * cover, a * cover + (1.0 - cover) * shadow) * shade.w;
}
