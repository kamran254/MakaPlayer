#version 100
attribute vec2 corner;
varying vec2 at;
varying float cut;
uniform sampler2D doubt;

void main() {
    at = corner * 0.5 + 0.5;
    gl_Position = vec4(corner, 0.0, 1.0);
    float sum = 0.0;
    for (int i = 0; i < 96; i++) {
        float k = float(i);
        sum += texture2D(doubt, (vec2(mod(k, 12.0), floor(k / 12.0)) + 0.5) / vec2(12.0, 8.0)).r;
    }
    cut = smoothstep(0.42, 0.6, sum / 96.0);
}
