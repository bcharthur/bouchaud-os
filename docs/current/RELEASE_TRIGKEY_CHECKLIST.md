# Checklist avant TRIGKEY

Pour une release, renseigner **le SHA, le profil LAB ou production et la séquence signée** pour chaque ligne. Les cases ci-dessous sont un formulaire par candidat. Les campagnes déjà jouées figurent au [registre du Trigkey](TRIGKEY_CAMPAIGN.md).

- [ ] Identifier le slot actif, le précédent sain, le support USB autorisé et le plancher anti-retour.
- [ ] Vérifier que le manifeste, le SHA démarré, le hash d’image et l’ELF de symbolisation correspondent.
- [ ] Rattacher les deux relevés de santé, la continuité du boot et l’absence d’écriture interne au rapport.
- [ ] Vérifier la release servie par le miroir après un échec. La protection de publication est portée par [#398](https://github.com/bcharthur/bouchaud-os/pull/398).

- [ ] CI Fast verte
- [ ] Reliability verte
- [ ] Integration verte
- [ ] os-primitives vertes
- [ ] smoke navigateur vert
- [ ] cache/SQL vert
- [ ] WPT vert
- [ ] sites verts
- [ ] robustesse verte
- [ ] aucun NNP_ABSENT
- [ ] aucun crash Compositor inattendu
- [ ] mémoire bornée
- [ ] endurance TCG stabilité verte
- [ ] endurance KVM stabilité+performance verte
- [ ] convergence P13 verte
- [ ] image de référence + SHA256 + manifeste + kernel ELF
- [ ] QEMU exact-layout
