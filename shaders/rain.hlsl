//
//  rain.hlsl — Rain on a fogged window at night.
//  HLSL port of Shaders.metal from github.com/mariuszostrowski/rain (MIT).
//  Glass space: x = 0…aspect, y = 0…1 (top → bottom). uv = 0…1, y down.
//

// Must match renderer.rs (Uniforms)
cbuffer Uniforms : register(b0) {
    float4 Ua; // aspect, time, dt, fogInit
    float4 Ub; // drawableW, drawableH, waterW, waterH
    float4 Uc; // photoAspect, hasPhoto, photoExposure, refraction
    float4 Ud; // fogTau, wetTau, fogStrength, seed
    float4 Ue; // scene params
    float4 Uf; // parallax: street offset (uv), bokeh offset (glass units)
    float4 Uk; // parallax: glass offset (uv), glass zoom, street zoom
    float4 Ug; // neon clock region: x, y, width, height (glass units)
    float4 Uh; // clock brightness, clock enabled, heavy rain, drop squash
    float4 Um; // scene kind, shape-layer weights: sharp, soft, haze
};

// D3D11's SV_InstanceID ignores StartInstanceLocation, so the base is passed here.
cbuffer DrawCB : register(b1) { uint baseInstance; uint3 _pad; };

cbuffer BlurCB : register(b2) { float2 texel; float sigma; float radius; };

struct Inst2 { float4 a; float4 b; };
struct ShapeInstance { float4 a; float4 b; float4 c; float4 d; };

SamplerState s : register(s0);

static const float2 kQuad[4] = { float2(-1.0, -1.0), float2(1.0, -1.0), float2(-1.0, 1.0), float2(1.0, 1.0) };
static const float PI = 3.14159265;

// ───────────────────────── noise ─────────────────────────

