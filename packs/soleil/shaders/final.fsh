#version 120
// Velyx Soleil. Warm highlights and a gentle lift in the shadows.
uniform sampler2D colortex0;
varying vec2 texcoord;

void main() {
    vec3 pixel = texture2D(colortex0, texcoord).rgb;
    float light = dot(pixel, vec3(0.2126, 0.7152, 0.0722));
    vec3 colour = mix(vec3(light), pixel, 1.08);
    colour = colour * vec3(1.02, 0.975, 0.89) + vec3(0.028, 0.016, 0.012);
    gl_FragColor = vec4(colour, 1.0);
}
