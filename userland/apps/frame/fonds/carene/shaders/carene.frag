// « Carene » : la photo du telescope Webb, en relief. La souris deplace le regard :
// les falaises proches glissent plus que le ciel. Le gaz derive et les etoiles scintillent.
uniform sampler2D g_Texture0;
uniform sampler2D g_Texture1;
uniform float g_Time;
uniform vec2 g_PointerPosition;
uniform float g_Relief; // {"material":"relief","default":1}
uniform float g_Lueur; // {"material":"lueur","default":1}
varying vec2 v_TexCoord;

float hasard(vec2 p) {
    vec3 q = frac(vec3(p.x, p.y, p.x) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}
float bruit(vec2 p) {
    vec2 i = floor(p);
    vec2 f = frac(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hasard(i), hasard(i + vec2(1.0, 0.0)), f.x),
               mix(hasard(i + vec2(0.0, 1.0)), hasard(i + vec2(1.0, 1.0)), f.x), f.y);
}
float releve(vec2 p) { return texSample2D(g_Texture1, p).r; }

void main() {
    float t = g_Time;
    // Sans la main, le regard derive tout seul, a peine.
    vec2 oeil = g_PointerPosition - 0.5 + 0.05 * vec2(sin(t * 0.13), cos(t * 0.10));
    vec2 pas = oeil * vec2(0.060, 0.045) * g_Relief;
    // Une marge autour de l'image, pour ne jamais en voir le bord.
    vec2 base = 0.5 + (v_TexCoord - 0.5) * (1.0 - 0.075 * g_Relief);

    // Quel point de l'image se voit ici ? Le relief depend de la reponse : on affine.
    vec2 uv = base + pas * (releve(base) - 0.5);
    uv = base + pas * (releve(uv) - 0.5);
    uv = base + pas * (releve(uv) - 0.5);
    uv = base + pas * (releve(uv) - 0.5);
    float z = releve(uv);

    // Le gaz : une derive lente, nulle sur la crete et dans le ciel.
    float gaz = smoothstep(0.45, 0.85, z);
    vec2 n = vec2(bruit(uv * 7.0 + vec2(t * 0.045, 0.0)), bruit(uv * 7.0 + vec2(9.0, t * 0.038))) - 0.5;
    vec3 c = texSample2D(g_Texture0, uv + n * 0.0065 * gaz).rgb;

    // Les etoiles : la lumiere vive et froide bat, chacune a son rythme.
    float vif = smoothstep(0.55, 0.95, min(c.r, min(c.g, c.b)));
    float rythme = bruit(uv * vec2(14.0, 8.0));
    c *= 1.0 + vif * 0.10 * sin(t * 1.3 + 12.0 * rythme);

    // La main porte une lumiere : le gaz s'allume autour d'elle, le relief proche davantage.
    vec2 m = (v_TexCoord - g_PointerPosition) * vec2(1.7778, 1.0);
    float d = dot(m, m);
    float halo = (0.55 * exp(-d * 14.0) + 0.45 * exp(-d * 3.0)) * g_Lueur * (0.35 + 0.65 * z);
    // Eclaircir sans bruler : les hautes lumieres gardent leur couleur.
    c = 1.0 - pow(max(1.0 - c, 0.0), vec3(1.0, 1.0, 1.0) * (1.0 + 0.55 * halo));

    vec2 v = v_TexCoord - 0.5;
    c *= 1.0 - 0.28 * dot(v, v) * 2.0;
    c += (hasard(gl_FragCoord.xy) - 0.5) / 255.0;
    gl_FragColor = vec4(saturate(c), 1.0);
}
