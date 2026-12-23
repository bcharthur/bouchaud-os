// BOUCHAUD_BLOCAGE_V1 -- execute avant les scripts de la page, sur youtube.com.
// 1. Retire les annonces de la reponse du lecteur, sous toutes ses formes
//    d'arrivee : JSON.parse, Response.json, XMLHttpRequest en JSON, et la
//    variable posee dans la page.
// 2. Filet : une annonce qui demarre quand meme est menee a sa fin aussitot.
(() => {
    const CLES = ["adPlacements", "playerAds", "adSlots", "adBreakHeartbeatParams"];
    const annonce = entree => {
        const point = entree && entree.command && entree.command.reelWatchEndpoint;
        return !!(point && point.adClientParams && point.adClientParams.isAd);
    };
    let retirees = 0;
    const retire = objet => {
        if (!objet || typeof objet !== "object")
            return objet;
        for (const reponse of [objet, objet.playerResponse, ...(Array.isArray(objet) ? objet.map(e => e && e.playerResponse) : [])]) {
            if (!reponse || typeof reponse !== "object")
                continue;
            for (const cle of CLES) {
                if (cle in reponse) {
                    delete reponse[cle];
                    if (cle !== "adBreakHeartbeatParams")
                        ++retirees;
                }
            }
        }
        // Les videos courtes : l'annonce est une entree de la suite a voir.
        for (const suite of [objet, objet.reelWatchSequenceResponse]) {
            if (suite && Array.isArray(suite.entries) && suite.entries.some(annonce))
                suite.entries = suite.entries.filter(e => !annonce(e));
        }
        return objet;
    };
    const parse = JSON.parse;
    JSON.parse = function (texte, relecture) { return retire(parse.call(this, texte, relecture)); };
    const json = Response.prototype.json;
    Response.prototype.json = function () { return json.call(this).then(retire); };
    const reponse = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, "response");
    if (reponse && reponse.get) {
        Object.defineProperty(XMLHttpRequest.prototype, "response", {
            ...reponse,
            get() {
                const valeur = reponse.get.call(this);
                return this.responseType === "json" ? retire(valeur) : valeur;
            },
        });
    }
    let initiale;
    Object.defineProperty(window, "ytInitialPlayerResponse", {
        configurable: true,
        get: () => initiale,
        set: valeur => { initiale = retire(valeur); },
    });

    const PASSER = ".ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern";
    let lecteur, minuteur, coupees = 0, dit;
    // La console de la page n'existe pas encore quand ce script s'execute.
    const compte = () => {
        const bilan = "[LB:BLOCAGE] youtube retirees=" + retirees + " coupees=" + coupees;
        if (bilan !== dit)
            console.info(dit = bilan);
    };
    const passe = () => {
        if (!lecteur.classList.contains("ad-showing")) {
            clearInterval(minuteur);
            minuteur = undefined;
            return;
        }
        const video = lecteur.querySelector("video");
        if (video && Number.isFinite(video.duration) && video.currentTime < video.duration - 0.1)
            video.currentTime = video.duration;
        const bouton = lecteur.querySelector(PASSER);
        if (bouton)
            bouton.click();
    };
    // L'ambiance lumineuse : une image floue agrandie a tout l'ecran, sous la video
    // opaque. Sans carte 3D, elle prenait deux coeurs et demi en plein ecran.
    const sans_ambiance = () => {
        if (document.getElementById("bouchaud-sans-ambiance") || !document.head)
            return;
        const style = document.createElement("style");
        style.id = "bouchaud-sans-ambiance";
        style.textContent = "#cinematics, #cinematics-container, #cinematics-full-bleed-container, .ytp-cinematic-container { display: none !important; }";
        document.head.append(style);
    };
    const surveille = () => {
        compte();
        sans_ambiance();
        const trouve = document.getElementById("movie_player");
        if (!trouve || trouve === lecteur)
            return;
        lecteur = trouve;
        const regarde = () => {
            if (minuteur === undefined && lecteur.classList.contains("ad-showing")) {
                ++coupees;
                minuteur = setInterval(passe, 100);
                passe();
            }
        };
        new MutationObserver(regarde).observe(lecteur, { attributes: true, attributeFilter: ["class"] });
        regarde();
    };
    setInterval(surveille, 1000);
})();
