// « Voiles » : des nappes de lumiere translucides sur un degrade profond.
// La main les attire et les ecarte comme un tissu, sans vague ni rebond.
uniform float g_Time;
uniform vec2 g_PointerPosition;
uniform float g_Graine; // {"material":"graine","default":0.31}
varying vec2 v_TexCoord;

float hasard(vec2 p) {
    vec3 q = frac(vec3(p.x, p.y, p.x) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return frac((q.x + q.y) * q.z);
}
vec3 teinte(float h) {
    return 0.5 + 0.5 * cos(6.2832 * (vec3(h, h, h) + vec3(0.0, 0.33, 0.67)));
}
// Le bord d'un voile : trois ondes lentes de longueurs sans rapport simple.
float bord(float x, float k, float t) {
    float g = g_Graine * 40.0;
    return 0.105 * sin(x * (1.7 + 0.23 * k) + t * 0.21 + k * 1.9 + g)
         + 0.060 * sin(x * (3.1 - 0.17 * k) - t * 0.16 + k * 3.7 + g * 1.7)
         + 0.018 * sin(x * (6.3 + 0.40 * k) + t * 0.31 + k * 0.8 + g * 2.3);
}
void main() {
    vec2 uv = v_TexCoord;
    float x = uv.x * 1.7778;
    vec2 m = g_PointerPosition;
    float mx = m.x * 1.7778;
    float t = g_Time;

    // Du turquoise au rouge, par le bleu et le violet : ni vert ni jaune.
    float h = 0.03 + 0.43 * frac(g_Graine * 7.0 + 0.2);
    vec3 a = mix(vec3(0.5, 0.5, 0.5), teinte(h), 0.80);
    vec3 b = mix(vec3(0.5, 0.5, 0.5), teinte(h + 0.13 * (h < 0.30 ? 1.0 : -1.0)), 0.88);
    vec3 clair = mix(vec3(1.0, 1.0, 1.0), teinte(h + 0.03), 0.30);

    // Le fond : sombre en haut et en bas, une lueur large derriere les voiles.
    float hz = uv.y - 0.60;
    vec3 c = mix(a * 0.12, b * 0.40, exp(-hz * hz * 7.0));
    vec2 l = vec2(x - 1.25 - 0.10 * (mx - 0.89), uv.y - 0.42);
    c += b * 0.26 * exp(-dot(l, l) * 2.6);
    vec2 pm = vec2(x - mx, uv.y - m.y);
    c += a * 0.10 * exp(-dot(pm, pm) * 9.0);

    for (int i = 0; i < 6; i++) {
        float k = float(i);
        float prof = 0.45 + 0.11 * k;
        float xx = x - (mx - 0.89) * 0.05 * prof;
        float y0 = 0.52 + 0.030 * k + bord(xx, k, t);
        float ep = 0.13 + 0.07 * sin(xx * 1.3 - t * 0.11 + k * 2.4 + g_Graine * 17.0);
        // La main entraine le voile vers elle, moins s'il est loin.
        float dx = xx - mx;
        float dy = m.y - y0;
        float tire = exp(-dx * dx * 7.0) * dy * exp(-dy * dy * 9.0) * 0.55 * prof;
        y0 += tire;
        ep += abs(tire) * 0.25;
        float d = uv.y - y0;
        // Le bord net, puis la nappe qui se dissout vers le bas.
        float net = smoothstep(-0.0011, 0.0011, d);
        float u = saturate(d / max(ep, 0.02));
        float pli = 0.62 + 0.38 * sin(xx * 2.6 + k * 1.7 + t * 0.19 + d * 5.0);
        float nappe = net * (1.0 - u) * (1.0 - u) * pli;
        vec3 cv = mix(a, b, 0.5 + 0.5 * sin(k * 1.3 + xx * 1.1));
        c += cv * nappe * 0.26;
        // Le lisere, plus vif par endroits et sous la main.
        float vif = 0.30 + 0.70 * pow(saturate(0.5 + 0.5 * sin(xx * 1.9 - t * 0.27 + k * 2.1)), 3.0);
        vif += 0.9 * exp(-dx * dx * 16.0 - dy * dy * 26.0);
        c += clair * vif * (0.32 * exp(-abs(d) * 900.0) + 0.060 * exp(-abs(d) * 70.0));
    }

    // Poussieres de lumiere, trois profondeurs.
    for (int j = 0; j < 3; j++) {
        float f = float(j);
        float taille = 5.0 + 4.0 * f;
        vec2 p = vec2(x - (mx - 0.89) * 0.04 * (3.0 - f) + t * 0.006 * (f + 1.0), uv.y - (m.y - 0.5) * 0.03 * (3.0 - f) + t * 0.004) * taille;
        vec2 ce = floor(p);
        float r = hasard(ce + f * 71.0 + floor(g_Graine * 900.0));
        vec2 o = vec2(0.25 + 0.5 * r, 0.25 + 0.5 * frac(r * 57.0)) + 0.12 * vec2(sin(t * 0.3 + r * 60.0), cos(t * 0.23 + r * 90.0));
        float q = length(p - ce - o);
        float rayon = 0.018 + 0.035 * frac(r * 13.0);
        float eclat = step(0.52, r) * (0.55 + 0.45 * sin(t * (0.4 + r) + r * 50.0));
        c += clair * eclat * (0.30 * smoothstep(rayon, rayon * 0.25, q) + 0.05 * exp(-q * q * 260.0));
    }

    // Vignette, puis un grain d'un demi-niveau contre les bandes.
    vec2 v = uv - 0.5;
    c *= 1.0 - 0.55 * dot(v, v);
    c = 1.0 - exp(-c * 1.35);
    c += (hasard(gl_FragCoord.xy) - 0.5) / 255.0;
    gl_FragColor = vec4(saturate(c), 1.0);
}
