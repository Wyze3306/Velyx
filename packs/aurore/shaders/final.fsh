#version 120
// Cool blue shadows and soft peach highlights.
uniform sampler2D colortex0;
varying vec2 texcoord;
void main() {
    vec3 rgb = texture2D(colortex0, texcoord).rgb;
    float lum = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    vec3 tone = mix(vec3(0.045, 0.03, 0.11), vec3(1.0, 0.82, 0.65), lum);
    vec3 colour = pow(rgb, vec3(0.92, 1.07, 1.01));
    gl_FragColor = vec4(mix(colour, tone, 0.23), 1.0);
}
