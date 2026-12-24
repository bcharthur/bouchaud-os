// SPDX-License-Identifier: GPL-3.0-only
// Ce qui rend un fond vivant : l'eau ondule et scintille, les nuages glissent, le
// feuillage respire, la lumiere rayonne. Ou, et combien, vient de `vivant.rs`.
struct Vie {
    t: f32, force: f32, film: f32, horizon: f32,
    souris: vec2<f32>, soleil: vec2<f32>,
    eclat: f32, aspect: f32, reste: vec2<f32>,
    ciel: vec4<f32>,
};
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var lisse: sampler;
@group(0) @binding(2) var<uniform> vie: Vie;
@group(0) @binding(3) var lieux: texture_2d<f32>;   // eau, chute, ciel, feuillage
@group(0) @binding(4) var relief: texture_2d<f32>;  // sol, objets, proximite, libre
@group(0) @binding(5) var halo: texture_2d<f32>;
@group(0) @binding(6) var rayon: texture_2d<f32>;
struct S { @builtin(position) p: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn sommet(@builtin(vertex_index) i: u32) -> S {
    let c = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return S(vec4<f32>(c.x * 2.0 - 1.0, 1.0 - c.y * 2.0, 0.0, 1.0), c);
}
fn lu(uv: vec2<f32>) -> vec3<f32> { return textureSampleLevel(image, lisse, uv, 0.0).rgb; }
fn clair(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }
fn hasard(p: vec2<f32>) -> f32 { let q = fract(p * vec2<f32>(0.1031, 0.1030)); let r = q + dot(q, q.yx + 33.33); return fract((r.x + r.y) * (r.x * 7.1 + r.y)); }
fn bruit(p: vec2<f32>) -> f32 {
    let i = floor(p); let f = fract(p); let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hasard(i), hasard(i + vec2<f32>(1.0, 0.0)), u.x), mix(hasard(i + vec2<f32>(0.0, 1.0)), hasard(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

// Les sources de lumiere seules : ce qui depasse nettement, sans les aplats blancs.
@fragment fn sources(s: S) -> @location(0) vec4<f32> {
    let p = 0.5 / vec2<f32>(textureDimensions(halo));
    let c = (lu(s.uv + p * vec2<f32>(-1.0, -1.0)) + lu(s.uv + p * vec2<f32>(1.0, -1.0)) + lu(s.uv + p * vec2<f32>(-1.0, 1.0)) + lu(s.uv + p)) * 0.25;
    let haut = max(c.r, max(c.g, c.b));
    return vec4<f32>(c * smoothstep(0.72, 1.0, haut) * smoothstep(0.30, 0.75, clair(c) + 0.25 * (haut - min(c.r, min(c.g, c.b)))), 1.0);
}
fn large(uv: vec2<f32>, pas: vec2<f32>) -> vec4<f32> {
    var c = vec3<f32>(0.0); var n = 0.0;
    for (var i = -12; i <= 12; i++) { let g = exp(-f32(i * i) / 60.0); c += lu(uv + pas * f32(i)) * g; n += g; }
    return vec4<f32>(c / n, 1.0);
}
@fragment fn halo_x(s: S) -> @location(0) vec4<f32> { return large(s.uv, vec2<f32>(1.7 / f32(textureDimensions(image).x), 0.0)); }
@fragment fn halo_y(s: S) -> @location(0) vec4<f32> { return large(s.uv, vec2<f32>(0.0, 1.7 / f32(textureDimensions(image).y))); }

// Rayons : la lumiere du soleil, trainee depuis lui ; ce qui le masque les coupe.
@fragment fn rayons(s: S) -> @location(0) vec4<f32> {
    if vie.eclat <= 0.0 { return vec4<f32>(0.0); }
    let d = vie.soleil - s.uv;
    let gigue = hasard(s.p.xy);
    var c = vec3<f32>(0.0); var w = 1.0; var n = 0.0;
    for (var i = 0; i < 28; i++) { c += lu(s.uv + d * (f32(i) + gigue) / 28.0) * w; n += w; w *= 0.955; }
    let v = -d * vec2<f32>(vie.aspect, 1.0);
    let a = atan2(v.y, v.x);
    let r = vec2<f32>(cos(a), sin(a));
    let raies = 0.35 + 0.65 * bruit(r * 5.0 + vie.t * 0.045) + 0.7 * bruit(r * 13.0 - vie.t * 0.07) * bruit(r * 7.0 + 9.0 + vie.t * 0.05);
    return vec4<f32>(c / n * raies * exp(-length(v) * 1.1), 1.0);
}

// Pente d'une surface d'eau : des houles croisees, tordues par une plus lente.
// `fin` : taille d'un pixel sur l'eau ; ce qui est plus petit s'efface.
fn houle(p0: vec2<f32>, t: f32, fin: f32) -> vec2<f32> {
    var p = p0 + 0.35 * vec2<f32>(sin(p0.y * 0.9 + t * 0.31), sin(p0.x * 0.7 - t * 0.23));
    var s = vec2<f32>(0.0); var k = 1.9; var a = 1.0; var angle = 0.4;
    for (var i = 0; i < 7; i++) {
        let d = vec2<f32>(sin(angle), cos(angle));
        let e = k * fin; let ph = dot(d, p) * k + t * sqrt(k) * 1.15;
        s += d * cos(ph + 0.8 * sin(ph * 0.31 + f32(i))) * a * exp(-e * e * 0.35);
        p += d.yx * 0.11 * cos(ph) / k;
        k *= 1.62; a *= 0.80; angle += 2.399;
    }
    return s * 0.42;
}

@fragment fn vivant(s: S) -> @location(0) vec4<f32> {
    let t = vie.t; let f = vie.force; let fixe = 1.0 - vie.film;
    var uv = s.uv;
    if f > 0.0 {
        // Une image arretee prend du relief : le proche bouge plus que le loin.
        let pres = textureSampleLevel(relief, lisse, uv, 0.0).b;
        let main = (vie.souris - 0.5) + vec2<f32>(sin(t * 0.13), 0.7 * sin(t * 0.097 + 1.3)) * 0.30;
        uv = 0.5 + (uv - 0.5) * (1.0 - 0.030 * fixe * f) - main * (pres - 0.30) * vec2<f32>(0.020, 0.013) * fixe * f;
        let ici = textureSampleLevel(lieux, lisse, uv, 0.0);
        let ici2 = textureSampleLevel(relief, lisse, uv, 0.0);

        // Le vent dans le feuillage, par rafales.
        let vent = 0.35 + bruit(uv * vec2<f32>(4.0, 3.0) - vec2<f32>(t * 0.35, 0.0)) * 1.3;
        let bal = vec2<f32>(sin(uv.y * 46.0 + uv.x * 23.0 + t * 1.7) + 0.6 * sin(uv.x * 87.0 - uv.y * 31.0 + t * 2.9), 0.45 * sin(uv.x * 61.0 + t * 2.1));
        uv += bal * vent * ici.a * f * mix(0.0004, 0.00085, fixe);

        // L'eau, vue en perspective depuis l'horizon.
        let mouille = max(ici.r, 0.0);
        let loin = max(uv.y - vie.horizon, 0.0) + 0.045;
        let monde = vec2<f32>((uv.x - 0.5) * vie.aspect, 0.62) / loin;
        let fin = 0.62 / (loin * loin) / 1080.0;
        let sol = ici2.r * smoothstep(0.0, 0.12, uv.y - vie.horizon);
        var pente = vec2<f32>(0.0);
        if mouille + sol > 0.01 {
            pente = houle(monde * 1.5, t, fin * 1.5);
            let pousse = pente * vec2<f32>(0.0050, 0.0095) * smoothstep(0.0, 0.5, loin) * (mouille * mix(0.55, 1.0, fixe) + sol * 0.10) * f;
            let la = textureSampleLevel(lieux, lisse, uv + pousse, 0.0).r + textureSampleLevel(relief, lisse, uv + pousse, 0.0).r;
            uv += pousse * smoothstep(0.2, 0.8, la);
        }

        var c = lu(uv);
        // Ce qui coule : deux copies decalees se relaient, la reprise ne se voit pas.
        let ciel = ici.b * fixe * (1.0 - smoothstep(0.80, 0.98, clair(c)));
        let coule = vec2<f32>(0.034 * ciel, 0.0) + vec2<f32>(0.0, 0.075 * ici.g * fixe);
        if ciel + ici.g * fixe > 0.02 {
            let rythme = mix(0.055, 0.75, step(ciel, ici.g));
            let a = fract(t * rythme); let b = fract(t * rythme + 0.5);
            let ua = uv - coule * (a - 0.5); let ub = uv - coule * (b - 0.5);
            let ma = textureSampleLevel(lieux, lisse, ua, 0.0); let mb = textureSampleLevel(lieux, lisse, ub, 0.0);
            let ca = mix(c, lu(ua), smoothstep(0.4, 0.9, max(ma.b, ma.g)));
            let cb = mix(c, lu(ub), smoothstep(0.4, 0.9, max(mb.b, mb.g)));
            c = mix(cb, ca, 1.0 - abs(2.0 * a - 1.0));
        }

        // La lumiere.
        let vibre = 0.72 + 0.56 * bruit(uv * vec2<f32>(9.0, 6.0) + vec2<f32>(t * 0.21, -t * 0.17));
        var lueur = textureSampleLevel(halo, lisse, uv, 0.0).rgb * 0.34 * vibre;
        lueur += textureSampleLevel(rayon, lisse, s.uv, 0.0).rgb * vie.eclat * 0.32;
        // Sur l'eau et la chaussee mouillee : l'ombre des vagues, puis leurs eclats, pris
        // a ce qui s'y reflete.
        let eau = mouille * f;
        c *= 1.0 + pente.y * 0.13 * eau;
        let miroir = vec2<f32>(uv.x + pente.x * 0.02, clamp(2.0 * vie.horizon - uv.y + pente.y * 0.05, 0.0, 1.0));
        let reflet = textureSampleLevel(halo, lisse, miroir, 0.0).rgb * 1.5 + textureSampleLevel(halo, lisse, uv, 0.0).rgb * 1.3 + vie.ciel.rgb * 0.22;
        let crete = smoothstep(0.45, 1.25, pente.y + 0.35 * pente.x);
        let pointe = pow(crete, 3.0) * (0.35 + 0.65 * smoothstep(0.45, 0.75, bruit(monde * 6.0 + vec2<f32>(t * 0.9, -t * 0.6))));
        // Ce qui est noir ne renvoie rien : ni ombre, ni herbe prise pour de l'eau.
        lueur += reflet * (crete * 0.22 + pointe * 0.75) * eau * smoothstep(0.03, 0.20, clair(c));
        lueur += reflet * crete * 0.30 * sol * clair(c) * f;
        // L'ecume d'une chute.
        lueur += c * ici.g * 0.22 * (bruit(vec2<f32>(uv.x * 160.0, uv.y * 22.0 - t * 5.5)) - 0.45) * f;
        c = 1.0 - (1.0 - c) * (1.0 - clamp(lueur * f, vec3<f32>(0.0), vec3<f32>(1.0)));
        c += (hasard(s.p.xy + fract(t) * 61.0) - 0.5) / 255.0;
        return vec4<f32>(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)).bgr, 0.0);
    }
    return vec4<f32>(lu(uv).bgr, 0.0);
}