float hash12(float2 p) {
    float3 p3 = frac(float3(p.xyx) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return frac((p3.x + p3.y) * p3.z);
}

float3 hash32(float2 p) {
    float3 p3 = frac(float3(p.xyx) * float3(0.1031, 0.1030, 0.0973));
    p3 += dot(p3, p3.yxz + 33.33);
    return frac((p3.xxy + p3.yzz) * p3.zyx);
}

float vnoise(float2 p) {
    float2 i = floor(p);
    float2 f = frac(p);
    float2 u = f * f * (3.0 - 2.0 * f);
    float a = hash12(i);
    float b = hash12(i + float2(1.0, 0.0));
    float c = hash12(i + float2(0.0, 1.0));
    float d = hash12(i + float2(1.0, 1.0));
    return lerp(lerp(a, b, u.x), lerp(c, d, u.x), u.y);
}

float fbm(float2 p, int octaves) {
    float v = 0.0, amp = 0.5;
    [loop] for (int i = 0; i < octaves; i++) {
        v += amp * vnoise(p);
        p = p * 2.03 + float2(17.1, 9.7);
        amp *= 0.5;
    }
    return v;
}

float3 aces(float3 x) {
    return saturate((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14));
}

float2 glassToClip(float2 g, float aspect) {
    return float2(g.x / aspect * 2.0 - 1.0, 1.0 - g.y * 2.0);
}

// ───────────────────────── fullscreen ─────────────────────────

struct FSOut {
    float4 position : SV_Position;
    float2 uv : TEXCOORD0;
};

FSOut fullscreenVertex(uint vid : SV_VertexID) {
    float2 p = float2(float((vid << 1) & 2), float(vid & 2));
    FSOut o;
    o.position = float4(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = float2(p.x, 1.0 - p.y);
    return o;
}

// ───────────────────────── blur / downsample (replaces MPS) ─────────────────────────

Texture2D blurSrc : register(t0);

// Separable gaussian, two taps per bilinear fetch.
float4 blurFragment(FSOut i) : SV_Target {
    float inv = 1.0 / (2.0 * sigma * sigma);
    float4 acc = blurSrc.SampleLevel(s, i.uv, 0);
    float wsum = 1.0;
    int r = (int)radius;
    [loop] for (int k = 1; k <= r; k += 2) {
        float w1 = exp(-k * k * inv);
        float w2 = exp(-(k + 1) * (k + 1) * inv);
        float w = w1 + w2;
        float off = k + w2 / w;
        acc += (blurSrc.SampleLevel(s, i.uv + texel * off, 0) + blurSrc.SampleLevel(s, i.uv - texel * off, 0)) * w;
        wsum += 2.0 * w;
    }
    return acc / wsum;
}

// 4 bilinear taps: a box filter for 2–3× reductions. texel = destination texel size.
float4 downFragment(FSOut i) : SV_Target {
    float2 d = texel * 0.25;
    return 0.25 * (blurSrc.SampleLevel(s, i.uv + float2(-d.x, -d.y), 0) + blurSrc.SampleLevel(s, i.uv + float2(d.x, -d.y), 0)
                 + blurSrc.SampleLevel(s, i.uv + float2(-d.x, d.y), 0) + blurSrc.SampleLevel(s, i.uv + float2(d.x, d.y), 0));
}

// ───────────────────────── 1. scene ─────────────────────────

float3 proceduralStreet(float2 g, float aspect, float4 P) {
    float vanish = P.x;
    float horizon = P.y;
    float warmth = P.z;
    float sk = P.w;
    float y = g.y;
    float xn = g.x / aspect;
    float side = saturate(abs(xn - vanish) / max(vanish, 1.0 - vanish));

    float3 hazeColor = lerp(float3(0.020, 0.028, 0.050), float3(0.060, 0.030, 0.012), warmth);
    float haze = exp(-abs(y - horizon) * 7.0);
    float3 col = lerp(float3(0.004, 0.006, 0.012), float3(0.010, 0.010, 0.016), y);
    col += hazeColor * haze;

    float skyline = horizon - (0.06 + 0.42 * side * side) * (0.7 + 0.6 * fbm(float2(g.x * 1.7 + sk, 2.3), 3));
    float building = smoothstep(skyline - 0.05, skyline + 0.05, y) * (1.0 - smoothstep(horizon, horizon + 0.12, y));
    float3 facade = float3(0.010, 0.009, 0.010)
                  + hazeColor * 0.75 * pow(fbm(g * float2(2.5, 1.8) + 4.0 + sk, 3), 3.0);
    col = lerp(col, facade, building * 0.9);

    float road = smoothstep(horizon - 0.01, horizon + 0.10, y);
    float streak = fbm(float2(g.x * 4.0 + sk, y * 0.6 + 1.0), 3);
    float3 asphalt = float3(0.012, 0.011, 0.012)
                   + hazeColor * haze * 1.5
                   + hazeColor * 0.5 * streak * (1.0 - side * 0.5) * exp(-(y - horizon) * 2.0);
    return lerp(col, asphalt, road);
}

float3 riverBackground(float2 g, float t, float4 P) {
    float hz = P.x, sk = P.y;
    float y = g.y;
    float3 col = float3(0.004, 0.007, 0.016) * (1.2 - y);
    col += float3(0.04, 0.024, 0.012) * exp(-abs(y - hz) * 9.0);

    float bx = g.x * 9.0;
    float h0 = fbm(float2(floor(bx) / 9.0 * 3.0 + 2.0 + sk, 5.0), 2);
    float h1 = fbm(float2(floor(bx + 1.0) / 9.0 * 3.0 + 2.0 + sk, 5.0), 2);
    float skyLine = hz - (0.05 + 0.20 * lerp(h0, h1, smoothstep(0.88, 1.0, frac(bx))));
    float bld = smoothstep(skyLine - 0.004, skyLine + 0.004, y) * (1.0 - smoothstep(hz - 0.003, hz + 0.003, y));
    float win = smoothstep(0.6, 0.85, fbm(float2(g.x * 35.0, y * 45.0) + sk, 2)) * bld;
    col = col * (1.0 - bld * 0.75) + bld * float3(0.006, 0.006, 0.008) + win * float3(0.08, 0.055, 0.028);

    float water = smoothstep(hz - 0.002, hz + 0.004, y);
    float dy = max(y - hz, 0.0);
    float ripple = fbm(float2(g.x * 4.0, pow(dy, 0.6) * 120.0 + t * 0.35), 3);
    float3 wcol = float3(0.003, 0.007, 0.011) + float3(0.03, 0.018, 0.01) * exp(-dy * 8.0) * ripple;
    col = lerp(col, wcol, water);

    col *= 1.0 - smoothstep(0.925, 0.945, y) * 0.75;
    return col;
}

float rainRings(float2 g, float aspect, float t, float hz, float heavy) {
    const float camH = 8.0, f = 0.9;
    float dy = max(g.y - hz, 0.006);
    float onWater = step(hz + 0.006, g.y) * (1.0 - step(0.925, g.y));
    float z = camH * f / dy;
    float x = (g.x - aspect * 0.5) * z / f;
    float fade = 1.0 - smoothstep(40.0, 90.0, z);
    float total = 0.0;
    [unroll] for (int layer = 0; layer < 2; layer++) {
        float fl = float(layer);
        float cell = 1.1 + fl * 0.45;
        float2 w = float2(x, z) / cell + float2(fl * 17.3, fl * 5.1);
        float2 id = floor(w);
        float2 fp = frac(w);
        float3 h = hash32(id + 7.0 * fl);
        float2 c = 0.25 + 0.5 * h.xy;
        float period = (0.7 + 1.0 * h.z) * lerp(1.0, 0.45, heavy);
        float phase = hash12(id * 1.7 + 3.0 + fl);
        float age = frac(t / period + phase) * period;
        float d = length((fp - c) * cell);
        float r = age * 0.75;
        float life = saturate(1.0 - age / 0.7);
        float wd = max(fwidth(d) * 1.2, 0.015);
        float ring = (1.0 - smoothstep(0.0, wd, abs(d - r))) * life * life;
        float ring2 = (1.0 - smoothstep(0.0, wd, abs(d - r * 0.55))) * life * life * 0.5;
        float splash = (1.0 - smoothstep(0.0, max(fwidth(d) * 1.5, 0.03), d)) * saturate(1.0 - age / 0.08);
        total += ring + ring2 + splash * 1.5;
    }
    return total * fade * onWater;
}

float3 tokyoBackground(float2 g, float4 P) {
    float vx = P.x, vy = P.y;
    float3 col = float3(0.006, 0.004, 0.010);
    float dvp = length(float2((g.x - vx) / 0.45, (g.y - vy + 0.25) / 0.45));
    col += exp(-dvp * 2.2) * float3(0.09, 0.03, 0.12);
    float road = smoothstep(vy - 0.005, vy + 0.03, g.y);
    return col * (1.0 - road * 0.3) + road * float3(0.004, 0.004, 0.007);
}

float3 towersBackground(float2 g, float t, float4 P) {
    float hz = P.y;
    float y = g.y;
    float up = saturate((hz - y) / hz);
    float3 col = float3(0.0015, 0.0025, 0.008) * (0.5 + 0.5 * up)
               + float3(0.010, 0.014, 0.030) * exp(-abs(y - hz) * 9.0)
               + float3(0.016, 0.009, 0.004) * exp(-abs(y - hz) * 30.0);
    float clouds = smoothstep(0.5, 0.8, fbm(float2(g.x * 1.6 + 3.0 + t * 0.004, y * 5.0 + 1.0), 4))
                 * exp(-max(hz - y, 0.0) * 6.0) * step(y, hz);
    col += clouds * float3(0.010, 0.011, 0.018);
    float below = smoothstep(hz - 0.002, hz + 0.02, y);
    return lerp(col, float3(0.0015, 0.002, 0.004) + float3(0.005, 0.006, 0.010) * exp(-(y - hz) * 16.0), below);
}

float3 landingBackground(float2 g, float t, float4 P) {
    float hz = P.x;
    float y = g.y;
    float clouds = fbm(float2(g.x * 1.2 + 3.0 + P.y + t * 0.003, y * 3.5 + 2.0 + P.y * 0.37), 5);
    float up = saturate((hz - y) / hz);
    float3 col = float3(0.004, 0.005, 0.009) * (0.5 + 0.5 * up)
               + float3(0.045, 0.032, 0.025) * exp(-max(hz - y, 0.0) * 4.0) * (0.5 + 0.8 * clouds) * step(y, hz);
    float field = smoothstep(hz - 0.003, hz + 0.01, y);
    float wet = 0.6 + 0.4 * fbm(float2(g.x * 6.0, y * 40.0), 3);
    float3 ground = float3(0.003, 0.004, 0.005) + float3(0.016, 0.013, 0.012) * exp(-(y - hz) * 7.0) * wet;
    return lerp(col, ground, field);
}

float3 airportBackground(float2 g, float t, float4 P) {
    float hz = P.x, seed = P.y, warm = P.z;
    float y = g.y;
    float clouds = fbm(float2(g.x * 1.1 + seed + t * 0.003, y * 3.2 + seed * 0.3), 5);
    float3 glow = lerp(float3(0.034, 0.034, 0.040), float3(0.060, 0.034, 0.018), warm);
    float up = saturate((hz - y) / hz);
    float3 sky = float3(0.003, 0.004, 0.008) * (0.4 + 0.6 * up)
               + glow * exp(-max(hz - y, 0.0) * 3.5) * (0.45 + 0.9 * clouds);
    float field = smoothstep(hz - 0.002, hz + 0.006, y);
    float wet = 0.55 + 0.45 * fbm(float2(g.x * 5.0 + 3.0, y * 30.0), 3);
    float3 ground = float3(0.004, 0.004, 0.005) + glow * 0.35 * exp(-(y - hz) * 6.0) * (0.7 + 0.3 * wet);
    return lerp(sky, ground, field);
}

// Traffic: must match scenes/traffic.rs
static const float kTrafficCamH = 1.15;
static const float kTrafficFocal = 0.92;
static const float kMirrorFocal = 0.30;

float4 trafficMirror(float aspect) {
    float hw = min(aspect * 0.16, 0.27);
    return float4(aspect - 0.035 - hw, 0.115, hw, 0.085);
}

float sdRoundBox(float2 p, float2 b, float r) {
    float2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

float mirrorHousing(float2 g, float aspect) {
    float4 M = trafficMirror(aspect);
    float box = sdRoundBox(g - M.xy, M.zw, 0.04);
    float stalk = sdRoundBox(g - float2(M.x, (M.y - 0.05) * 0.5), float2(0.02, (M.y + 0.05) * 0.5), 0.005);
    return min(box, stalk);
}

float mirrorGlass(float2 g, float aspect) {
    float4 M = trafficMirror(aspect);
    return sdRoundBox(g - M.xy, M.zw - 0.012, 0.03);
}

float3 trafficStreet(float2 g, float vx, float hz, float f, float warm, float sk, float odo, float dir, float pix) {
    float2 q = (g - float2(vx, hz)) * (kTrafficFocal / f);
    float y = q.y;
    float side = saturate(abs(q.x) / 0.9);
    float3 hazeColor = lerp(float3(0.020, 0.028, 0.050), float3(0.060, 0.030, 0.012), warm);
    float haze = exp(-abs(y) * 7.0);
    float3 col = lerp(float3(0.004, 0.006, 0.012), float3(0.010, 0.010, 0.016), saturate(y + 0.5)) + hazeColor * haze;

    float skyline = -(0.05 + 0.38 * side * side) * (0.7 + 0.6 * fbm(float2(q.x * 1.7 + sk, 2.3), 3));
    float building = smoothstep(skyline - 0.05, skyline + 0.05, y) * (1.0 - smoothstep(0.0, 0.10, y));
    float3 facade = float3(0.010, 0.009, 0.010)
                  + hazeColor * 0.75 * pow(fbm(float2(q.x * 2.5, y * 1.8) + 4.0 + sk, 3), 3.0);
    col = lerp(col, facade, building * 0.9);

    float road = smoothstep(-0.01, 0.08, y);
    float streak = fbm(float2(q.x * 4.0 + sk, y * 0.6 + 1.0), 3);
    float3 asphalt = float3(0.012, 0.011, 0.012) + hazeColor * haze * 1.6
                   + hazeColor * 0.6 * streak * (1.0 - side * 0.4) * exp(-y * 2.0);
    col = lerp(col, asphalt, road);

    if (y > 0.003) {
        float gd = kTrafficCamH * kTrafficFocal / y;
        float wx = q.x * gd / kTrafficFocal;
        float soft = pix * kTrafficFocal / f + 0.004;
        float wpx = soft * gd / kTrafficFocal;
        float sz = soft * gd * gd / (kTrafficCamH * kTrafficFocal);
        float z = odo + dir * gd;
        float mc = frac((z - 1.5) / 9.0 + 0.5) * 9.0 - 4.5;
        float dash = 1.0 - smoothstep(1.5 - sz, 1.5 + sz, abs(mc));
        dash = lerp(dash, 0.333, saturate(sz * 0.5));
        float lanesL = saturate((0.09 + wpx - abs(wx + 1.75)) / (2.0 * wpx))
                     + saturate((0.09 + wpx - abs(wx - 1.75)) / (2.0 * wpx));
        float edges = saturate((0.10 + wpx - abs(wx + 5.35)) / (2.0 * wpx))
                    + saturate((0.10 + wpx - abs(wx - 5.35)) / (2.0 * wpx));
        float lit = 0.10 + 0.10 * exp(-gd / 14.0) + 0.30 * exp(-gd / 50.0);
        float marks = (lanesL * dash + edges) * lit * (1.0 - smoothstep(140.0, 200.0, gd)) * smoothstep(0.003, 0.01, y);
        col += marks * (float3(0.9, 0.88, 0.82) * 0.6 + hazeColor * 4.0);
    }
    return col;
}

Texture2D photo  : register(t0);
Texture2D clock0 : register(t1);
Texture2D clock1 : register(t2);
Texture2D clock2 : register(t3);
Texture2D clock3 : register(t4);
Texture2D shapesSharp : register(t5);
Texture2D shapesSoft  : register(t6);
Texture2D shapesHaze  : register(t7);

float3 photoSample(float2 uv, float viewAspect, float photoAspect, float2 dx, float2 dy) {
    float2 p = uv - 0.5;
    if (viewAspect > photoAspect) p.y *= photoAspect / viewAspect;
    else                          p.x *= viewAspect / photoAspect;
    return photo.SampleGrad(s, p + 0.5, dx, dy).rgb;
}

float3 neonClock(float2 gs) {
    if (Uh.y < 0.5) return float3(0.0, 0.0, 0.0);
    float2 cuv = (gs - Ug.xy) / Ug.zw;
    if (any(cuv < 0.0) || any(cuv > 1.0)) return float3(0.0, 0.0, 0.0);
    float2 core = clock0.SampleLevel(s, cuv, 0).rg;
    float2 glow1 = clock1.SampleLevel(s, cuv, 0).rg;
    float glow2 = clock2.SampleLevel(s, cuv, 0).r;
    float haze = clock3.SampleLevel(s, cuv, 0).r;
    const float3 tube = float3(0.15, 0.78, 1.0);
    const float3 hot = float3(1.0, 0.95, 0.92);
    float3 lit = core.x * (tube * 1.9 + hot * 1.1 * core.x)
               + glow1.x * tube * 2.2
               + glow2 * tube * 1.6
               + haze * tube * 1.2;
    float3 off = core.y * (tube * 0.06 + 0.018) + glow1.y * tube * 0.02;
    return lit * Uh.x + off;
}

float4 sceneFragment(FSOut i) : SV_Target {
    float aspect = Ua.x;
    float t = Ua.y;
    float kind = Um.x;
    float2 uvS = (i.uv - 0.5) / Uk.w + 0.5 + Uf.xy;
    float2 g = float2(uvS.x * aspect, uvS.y);
    float2 dUx = ddx(uvS), dUy = ddy(uvS);
    float2 gScreen = float2(i.uv.x * aspect, i.uv.y);
    bool inMirror = kind > 5.5 && mirrorHousing(gScreen, aspect) < 0.006;
    float3 col;
    if (inMirror) {
        float4 M = trafficMirror(aspect);
        col = trafficStreet(gScreen, M.x, M.y + 0.006, kMirrorFocal, Ue.z, Ud.w * 100.0 + 37.0, Ue.w, -1.0, 2.0 / Ub.y);
    } else if (kind < 0.5) {
        col = Uc.y > 0.5 ? photoSample(uvS, aspect, Uc.x, dUx, dUy) * Uc.z : proceduralStreet(g, aspect, Ue);
    } else if (kind < 1.5) {
        col = riverBackground(g, t, Ue);
    } else if (kind < 2.5) {
        col = tokyoBackground(g, Ue);
    } else if (kind < 3.5) {
        col = towersBackground(g, t, Ue);
    } else if (kind < 4.5) {
        col = landingBackground(g, t, Ue);
    } else if (kind < 5.5) {
        col = airportBackground(g, t, Ue);
    } else {
        col = trafficStreet(g, aspect * Ue.x, Ue.y, kTrafficFocal, Ue.z, Ud.w * 100.0, Ue.w, 1.0, 2.0 / Ub.y);
    }

    if (inMirror) {
        col *= 1.0 - 0.85 * saturate(lerp(shapesSharp.SampleLevel(s, i.uv, 0).a, shapesSoft.SampleLevel(s, i.uv, 0).a, 0.4));
    } else if (kind > 0.5) {
        float4 softA = shapesSoft.SampleLevel(s, i.uv, 0);
        float3 soft = softA.rgb;
        float4 sharpA = shapesSharp.SampleLevel(s, i.uv, 0);
        float3 layer = sharpA.rgb * Um.y + soft * Um.z + shapesHaze.SampleLevel(s, i.uv, 0).rgb * Um.w;
        if (kind < 1.5) {
            float hz = Ue.x;
            float water = smoothstep(hz, hz + 0.01, g.y);
            layer *= lerp(1.0, 0.65 + 0.7 * vnoise(float2(g.x * 180.0, g.y * 900.0 + t * 2.0)), water);
            col += rainRings(g, aspect, t, hz, Uh.z) * (soft * 2.4 + 0.004);
        }
        if (kind > 2.5 && kind < 3.5) {
            float cover = saturate(sharpA.a);
            col = lerp(col, float3(0.002, 0.003, 0.005), cover);
        }
        if (kind > 4.5) {
            col *= 1.0 - saturate(kind > 5.5 ? softA.a : sharpA.a);
        }
        col += layer;
    }
    float2 gs = float2(i.uv.x * aspect, i.uv.y) - Uf.zw;
    if (kind > 5.5) {
        if (inMirror) col += neonClock(gScreen) * 0.8;
    } else {
        col += neonClock(gs);
    }
    return float4(col, 1.0);
}

// ───────────────────────── bokeh ─────────────────────────

StructuredBuffer<Inst2> bokehInst : register(t0);

struct BokehVOut {
    float4 position : SV_Position;
    float2 local : TEXCOORD0;
    float3 color : TEXCOORD1;
    float intensity : TEXCOORD2;
    float2 catDir : TEXCOORD3;
    float seed : TEXCOORD4;
    float2 g : TEXCOORD5;
    float clip : TEXCOORD6;
    float aspect : TEXCOORD7;
};

BokehVOut bokehVertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    Inst2 b = bokehInst[iid + baseInstance];
    float aspect = Ua.x;
    float2 corner = kQuad[vid] * 1.15;
    bool traffic = Um.x > 5.5;
    bool inMirror = traffic && b.b.w >= 10.0;
    float2 g = b.a.xy + (inMirror ? float2(0.0, 0.0) : Uf.zw) + corner * b.a.z;
    BokehVOut o;
    o.position = float4(glassToClip(g, aspect), 0.0, 1.0);
    o.local = corner;
    o.color = b.b.rgb;
    o.intensity = b.a.w;
    o.seed = b.b.w;
    o.catDir = (b.a.xy - float2(aspect * 0.5, 0.5)) / float2(aspect * 0.5, 0.5);
    o.g = g;
    o.clip = traffic ? (inMirror ? 2.0 : 1.0) : 0.0;
    o.aspect = aspect;
    return o;
}

float apertureDist(float2 p, float blades, float rot, float roundness) {
    float r = length(p);
    float seg = 2.0 * PI / blades;
    float a = atan2(p.y, p.x) + rot + 64.0 * PI;
    float local = fmod(a, seg) - 0.5 * seg;
    float poly = r * cos(0.5 * seg) / cos(local);
    return lerp(poly, r, roundness);
}

float4 bokehFragment(BokehVOut i) : SV_Target {
    if (i.clip > 0.5) {
        if (i.clip < 1.5 ? mirrorHousing(i.g, i.aspect) < 0.0 : mirrorGlass(i.g, i.aspect) > 0.0) discard;
    }
    float2 p = i.local;
    if (dot(p, p) > 1.15) discard;                         // outside every disc: skip the shading
    float cat = length(i.catDir);
    float2 cdir = cat > 1e-3 ? i.catDir / cat : float2(0.0, 0.0);
    float catAmt = smoothstep(0.35, 1.3, cat) * 0.55;
    float rot = i.seed * 6.2831;
    const float3 chroma = float3(1.012, 1.0, 0.986);

    float3 col = float3(0.0, 0.0, 0.0);
    float dust = 0.93 + 0.07 * vnoise(p * 9.0 + i.seed * 50.0);   // shared by the 3 channels (cheaper, invisible)
    [unroll] for (int c = 0; c < 3; c++) {
        float2 q = p * chroma[c];
        float d1 = apertureDist(q, 7.0, rot, 0.65);
        float d2 = length(q + cdir * catAmt);
        float d = max(d1, d2);
        float body = 1.0 - smoothstep(0.965, 1.035, d);
        float rim = smoothstep(0.55, 0.97, d) * 0.55;
        float rings = 1.0 + 0.035 * sin(d * 38.0 + i.seed * 20.0);
        col[c] = body * (0.72 + rim) * rings * dust;
    }
    return float4(col * i.color * i.intensity, 1.0);
}

// ───────────────────────── neon shapes & streaks ─────────────────────────

StructuredBuffer<ShapeInstance> shapeInst : register(t0);

struct ShapeVOut {
    float4 position : SV_Position;
    float2 g : TEXCOORD0;
    float2 uv : TEXCOORD1;
    float2 p0 : TEXCOORD2;
    float2 p1 : TEXCOORD3;
    float4 color : TEXCOORD4;
    float4 info : TEXCOORD5;
};

ShapeVOut shapeVertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    ShapeInstance sh = shapeInst[iid + baseInstance];
    float aspect = Ua.x;
    float2 off = (Um.x > 5.5 && sh.d.w > 1.5) ? float2(0.0, 0.0) : Uf.zw;
    float2 pos, uv;
    if (sh.d.x > 0.5 && sh.d.x < 1.5) {
        float2 p0 = sh.a.xy, p1 = sh.a.zw;
        float2 dir = p1 - p0;
        float len = length(dir);
        dir = len > 1e-6 ? dir / len : float2(1.0, 0.0);
        float2 nrm = float2(-dir.y, dir.x);
        float h = sh.d.y;
        float2 corner = kQuad[vid];
        float2 base = corner.x < 0.0 ? p0 - dir * h : p1 + dir * h;
        pos = base + nrm * corner.y * h;
        uv = corner;
    } else {
        float2 P[4] = { sh.a.xy, sh.a.zw, sh.b.zw, sh.b.xy };
        pos = P[vid];
        uv = float2((vid == 1 || vid == 3) ? 1.0 : 0.0, vid >= 2 ? 1.0 : 0.0);
    }
    ShapeVOut o;
    o.g = pos + off;
    o.position = float4(glassToClip(o.g, aspect), 0.0, 1.0);
    o.uv = uv;
    o.p0 = sh.a.xy + off;
    o.p1 = sh.a.zw + off;
    o.color = sh.c;
    o.info = sh.d;
    return o;
}

float3 crownColor(float i) {
    if (i < 1.5) return float3(1.0, 0.85, 0.55);
    if (i < 2.5) return float3(0.6, 0.8, 1.0);
    if (i < 3.5) return float3(1.0, 1.0, 1.0);
    if (i < 4.5) return float3(0.3, 0.6, 1.0);
    return float3(1.0, 0.3, 0.5);
}

float4 facadeColor(ShapeVOut i, float t) {
    float haze = (i.info.x - 3.0) * 2.0;
    float cols = i.info.y, floors = i.info.z, crown = i.info.w;
    float seed = i.color.x, pLit = i.color.y, office = i.color.z, bright = i.color.w;
    float2 c = float2(i.uv.x * cols, (1.0 - i.uv.y) * floors);
    float2 id = floor(c), fr = frac(c);
    float win = smoothstep(0.12, 0.2, fr.x) * (1.0 - smoothstep(0.8, 0.88, fr.x))
              * smoothstep(0.18, 0.28, fr.y) * (1.0 - smoothstep(0.75, 0.85, fr.y));
    bool litFloor = hash12(float2(id.y * 1.7 + seed, seed * 3.1)) < office;
    float period = 60.0 + 180.0 * hash12(id + seed * 0.37);
    float epoch = floor((t + period * hash12(id * 1.9 + seed)) / period);
    float hw = hash12(float2(id.x * 3.1 + seed * 7.0 + epoch * 13.7, id.y * 1.3 + seed));
    float lit = litFloor ? step(hw, 0.92) : step(hw, pLit);
    float tint = hash12(float2(id.x + seed * 2.0, id.y * 2.3));
    float3 col = (litFloor || tint < 0.35) ? float3(0.78, 0.90, 1.0)
               : (tint > 0.93 ? float3(0.70, 1.0, 0.82) : float3(1.0, 0.70, 0.38));
    float level = 0.55 + 0.45 * hash12(float2(id.x * 0.7 + 3.0, id.y * 0.9 + seed * 5.0));
    float3 e = win * lit * level * col * bright * 1.35;
    if (crown > 0.5 && c.y > floors - 3.2) e += crownColor(crown) * bright * 0.9;
    e += float3(0.004, 0.005, 0.009) * (1.0 - i.uv.y) * 0.25 * (1.0 - haze)
       + float3(0.006, 0.008, 0.016) * haze * 0.35;
    return float4(e, 1.0);
}

float4 shapeFragment(ShapeVOut i) : SV_Target {
    float kind = i.info.x;
    float pattern = i.info.z;
    float t = Ua.y;
    if (kind > 2.5 && kind < 3.5) return facadeColor(i, t);
    if (kind > 4.5) {
        if (Um.x > 5.5) {
            if (i.info.w > 1.5 ? mirrorGlass(i.g, Ua.x) > 0.004 : mirrorHousing(i.g, Ua.x) < 0.0) discard;
        }
        return float4(i.color.rgb * i.color.a, 1.0);
    }
    float coverage = Um.x > 4.5 ? 0.0 : 1.0;
    if (kind > 3.5) {
        float2 d = (i.uv - 0.5) * 2.0;
        return float4(i.color.rgb * i.color.a * exp(-dot(d, d) * 3.0), coverage);
    }
    float m = 1.0;
    if (kind > 0.5 && kind < 1.5) {
        float2 pa = i.g - i.p0, ba = i.p1 - i.p0;
        float hh = clamp(dot(pa, ba) / max(dot(ba, ba), 1e-10), 0.0, 1.0);
        float d = length(pa - ba * hh);
        float hw = i.info.y * 0.5;
        m = 1.0 - smoothstep(hw * 0.5, hw * 1.9, d);
    } else if (kind > 1.5) {
        m = exp(-i.uv.y * 1.8) * smoothstep(0.5, 0.8, vnoise(float2(i.g.x * 40.0, i.g.y * 320.0 + t * 1.5)));
    } else if (pattern > 0.0) {
        m = 0.45 + 0.55 * smoothstep(0.35, 0.6, vnoise(float2(i.g.x * 500.0, i.g.y * pattern)));
    } else if (pattern < -0.5) {
        float split = smoothstep(0.3, 0.7, vnoise(float2(i.g.x * 8.0, i.g.y * 10.0 + t * 0.2)));
        m = (pattern > -1.5 ? split : 1.0 - split) * (0.7 + 0.3 * sin(i.g.y * 1400.0));
    }
    if (i.info.w > 0.5) {
        m *= 0.4 + 0.6 * smoothstep(0.4, 0.7, vnoise(float2(i.g.x * 60.0, i.g.y * 6.0)));
    }
    if (Uh.y > 0.5) {
        float aspect = Ua.x;
        float corner = smoothstep(aspect - 0.75, aspect - 0.45, i.g.x) * (1.0 - smoothstep(0.26, 0.42, i.g.y));
        m *= 1.0 - 0.75 * corner;
    }
    return float4(i.color.rgb * i.color.a * m, coverage);
}

// ───────────────────────── 3. water height field ─────────────────────────

StructuredBuffer<Inst2> dropInst : register(t0);

struct DropVOut {
    float4 position : SV_Position;
    float2 local : TEXCOORD0;
    float r : TEXCOORD1;
    float stretch : TEXCOORD2;
};

DropVOut dropVertex(uint vid : SV_VertexID, uint iid : SV_InstanceID) {
    Inst2 d = dropInst[iid + baseInstance];
    float aspect = Ua.x;
    float r = max(d.a.z, 1e-5);
    float st = d.a.w;
    float2 c = kQuad[vid];
    const float ext = 1.65;
    float2 local = float2(c.x * ext * 1.1,
                          c.y < 0.0 ? c.y * ext * st * 1.15 : c.y * ext * (1.0 + (st - 1.0) * 0.3));
    float2 g = d.a.xy + local * r * float2(1.0, Uh.w);
    DropVOut o;
    o.position = float4(glassToClip(g, aspect), 0.0, 1.0);
    o.local = local;
    o.r = r;
    o.stretch = st;
    return o;
}

float4 dropFragment(DropVOut i) : SV_Target {
    float2 p = i.local;
    float st = i.stretch;
    float py = p.y < 0.0 ? p.y / st : p.y / (1.0 + (st - 1.0) * 0.3);
    float taper = 1.0 + max(-py, 0.0) * (st - 1.0) * 0.6;
    float px = p.x * taper;
    float d2 = (px * px + py * py) / (1.6 * 1.6);
    if (d2 >= 1.0) discard;
    float k = 1.0 - d2;
    float b = k * k * k / 0.2267;
    return float4(b, b * i.r, 0.0, 0.0);
}

// ───────────────────────── 4. condensation memory ─────────────────────────

Texture2D prevFog : register(t0);
Texture2D waterIn : register(t1);

float4 fogFragment(FSOut i) : SV_Target {
    float2 uv = i.uv;
    float aspect = Ua.x;
    float2 g = float2(uv.x * aspect, uv.y);
    float dt = Ua.z;

    float maxFog = lerp(0.55, 1.0, smoothstep(0.25, 0.75, fbm(g * 1.3 + 7.3, 4)));
    maxFog *= lerp(0.85, 1.0, uv.y);

    float2 prev = prevFog.SampleLevel(s, uv, 0).rg;
    float fog = prev.r;
    float wet = prev.g;
    if (Ua.w > 0.5) {
        fog = maxFog * (0.85 + 0.15 * vnoise(g * 20.0));
        wet = 0.0;
    }

    float w = waterIn.SampleLevel(s, uv, 0).r;

    float rate = lerp(0.6, 1.4, fbm(g * 2.7 + 3.1, 3)) * (1.0 - wet * 0.85);
    fog += (maxFog - fog) * (1.0 - exp(-dt * rate / Ud.x));

    fog *= 1.0 - smoothstep(0.3, 0.95, w);
    wet = max(wet * exp(-dt / Ud.y), smoothstep(0.5, 1.0, w));

    return float4(saturate(fog), saturate(wet), 0.0, 1.0);
}

// ───────────────────────── 5. composite ─────────────────────────

Texture2D sceneT : register(t0);
Texture2D blurT  : register(t1);
Texture2D water  : register(t2);
Texture2D fogT   : register(t3);
Texture2D paneT  : register(t4);

float rainCurtain(float2 g, float t, float heavy) {
    const float speeds[2]  = { 0.55, 0.36 };
    const float lengths[2] = { 0.028, 0.017 };
    const float columns[2] = { 300.0, 460.0 };
    const float gains[2]   = { 1.0, 0.55 };
    float threshold = lerp(0.72, 0.12, heavy);
    float total = 0.0;
    [unroll] for (int L = 0; L < 2; L++) {
        float fl = float(L);
        float2 p = float2(g.x + g.y * lerp(0.05, 0.08, heavy), g.y);
        float column = floor(p.x * columns[L]);
        float lx = frac(p.x * columns[L]) - 0.5;
        float3 ch = hash32(float2(column, 11.0 + fl * 3.0));
        float phase = hash12(float2(column * 1.37 + 5.3, 7.1 + fl));
        float rep = (2.5 + 2.0 * ch.y) * lerp(1.0, 1.6, heavy);
        float speed = speeds[L] * (0.8 + 0.4 * ch.z) * lerp(1.0, 1.15, heavy);
        float w = (p.y - t * speed) * rep + phase * 17.0;
        float k = floor(w);
        float3 dh = hash32(float2(column * 0.731 + k * 1.913, 3.7 + fl));
        float start = dh.x * 0.55;
        float len = lengths[L] * rep * (0.7 + 0.6 * dh.y);
        float v = frac(w) - start;
        float streak = smoothstep(0.0, len * 0.3, v) * (1.0 - smoothstep(len * 0.55, len, v));
        float present = step(lerp(0.3, 0.12, heavy), dh.z);
        float line_ = 1.0 - smoothstep(0.08, 0.35, abs(lx));
        total += streak * present * line_ * step(threshold, ch.x) * (0.4 + 0.6 * ch.x) * gains[L];
    }
    return total;
}

struct Bead { float2 n; float mask; };

Bead microDrop(float2 g, float scale, float seed, float aspect, float wetMode) {
    float2 p = g * scale;
    float2 id = floor(p);
    float2 f = frac(p) - 0.5;
    float3 h = hash32(id + seed);
    float rad = lerp(0.12, 0.34, h.z * h.z);
    float2 c = (h.xy - 0.5) * (1.0 - 2.0 * rad);
    float2 cg = (id + 0.5 + c) / scale;
    float2 fw = fogT.SampleLevel(s, float2(cg.x / aspect, cg.y), 0).rg;
    float presence = wetMode > 0.5 ? fw.g * (1.0 - fw.r) : smoothstep(0.25, 0.8, fw.r);
    float exists = step(hash12(id * 1.37 + seed + 3.3), presence * 0.8);
    float2 d = (f - c) / rad;
    float l = length(d);
    float aa = fwidth(l) + 1e-4;
    Bead b;
    b.mask = (1.0 - smoothstep(1.0 - aa, 1.0 + aa, l)) * exists;
    b.n = d * 0.85;
    return b;
}

float3 shadeBead(float3 base, Bead b, float2 uv, float2 toUV, float strength) {
    if (b.mask <= 0.0) return base;
    float nz = sqrt(saturate(1.0 - dot(b.n, b.n)));
    float edge = 1.0 - nz;
    float3 col = sceneT.SampleLevel(s, uv - b.n * toUV * 0.02, 0).rgb;
    col *= 1.0 - smoothstep(0.25, 0.85, edge) * 0.85;
    return lerp(base, col * 1.05, b.mask * strength);
}

float4 rearWindowWater(float2 g, float t) {
    float2 off = float2(0.0, 0.0);
    float wtr = 0.0, dark = 0.0;
    [unroll] for (int L = 0; L < 2; L++) {
        float scale = L == 0 ? 55.0 : 95.0;
        float2 q = g * scale + float(L) * 17.3;
        float2 id = floor(q);
        float2 f = frac(q) - 0.5;
        float3 h = hash32(id + 3.1 + float(L) * 9.7);
        if (h.x <= 0.6) {
            float r = lerp(0.16, 0.36, h.z);
            float2 d = (f - (h.xy - 0.5) * (1.0 - 2.0 * r) * 0.9) / r;
            float l = length(d);
            float m = 1.0 - smoothstep(0.55, 1.05, l);
            off += d * m * (0.0035 / scale * 55.0);
            wtr += m;
            dark += smoothstep(0.45, 0.95, l) * m;
        }
    }
    float cx = g.x * 38.0;
    float col = floor(cx);
    float3 hc = hash32(float2(col, 7.3));
    if (hc.x < 0.3) {
        float span = 0.26;
        float speed = 0.025 + 0.05 * hc.y;
        float head = -0.04 + frac(t * speed / span + hc.z) * span;
        float wob = frac(cx) - 0.5 + 0.12 * sin(g.y * 70.0 + hc.z * 40.0);
        float above = head - g.y;
        float trail = step(0.0, above) * exp(-above * 9.0) * (1.0 - smoothstep(0.06, 0.16, abs(wob)));
        float by = (g.y - head) / 0.007;
        float bead = exp(-by * by) * (1.0 - smoothstep(0.12, 0.3, abs(wob)));
        off += float2(sign(wob) * trail * 0.0025, 0.0) + float2(wob, g.y - head) * bead * 0.02;
        wtr += trail * 0.6 + bead;
        dark += bead * smoothstep(0.1, 0.3, abs(wob)) * 0.5;
    }
    return float4(off, saturate(wtr), saturate(dark));
}

float3 trafficInterior(float3 col, float2 uv, float aspect, float t) {
    float2 g = float2(uv.x * aspect, uv.y);
    float3 street = blurT.SampleLevel(s, float2(0.3, 0.45), 0).rgb + blurT.SampleLevel(s, float2(0.5, 0.5), 0).rgb
                  + blurT.SampleLevel(s, float2(0.7, 0.45), 0).rgb;
    float spill = dot(street, float3(0.111, 0.111, 0.111));

    float pillarX = (0.02 + 0.10 * g.y) * aspect / 1.78;
    float pillar = (1.0 - smoothstep(pillarX - 0.012, pillarX + 0.012, g.x))
                 * smoothstep(pillarX - 0.075, pillarX - 0.05, g.x);
    float side = 1.0 - smoothstep(pillarX - 0.075, pillarX - 0.05, g.x);
    col *= 1.0 - side * 0.55;
    col = lerp(col, float3(0.016, 0.016, 0.018) + spill * 0.05, pillar * 0.93);

    float xn = uv.x * 2.0 - 1.0;
    float dashTop = 0.905 - 0.015 * (1.0 - xn * xn);
    float dash = smoothstep(dashTop - 0.012, dashTop + 0.025, g.y);
    col = lerp(col, float3(0.012, 0.012, 0.014) + spill * 0.02 * (1.0 - smoothstep(0.0, 0.08, g.y - dashTop)), dash * 0.94);

    float2 wc = float2(0.25 * aspect, 1.16), wr = float2(0.30 * aspect, 0.39);
    float2 e = (g - wc) / wr;
    float el = length(e);
    const float th = 0.115 / 0.39, b = 0.045;
    float ring = (1.0 - smoothstep(1.0 - b, 1.0 + b, el)) * smoothstep(1.0 - th - b, 1.0 - th + b, el);
    float shine = smoothstep(0.90, 0.97, el) * (1.0 - smoothstep(0.97, 1.02, el)) * saturate(-e.y);
    col = lerp(col, float3(0.015, 0.014, 0.015), ring * 0.95)
        + shine * ring * min(spill * 6.0, 1.0) * 0.08 * float3(0.9, 0.85, 0.8);
    float2 ig = (g - float2(wc.x, 0.95)) / float2(0.16, 0.045);
    col += exp(-dot(ig, ig)) * 0.035 * float3(0.6, 0.85, 1.0);

    float housing = 1.0 - smoothstep(-0.012, 0.012, mirrorHousing(g, aspect));
    col = lerp(col, float3(0.012, 0.012, 0.013), housing * 0.96);
    float glassM = 1.0 - smoothstep(-0.005, 0.003, mirrorGlass(g, aspect));
    float sw, sh;
    sceneT.GetDimensions(sw, sh);
    float2 px = 1.0 / float2(sw, sh);
    float3 refl = float3(0.0, 0.0, 0.0);
    if (glassM > 0.0) {
        float4 w = rearWindowWater(g, t);
        float2 ruv = uv + w.xy / float2(aspect, 1.0);
        float rad = 0.8 + 2.2 * w.z;
        [unroll] for (int k = 0; k < 6; k++) {
            float a = float(k) * 1.0472 + 0.4;
            refl += sceneT.SampleLevel(s, ruv + px * rad * float2(cos(a), sin(a)), 0).rgb;
        }
        refl = refl / 6.0 * (1.0 - 0.55 * w.w);
        refl = refl * 0.92 + dot(refl, float3(0.333, 0.333, 0.333)) * 0.08 + 0.004;
    }
    return lerp(col, refl * 0.6, glassM);
}

float4 paneFragment(FSOut i) : SV_Target {
    float2 g = float2(i.uv.x * Ua.x, i.uv.y);
    return float4(fbm(g * 4.0 + 11.0, 5), vnoise(g * 55.0), vnoise(g * 55.0 + 5.2), 1.0);
}

float4 compositeFragment(FSOut i) : SV_Target {
    float2 uv = i.uv;
    float2 uvG = (uv - 0.5) / Uk.z + 0.5 + Uk.xy;
    float aspect = Ua.x;
    float t = Ua.y;
    float2 g = float2(uvG.x * aspect, uvG.y);
    float2 toUV = float2(1.0 / aspect, 1.0);
    float2 wt = 1.0 / Ub.zw;

    float2 w0 = water.SampleLevel(s, uvG, 0).rg;
    float hL = water.SampleLevel(s, uvG - float2(wt.x, 0.0), 0).r;
    float hR = water.SampleLevel(s, uvG + float2(wt.x, 0.0), 0).r;
    float hU = water.SampleLevel(s, uvG - float2(0.0, wt.y), 0).r;
    float hD = water.SampleLevel(s, uvG + float2(0.0, wt.y), 0).r;
    float2 grad = float2((hR - hL) / (2.0 * wt.x * aspect), (hD - hU) / (2.0 * wt.y));
    float h = w0.r;
    float rLocal = w0.g / max(w0.r, 1e-4);
    float aa = max(fwidth(h), 1e-3) * 0.8;
    float dropMask = smoothstep(1.0 - aa, 1.0 + aa, h);
    float3 n = normalize(float3(-grad * rLocal * 0.5, 1.0));

    float2 fw = fogT.SampleLevel(s, uvG, 0).rg;
    float wet = fw.g;
    float4 pane = paneT.SampleLevel(s, uvG, 0);
    float smudge = pane.r;
    float fog = saturate(fw.r * Ud.z * (0.78 + 0.35 * smudge));

    float2 film = (pane.gb - 0.5) * 0.005 * wet * toUV;
    float3 clearCol = sceneT.SampleLevel(s, uv + film, 0).rgb * (1.0 - 0.15 * wet);

    float3 blurCol = blurT.SampleLevel(s, uv, 0).rgb;
    float lum = dot(blurCol, float3(0.2126, 0.7152, 0.0722));
    float3 rainLight = blurCol / (1.0 + lum * 1.5);
    clearCol += rainCurtain(float2(uv.x * aspect, uv.y), t, Uh.z) * rainLight * lerp(1.1, 2.6, Uh.z);
    float3 fogCol = blurCol * 0.8 + lum * 0.12 + float3(0.008, 0.010, 0.013);
    float3 glass = lerp(clearCol, fogCol, fog);

    Bead b1 = microDrop(g,  90.0,  0.0, aspect, 0.0);
    Bead b2 = microDrop(g, 160.0, 13.7, aspect, 0.0);
    Bead b3 = microDrop(g, 210.0, 41.3, aspect, 1.0);
    glass = shadeBead(glass, b1, uv, toUV, 0.9);
    glass = shadeBead(glass, b2, uv, toUV, 0.7);
    glass = shadeBead(glass, b3, uv, toUV, 0.8);

    float3 col = glass;
    if (dropMask > 0.0) {                                   // most of the pane has no drop: skip the lens
        float2 refr = uv - n.xy * toUV * (Uc.w + rLocal * 2.0);
        float3 dropCol = sceneT.SampleLevel(s, refr, 0).rgb * 1.08;
        float edge = 1.0 - n.z;
        dropCol *= 1.0 - smoothstep(0.18, 0.7, edge) * 0.88;
        float3 L = normalize(float3(-0.35, -0.75, 0.55));
        float spec = pow(saturate(dot(n, L)), 140.0);
        dropCol += spec * (0.03 + lum * 0.8);
        float lower = saturate(n.y * 1.5) * smoothstep(0.12, 0.45, edge) * (1.0 - smoothstep(0.5, 0.8, edge));
        dropCol += lower * blurCol * 0.7;
        col = lerp(glass, dropCol, dropMask);
    }
    if (Um.x > 5.5) col = trafficInterior(col, uv, aspect, t);

    col = aces(col * 1.1);
    float2 vc = (uv - 0.5) * float2(aspect, 1.0) / max(aspect, 1.0);
    col *= 1.0 - smoothstep(0.25, 0.85, length(vc)) * 0.45;
    float grain = hash12(i.position.xy + frac(t * 7.13) * 1000.0) - 0.5;
    col = max(col + grain * 0.004, 0.0);
    return float4(col, 1.0);
}
