# WacOS — autorisation et provenance

Auteur : renzyxx (https://github.com/renzyxx/WacOS). Version reçue par Arthur Bouchaud, portant en tête la mention « VERSION POUR BOUCHAUD OS ».
Arthur Bouchaud déclare détenir un contrat avec l'auteur.
SHA-256 du README reçu : eaf22759f6f146d4490baf2fd569e5f1d07e3bf1c5fc87c1da99b51fd302587b

Section licence de ce README, recopiée telle quelle :

```
## License

**WacOS is source-available, is open source.**

- ✅ You can read the code, build it and run WacOS on your own PCs for personal use, and send pull requests and copy the code (or parts of it) into another project, redistribute WacOS (re-uploads, mirrors,
  repacks, modded builds) or use it commercially without written permission..


**Mac lock screen (experimental, `tools\authux`):** built on [AuthUX](https://github.com/world-windows-federation/AuthUX)
by the World Windows Federation and its contributors (wiktorwiktor12, Amrsatrio, rounk-ctrl, AM_Erizur, aubymori,
CatmanFan, LuisYeah1234-hub, Isabella Lulamoon, __haeppy), itself based on the
[ConsoleLogon](https://github.com/world-windows-federation/ConsoleLogon) decompilation. It is a separate program under
**GPL-3.0**, not covered by the WacOS license; its source code (with the Mac-style changes) is attached to each release
that includes it. Thank you to everyone who made it possible.

```

Non couverts et NON repris : icônes, polices, sons, fonds d'écran d'Apple ou de tiers ; tools/authux et docs/windhawk (GPL-3.0).

## Sources C++ reprises telles quelles (2026-12-11)

`src/` : archive reçue d'Arthur (SHA-256 e3c5e72433b4b9c1a7031790a749160494c01e043cbd9911e70f0aae27861848), à sa demande de l'exécuter littéralement. Ces fichiers ne sont **jamais modifiés** (`SHA256SUMS`) ; ce qui manque de Windows est fourni par `userland/apps/wacos/compat/`.
