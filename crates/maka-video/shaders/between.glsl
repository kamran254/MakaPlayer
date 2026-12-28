#version 100
// فریمی که `part` از راه بین دو فریم گذشته است.
precision highp float;
varying vec2 at;
varying float cut;
uniform sampler2D before, after, motion, doubt;
uniform float part;

void main() {
    vec2 v = texture2D(motion, at).xy;
    vec3 a = texture2D(before, at - v * part).rgb;
    vec3 b = texture2D(after, at + v * (1.0 - part)).rgb;
    vec3 still_a = texture2D(before, at).rgb, still_b = texture2D(after, at).rgb;
    // آنچه تکان نخورده، مثل زیرنویس روی تصویر متحرک، همان‌جا می‌ماند.
    vec3 d = abs(still_a - still_b);
    float still = 1.0 - smoothstep(0.012, 0.05, max(d.r, max(d.g, d.b)));
    vec3 near = part < 0.5 ? still_a : still_b;
    vec3 moved = mix(a, b, part);
    // جایی که پشت چیزی پنهان شده یا تازه پیدا شده در یکی از دو فریم نیست؛ آنجا فریم نزدیک‌تر.
    vec3 e = abs(a - b);
    float hidden = smoothstep(0.12, 0.4, max(e.r, max(e.g, e.b)));
    moved = mix(moved, part < 0.5 ? a : b, hidden);
    moved = mix(moved, mix(still_a, still_b, part), still);
    // حرکتی که درست پیدا نشده بهتر است ساخته نشود تا تکه‌تکه دیده شود.
    float lost = max(cut, smoothstep(0.3, 0.7, texture2D(doubt, at).r));
    gl_FragColor = vec4(mix(moved, near, lost), 1.0);
}
