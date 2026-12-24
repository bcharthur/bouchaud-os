// SPDX-License-Identifier: GPL-3.0-only
// Le pont entre la page de frame-rust et son programme : la page parle a
// `window.ipc`, comme dans les autres systemes.
(() => {
  "use strict";
  const envoie = (ou, corps) => fetch(ou, { method: "POST", headers: { "X-Fonds": "1" }, body: corps });
  // Les messages partent dans l'ordre.
  let file = Promise.resolve();
  window.ipc = { postMessage: (m) => { file = file.then(() => envoie("/_message", m)).catch(() => {}); } };

  (async () => {
    let silences = 0;
    for (;;) {
      try {
        for (const s of await (await envoie("/_scripts", "")).json()) {
          try { (0, eval)(s); } catch (e) { console.error("fonds :", e); }
        }
        silences = 0;
      } catch {
        if (++silences === 5) {
          document.body.textContent = "L'application s'est arrêtée. Fermez cette fenêtre, puis rouvrez-la depuis le Dock.";
          document.body.style.cssText = "display:flex;align-items:center;justify-content:center;font:16px sans-serif";
        }
        await new Promise((r) => setTimeout(r, 1000));
      }
    }
  })();

  // Choisir un fichier : frame-rust attend la boite de dialogue du systeme.
  window.__fondsChoisis = ({ titre, dossier, extensions }) => {
    const el = (nom, style, texte) => {
      const e = document.createElement(nom);
      e.style.cssText = style; if (texte) e.textContent = texte;
      return e;
    };
    const voile = el("div", "position:fixed;inset:0;z-index:99999;background:rgba(0,0,0,.6);display:flex;align-items:center;justify-content:center");
    const boite = el("div", "width:680px;height:520px;display:flex;flex-direction:column;gap:10px;padding:18px;border-radius:14px;background:#23262b;color:#eee;font:14px sans-serif");
    const ou = el("div", "opacity:.7;overflow:hidden;white-space:nowrap");
    const liste = el("div", "flex:1;overflow-y:auto;border-radius:8px;background:#1a1c20;padding:6px");
    const bas = el("div", "display:flex;gap:10px;justify-content:flex-end");
    const bouton = (t, f) => {
      const b = el("button", "padding:8px 16px;border:0;border-radius:8px;background:#3a3f47;color:#fff;cursor:pointer", t);
      b.onclick = f; bas.append(b); return b;
    };
    let ici = "";
    const finit = (chemin) => { removeEventListener("keydown", echap, true); voile.remove(); envoie("/_choix", chemin); };
    const echap = (e) => { if (e.key === "Escape") { e.stopPropagation(); finit(""); } };
    addEventListener("keydown", echap, true);
    const ligne = (icone, nom, f) => {
      const l = el("div", "padding:8px 10px;border-radius:6px;cursor:pointer;white-space:nowrap;overflow:hidden", icone + "  " + nom);
      l.onmouseenter = () => { l.style.background = "#30343b"; };
      l.onmouseleave = () => { l.style.background = ""; };
      l.onclick = f; liste.append(l);
    };
    const va = async (chemin) => {
      const d = await (await envoie("/_dossier", chemin)).json();
      const dans = (n) => (d.chemin === "/" ? "" : d.chemin) + "/" + n;
      ici = d.chemin; ou.textContent = ici; liste.replaceChildren(); liste.scrollTop = 0;
      if (d.parent) ligne("↑", "Dossier parent", () => va(d.parent));
      for (const n of d.dossiers) ligne("📁", n, () => va(dans(n)));
      if (!dossier) for (const n of d.fichiers) {
        if (extensions.some((x) => n.toLowerCase().endsWith(x))) ligne("•", n, () => finit(dans(n)));
      }
    };
    bouton("Annuler", () => finit(""));
    if (dossier) bouton("Choisir ce dossier", () => finit(ici)).style.background = "#0a84ff";
    boite.append(el("div", "font-size:17px;font-weight:600", titre), ou, liste, bas);
    voile.append(boite); document.body.append(voile);
    va("/home/atelier");
  };
})();
