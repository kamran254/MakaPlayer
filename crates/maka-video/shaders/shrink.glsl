#version 100
// تصویر کوچک‌شده، بدون پله.
precision highp float;
varying vec2 at;
uniform sampler2D film;
uniform vec2 texel;

void main() {
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 16; i++) {
        float k = float(i);
        vec2 side = (vec2(mod(k, 4.0), floor(k / 4.0)) - 1.5) * 0.25;
        sum += texture2D(film, at + side * texel).rgb;
    }
    gl_FragColor = vec4(sum / 16.0, 1.0);
}
