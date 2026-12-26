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
// Where the samples lie: spirals by the golden angle (2.39996323), the first two spread as a gaussian of 1, the
// third over a disc of 1 with what each counts.
static const float2 MELT[44] = {
    float2(0.1511866, 0.0000000), float2(-0.1942111, 0.1779133), float2(0.0299032, -0.3407319), float2(0.2477290, 0.3231186),
    float2(-0.4574181, -0.0809108), float2(0.4360369, -0.2773710), float2(-0.1467849, 0.5460326), float2(-0.2817777, -0.5425459),
    float2(0.6154625, 0.2247659), float2(-0.6447008, 0.2661231), float2(0.3129833, -0.6688272), float2(0.2329611, 0.7427168),
    float2(-0.7073620, -0.4099307), float2(0.8361428, -0.1838236), float2(-0.5142824, 0.7315138), float2(-0.1197683, -0.9242438),
    float2(0.7413576, 0.6248169), float2(-1.0061603, 0.0416079), float2(0.7403866, -0.7367836), float2(-0.0499857, 1.0809877),
    float2(-0.7175881, -0.8599103), float2(1.1478230, 0.1544380), float2(-0.9823838, 0.6835170), float2(0.2712642, -1.2057965),
    float2(0.6342809, 1.1069047), float2(-1.2540990, -0.4000918), float2(1.2327180, -0.5695470), float2(-0.5407141, 1.2920088),
    float2(-0.4889082, -1.3592895), float2(1.3189269, 0.6931910), float2(-1.4864313, 0.3918185), float2(0.8580288, -1.3344319),
    float2(0.2774713, 1.6145262), float2(-1.3383802, -1.0365169), float2(1.7449631, -0.1445666), float2(-1.2314102, 1.3311183),
    float2(0.0091766, -1.8810872), float2(1.3140079, 1.4485020), float2(-2.0306315, -0.1881985), float2(1.7010274, -1.2910191),
    float2(-0.4027271, 2.2137444), float2(-1.2755651, -2.0270006), float2(2.5070634, 0.6870822), float2(-2.6623294, 1.3662635)
};
static const float2 SOFT[28] = {
    float2(0.1898342, 0.0000000), float2(-0.2446905, 0.2241565), float2(0.0378112, -0.4308392), float2(0.3144298, 0.4101179),
    float2(-0.5829040, -0.1031075), float2(0.5580141, -0.3549629), float2(-0.1886920, 0.7019248), float2(-0.3639588, -0.7007805),
    float2(0.7990197, 0.2918007), float2(-0.8415442, 0.3473772), float2(0.4109355, -0.8781453), float2(0.3077954, 0.9813003),
    float2(-0.9409461, -0.5452975), float2(1.1204611, -0.2463302), float2(-0.6947006, 0.9881401), float2(-0.1632112, -1.2594895),
    float2(1.0200873, 0.8597307), float2(-1.3993962, 0.0578694), float2(1.0422023, -1.0371305), float2(-0.0713247, 1.5424621),
    float2(-1.0399645, -1.2462250), float2(1.6937735, 0.2278948), float2(-1.4809415, 1.0304005), float2(0.4196777, -1.8655093),
    float2(1.0139178, 1.7694219), float2(-2.0941539, -0.6680922), float2(2.1963066, -1.0147493), float2(-1.0954005, 2.6174035)
};
static const float2 DISC[16] = {
    float2(0.1767767, 0.0000000), float2(-0.2257722, 0.2068258), float2(0.0345581, -0.3937712), float2(0.2845712, 0.3711728),
    float2(-0.5222232, -0.0923739), float2(0.4946954, -0.3146847), float2(-0.1654659, 0.6155250), float2(-0.3155615, -0.6075944),
    float2(0.6846422, 0.2500302), float2(-0.7122561, 0.2940090), float2(0.3433545, -0.7337286), float2(0.2537302, 0.8089320),
    float2(-0.7647459, -0.4431859), float2(0.8971340, -0.1972324), float2(-0.5475069, 0.7787722), float2(-0.1264868, -0.9760897)
};
static const float COUNTS[16] = { 0.1358944, 0.1199264, 0.1058347, 0.0933988, 0.0824241, 0.0727390, 0.0641920, 0.0566492, 0.0499928, 0.0441185, 0.0389344, 0.0343595, 0.0303221, 0.0267592, 0.0236149, 0.0208401 };

