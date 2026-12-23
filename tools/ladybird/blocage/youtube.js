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
        style.textContent = "#player-cinematics-container, #cinematics, .ytCinematicContainerViewModelHost { display: none !important; }";
        document.head.append(style);
    };
    // La meilleure qualite que l'ecran peut montrer, des la premiere image : plus de
    // changement de qualite au passage en plein ecran. Au-dela de l'ecran, le
    // processeur decoderait des points que personne ne voit. Un choix fait dans le
    // menu de la page est garde.
    const HAUTEURS = { tiny: 144, small: 240, medium: 360, large: 480, hd720: 720, hd1080: 1080, hd1440: 1440, hd2160: 2160, hd2880: 2880, highres: 4320 };
    const QUALITE = "yt-player-quality", NOTRE = "bouchaud-qualite";
    const ecran = () => Math.max(720, Math.min(screen.width, screen.height) * (window.devicePixelRatio || 1));
    const choix_de_la_page = () => {
        const range = localStorage.getItem(QUALITE);
        return !!range && parse(range).data !== localStorage.getItem(NOTRE);
    };
    const prepare_qualite = () => {
        try {
            if (choix_de_la_page())
                return;
            const hauteur = Math.max(...Object.values(HAUTEURS).filter(h => h <= ecran()));
            const data = JSON.stringify({ quality: hauteur, previousQuality: hauteur });
            const creation = Date.now();
            localStorage.setItem(NOTRE, data);
            localStorage.setItem(QUALITE, JSON.stringify({ data, expiration: creation + 30 * 86400000, creation }));
        } catch (e) { /* stockage refuse : le reglage du lecteur suffit */ }
    };
    let video_reglee;
    const regle_qualite = () => {
        if (!lecteur || !lecteur.getAvailableQualityLevels || !lecteur.setPlaybackQualityRange || !lecteur.getVideoData)
            return;
        const video = (lecteur.getVideoData() || {}).video_id;
        const offertes = lecteur.getAvailableQualityLevels().filter(q => HAUTEURS[q]);
        if (!video || video === video_reglee || !offertes.length || lecteur.classList.contains("ad-showing"))
            return;
        video_reglee = video;
        try {
            if (choix_de_la_page())
                return;
        } catch (e) { /* stockage refuse */ }
        offertes.sort((a, b) => HAUTEURS[b] - HAUTEURS[a]);
        const voulue = offertes.find(q => HAUTEURS[q] <= ecran()) || offertes[offertes.length - 1];
        lecteur.setPlaybackQualityRange(voulue, voulue);
        console.info("[LB:QUALITE] youtube " + voulue + " parmi " + offertes.join(","));
    };
    prepare_qualite();
    const surveille = () => {
        compte();
        sans_ambiance();
        regle_qualite();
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
