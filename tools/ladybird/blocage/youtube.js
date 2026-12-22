// BOUCHAUD_BLOCAGE_V1 -- execute avant les scripts de la page, sur youtube.com.
// Retire les annonces de la reponse du lecteur, sous ses trois formes d'arrivee :
// JSON.parse, Response.json et la variable posee dans la page.
(() => {
    const CLES = ["adPlacements", "playerAds", "adSlots", "adBreakHeartbeatParams"];
    const retire = objet => {
        if (!objet || typeof objet !== "object")
            return objet;
        for (const reponse of [objet, objet.playerResponse, ...(Array.isArray(objet) ? objet.map(e => e && e.playerResponse) : [])]) {
            if (!reponse || typeof reponse !== "object")
                continue;
            for (const cle of CLES) {
                if (cle in reponse)
                    delete reponse[cle];
            }
        }
        return objet;
    };
    const parse = JSON.parse;
    JSON.parse = function (texte, relecture) { return retire(parse.call(this, texte, relecture)); };
    const json = Response.prototype.json;
    Response.prototype.json = function () { return json.call(this).then(retire); };
    let initiale;
    Object.defineProperty(window, "ytInitialPlayerResponse", {
        configurable: true,
        get: () => initiale,
        set: valeur => { initiale = retire(valeur); },
    });
})();
