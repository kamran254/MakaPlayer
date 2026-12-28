#version 100
// جابه‌جایی هر نقطه بین دو فریم، از دید فریمی که درست وسط آن دو است.
//
// هر سطح از جواب سطح درشت‌تر شروع می‌کند، پس حرکت‌های بزرگ هم با چند مقایسه پیدا می‌شوند.
precision highp float;
varying vec2 at;
uniform sampler2D before, after, coarse;
// اندازهٔ یک نقطهٔ این سطح و سطح درشت‌تر
uniform vec2 texel, wide;
uniform bool first;

float unlike(vec2 v) {
    vec2 a = at - v * 0.5, b = at + v * 0.5;
    vec3 sum = vec3(0.0);
    for (int i = -1; i <= 1; i++) {
        for (int j = -1; j <= 1; j++) {
            vec2 near = vec2(float(i), float(j)) * texel * 1.5;
            sum += abs(texture2D(before, a + near).rgb - texture2D(after, b + near).rgb);
        }
    }
    // بیرون تصویر چیزی برای مقایسه نیست.
    vec2 out_a = max(-a, a - 1.0), out_b = max(-b, b - 1.0);
    float outside = max(max(out_a.x, out_a.y), max(out_b.x, out_b.y));
    return dot(sum, vec3(0.45, 0.8, 0.35)) + max(outside, 0.0) * 40.0;
}

void main() {
    vec2 best = vec2(0.0);
    // پیش‌فرض این است که چیزی تکان نخورده؛ زیرنویس و آسمان با همین سر جایشان می‌مانند.
    float cost = unlike(best) - 0.03;
    if (first) {
        for (int i = -5; i <= 5; i++) {
            for (int j = -4; j <= 4; j++) {
                vec2 v = vec2(float(i), float(j)) * texel;
                float c = unlike(v) + length(vec2(float(i), float(j))) * 0.02;
                if (c < cost) { cost = c; best = v; }
            }
        }
    } else {
        vec2 middle = texture2D(coarse, at).xy;
        for (int i = 0; i < 9; i++) {
            float k = float(i);
            vec2 side = vec2(mod(k, 3.0) - 1.0, floor(k / 3.0) - 1.0);
            vec2 v = texture2D(coarse, at + side * wide).xy;
            float c = unlike(v) + length((v - middle) / texel) * 0.012;
            if (c < cost) { cost = c; best = v; }
        }
    }
    for (int round = 0; round < 2; round++) {
        vec2 start = best;
        float step = round == 0 ? 1.0 : 0.5;
        for (int i = 0; i < 8; i++) {
            float angle = float(i) * 0.785398;
            vec2 v = start + vec2(cos(angle), sin(angle)) * step * texel;
            float c = unlike(v) + 0.006;
            if (c < cost) { cost = c; best = v; }
        }
    }
    gl_FragColor = vec4(best, cost, 1.0);
}
