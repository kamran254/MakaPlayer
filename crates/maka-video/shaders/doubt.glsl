#version 100
// نقشهٔ کوچک جاهایی که جفتشان در فریم دیگر پیدا نشد؛ در عوض شدن صحنه همه‌جا.
precision highp float;
varying vec2 at;
uniform sampler2D motion;
uniform vec2 texel;

void main() {
    float sum = 0.0;
    for (int i = 0; i < 36; i++) {
        float k = float(i);
        vec2 side = vec2(mod(k, 6.0) - 2.5, floor(k / 6.0) - 2.5) / 5.0;
        sum += clamp(texture2D(motion, at + side * texel * 1.6).z, 0.0, 2.0);
    }
    gl_FragColor = vec4(sum / 36.0, 0.0, 0.0, 1.0);
}