float4 vertex(uint id : SV_VertexID) : SV_Position {
    // Clockwise: the default rasterizer drops the other side.
    float2 p = float2(id & 2, (id << 1) & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}

float circular(float2 u) {
    return length(max(SPAN * u - SPAN + 1.0, 0.0)) / SPAN + 1.0 - 1.0 / SPAN;
}

// Distance to one rounded rectangle, then the outward direction, and that direction half way to an ellipse's.
struct Edge {
    float d;
    float2 n, oval;
};
Edge plate(float2 at, float4 s, float r) {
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
    Edge out_;
    out_.d = min(max(q.x, q.y), 0.0) + extent * edge;
    out_.n = n;
    out_.oval = n;
    // Only contents that bend ask for it.
    [branch] if (bend.x < -0.002) {
        float2 e = float2(p.x, h.x * p.y / max(h.y, 0.001));
        if (dot(e, e) > 0.0) out_.oval = normalize(lerp(n, normalize(e), 0.5) + 1e-5);
    }
    return out_;
}

Edge nearer(float2 p) {
    Edge a = plate(p, sheet_, outline.x);
    if (button_.z > 0.0) {
        Edge b = plate(p, button_, outline.y);
        if (b.d <= a.d) a = b;
    }
    return a;
}

// The outline with both shapes melted together.
Edge melted(float2 p) {
    Edge sum = (Edge)0;
    [loop] for (uint i = 0; i < 44; i++) {
        Edge e = nearer(p + MELT[i] * outline.z);
        sum.d += e.d;
        sum.n += e.n;
        sum.oval += e.oval;
    }
    sum.d /= 44.0;
    sum.n /= max(length(sum.n), 0.0001);
    sum.oval /= max(length(sum.oval), 0.0001);
    return sum;
}

// The outline, exact from `deep` pixels inside to `far` outside of it. Beyond, nothing asks for more than on which
// side a pixel is: no sample lies more than three gaussians away, so there is nothing to melt.
Edge field(float2 p, float deep, float far) {
    Edge f = nearer(p);
    float reach = 3.3 * outline.z + 2.0;
    [branch] if (outline.z >= 0.25 && f.d > -deep - reach && f.d < far + reach) f = melted(p);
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
        float lod = max(log2(radius * 0.55), 0.0);
        [loop] for (uint i = 0; i < 16; i++) col += look(at + DISC[i] * radius * 1.7, lod) * COUNTS[i];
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
        float2 o = n > 1 ? SOFT[i] * sigma : 0.0;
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
    // How deep the bevel and the rim light go, or the bending of the contents.
    float deep = max(max(refraction.y, bend.y), 1.5) * max(dpi, 1.0);
    Edge f = field(p, deep, 0.5);
    float cover = saturate(0.5 - f.d), shadow = 0.0;
    if (shade.x > 0.0 && cover < 1.0) {
        float s = field(p - float2(0.0, shade.z * dpi), shade.y * dpi, 1.6 * shade.y * dpi).d / (shade.y * dpi);
        shadow = shade.x * (1.0 - smoothstep(-1.0, 1.6, s));
    }
    if (cover <= 0.0) return float4(0.0, 0.0, 0.0, shadow) * shade.w;
    float3 col = body(p, f.d, f.n);
    // The contents bend under the edge they are passing.
    float2 q = p;
    float whole = 1.0;
    if (bend.x < -0.002) {
        float t = saturate(-f.d / max(bend.y * dpi, 0.001));
        q += f.oval * (1.0 - sqrt(max(1.0 - (1.0 - t) * (1.0 - t), 0.0))) * dpi * bend.x;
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
