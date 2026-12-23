#!/usr/bin/env python3
"""`youtube.js` retire les annonces sous chaque forme d'arrivee, et rien d'autre."""
import pathlib
import shutil
import subprocess
import sys

BANC = r"""
const assert = require("assert"), fs = require("fs"), vm = require("vm");
const annonces = () => ({ videoDetails: { titre: "gardee" }, adPlacements: [1], playerAds: [2], adSlots: [3] });
class Reponse { constructor(v) { this.v = v; } json() { return Promise.resolve(this.v); } }
class Requete { get response() { return this.v; } }
let regarde, tic = [], clics = 0;
const classes = new Set(), video = { duration: 30, currentTime: 0 };
const range = new Map(), demandes = [];
let offertes = [], identite = "";
const lecteur = { getAvailableQualityLevels: () => offertes, getVideoData: () => ({ video_id: identite }),
    setPlaybackQualityRange: (a, b) => demandes.push(a + "-" + b), classList: { contains: c => classes.has(c) },
    querySelector: s => s === "video" ? video : { click() { ++clics; } } };
const page = vm.createContext({ console: { info() {} }, Response: Reponse, XMLHttpRequest: Requete,
    document: { getElementById: () => lecteur }, screen: { width: 1920, height: 1080 },
    localStorage: { getItem: k => range.has(k) ? range.get(k) : null, setItem: (k, v) => range.set(k, v) }, clearInterval: i => { tic[i] = null; },
    setInterval: f => tic.push(f) - 1, MutationObserver: class { constructor(f) { regarde = f; } observe() {} } });
page.window = page;
page.JSON = vm.runInContext("JSON", page);
vm.runInContext(fs.readFileSync(process.argv[2], "ascii"), page);
const propre = o => { assert.deepStrictEqual(Object.keys(o), ["videoDetails"]); };
(async () => {
    propre(page.JSON.parse(JSON.stringify(annonces())));
    propre(page.JSON.parse(JSON.stringify([{ x: 1 }, { playerResponse: annonces() }]))[1].playerResponse);
    propre(await new Reponse(annonces()).json());
    propre((await new Reponse({ playerResponse: annonces() }).json()).playerResponse);
    const r = new Requete(); r.v = annonces(); r.responseType = "json"; propre(r.response);
    r.v = "texte"; r.responseType = "text"; assert.strictEqual(r.response, "texte");
    vm.runInContext("var ytInitialPlayerResponse = " + JSON.stringify(annonces()), page);
    propre(page.ytInitialPlayerResponse);
    const pub = { command: { reelWatchEndpoint: { adClientParams: { isAd: true } } } }, vraie = { command: { reelWatchEndpoint: { videoId: "a" } } };
    assert.strictEqual(page.JSON.parse(JSON.stringify({ entries: [vraie, pub, vraie] })).entries.length, 2);
    assert.deepStrictEqual({ ...page.JSON.parse('{"a":[1,{"b":null}]}') }.a[0], 1);
    assert.strictEqual(page.JSON.parse("null"), null);
    // Le filet : rien pendant la video, l'annonce menee a sa fin, puis plus rien.
    tic[0](); regarde(); assert.strictEqual(video.currentTime, 0); assert.strictEqual(tic.length, 1);
    classes.add("ad-showing"); regarde(); regarde();
    assert.strictEqual(video.currentTime, 30); assert.strictEqual(clics, 1); assert.strictEqual(tic.length, 2);
    classes.clear(); video.currentTime = 0; tic[1](); assert.strictEqual(tic[1], null); assert.strictEqual(video.currentTime, 0);
    // La qualite : celle de l'ecran, une fois par video, sauf choix fait dans la page.
    assert.strictEqual(JSON.parse(JSON.parse(range.get("yt-player-quality")).data).quality, 1080);
    tic[0](); assert.deepStrictEqual(demandes, []);
    identite = "a"; offertes = ["hd2160", "hd1440", "hd1080", "large", "auto"]; tic[0](); tic[0]();
    assert.deepStrictEqual(demandes, ["hd1080-hd1080"]);
    identite = "b"; offertes = ["medium", "large", "auto"]; tic[0](); assert.strictEqual(demandes[1], "large-large");
    range.set("yt-player-quality", JSON.stringify({ data: '{"quality":360}' }));
    identite = "c"; tic[0](); assert.strictEqual(demandes.length, 2);
})().catch(e => { console.error(e); process.exit(1); });
"""
node = shutil.which("node")
if not node:
    print("NOT_RUN (node absent)")
    sys.exit(0)
script = pathlib.Path(__file__).with_name("youtube.js")
r = subprocess.run([node, "-", str(script)], input=BANC, text=True, capture_output=True)
print(r.stderr or "blocage youtube : OK")
sys.exit(r.returncode)
