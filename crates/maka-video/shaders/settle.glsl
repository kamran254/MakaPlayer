#version 100
// از بین جابه‌جایی همسایه‌ها آن که به بقیه نزدیک‌تر است؛ پاسخ‌های پرت حذف می‌شوند.
precision highp float;
varying vec2 at;
uniform sampler2D motion;
uniform vec2 texel;

void main() {
    vec2 near[9];
    float trust[9];
    for (int i = 0; i < 9; i++) {
        float k = float(i);
        vec4 one = texture2D(motion, at + vec2(mod(k, 3.0) - 1.0, floor(k / 3.0) - 1.0) * texel);
        near[i] = one.xy;
        trust[i] = 1.0 / (0.15 + max(one.z, 0.0));
    }
    vec2 best = near[4];
    float cost = 1e9;
    for (int i = 0; i < 9; i++) {
        float sum = 0.0;
        for (int j = 0; j < 9; j++) sum += length(near[i] - near[j]) * trust[j];
        if (sum < cost) { cost = sum; best = near[i]; }
    }
    gl_FragColor = vec4(best, texture2D(motion, at).z, 1.0);
}
