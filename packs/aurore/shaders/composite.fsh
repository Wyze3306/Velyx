#version 120
// Velyx Aurore. A gentle contrast curve, keeping shadow detail.
uniform sampler2D colortex0;
varying vec2 texcoord;
/* DRAWBUFFERS:0 */
void main() {
    vec3 rgb = texture2D(colortex0, texcoord).rgb;
    vec3 curve = smoothstep(vec3(0.0), vec3(1.0), rgb);
    gl_FragData[0] = vec4(mix(rgb, curve, 0.38), 1.0);
}
