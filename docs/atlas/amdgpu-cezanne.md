# Atlas — pilote GPU AMD natif pour Bouchaud OS (Trigkey, Ryzen 7 5800H « Cezanne »)

Lecture seule, 2026-12-08. Niveau de preuve de ce document : **ÉTUDE** (aucun code écrit, rien d'exécuté sur le Trigkey).

## 1. Fiche

| Source | URL | Révision étudiée | Licence |
|---|---|---|---|
| Linux (clone partiel) | https://github.com/torvalds/linux | `36727e33dc6a` (2026-12-07) | voir §11 : arbre `drivers/gpu/drm/amd` presque entièrement **MIT** |
| Mesa RADV/common (clone partiel `src/amd/common`, `src/amd/vulkan/winsys`) | https://gitlab.freedesktop.org/mesa/mesa | `2fef7cf79188` (2026-12-08) | MIT (`ac_linux_drm.c:1-8`, SPDX MIT) |
| Bouchaud OS | `~/projects/bo-lot4` | `2d881ebd` | MIT/Apache-2.0 |
| Firmwares | linux-firmware.git, dossier `amdgpu/` | non cloné | `LICENSE.amdgpu` (binaire redistribuable, non modifiable) — **à vérifier avant tout dépôt** |

Sparse Linux élargi pour cette étude : `display/dmub`, `display/amdgpu_dm`, `display/dc/{resource,hwss,clk_mgr}/dcn21`, `pm/swsmu/{inc,smu11}`, `include/uapi/drm`.

**Constat de licence majeur.** Sur 1 441 fichiers `.c/.h` présents sous `drivers/gpu/drm/amd`, 1 437 portent la licence X11/MIT
(« Permission is hereby granted… ») ou `GPL-2.0 OR MIT`. Exceptions relevées : `amdgpu/amdgpu_atpx_handler.c` (GPL-2.0-only),
`amdgpu/amdgpu_vkms.{c,h}` (GPL-2.0+), `include/asic_reg/dcn/dcn_4_1_0_sh_mask.h` (sans en-tête : inutilisable). La consigne
« Linux = référence uniquement » reste la règle par défaut ; ce document identifie les seuls fichiers dont la reprise est juridiquement
possible et utile (§11).

## 2. Identité matérielle

- **PCI** : `1002:1638` en `04:00.0` (relevé `docs/reference/TRIGKEY_SPEED_S5.md:16`). Linux : `amdgpu_drv.c:2156-2160` déclare
  `CHIP_RENOIR|AMD_IS_APU` pour `0x15E7, 0x1636, 0x1638, 0x164C`. `amdgpu_device.c:1545-1551` : `0x1636`/`0x164C` → `AMD_APU_IS_RENOIR`,
  **tout autre id (donc 0x1638) → `AMD_APU_IS_GREEN_SARDINE`**. `soc15.c:1118-1124` : `external_rev_id = rev_id + 0xa1` (Green Sardine).
- **IP (découverte)** : Renoir passe par `amdgpu_discovery_set_ip_blocks` cas `default` (`amdgpu_discovery.c:3451`, `:3692-3693`), donc les
  versions viennent de la **table de découverte IP** lue en mémoire (pas de table statique). Versions déduites du code :
  GC **9.3.0** (`gfx_v9_0.c:1141`, golden `golden_settings_gc_9_1_rn`), MP0/PSP **12.0.1** → préfixe `green_sardine` (`amdgpu_ucode.c:1304-1305`;
  Renoir = 11.0.3 → `renoir`, `:1285-1286`), MP1/SMU **12.0.x** → `smu_v12_0` + `renoir_ppt.c` (`amdgpu_discovery.c:2945`), DCN **2.1.0**
  (`amdgpu_dm_dmub.c:727`), SDMA **4.1.2** (`amdgpu_ucode.c` sdma `IP_VERSION(4,1,2)`, `sdma_v4_0.c:571`), VCN **2.2.0** → `vcn_v2_0` + `jpeg_v2_0`
  (`amdgpu_discovery.c:3253`), OSSSYS 4.x → `vega10_ih` (cas `CHIP_RENOIR`, `vega10_ih.c:275`), MMHUB → `mmhub_v1_0` par défaut
  (`gmc_v9_0.c:1460`), version exacte (1.5.0 ?) **à lire** au jalon 1. Asic funcs : `soc15_asic_funcs`, doorbells `vega10_doorbell_index_init`
  (`soc15.c:876`, `vega10_reg_init.c:58`).
- **Bases MMIO statiques** : `include/renoir_ip_offset.h` (MIT, 1 396 l.) : `GC_BASE` (l.100), `MMHUB_BASE` (142), `MP0_BASE` (149),
  `MP1_BASE` (156), `DCN_BASE` = `{0x12, 0xC0, 0x34C0}` (170), `OSSSYS_BASE` (175), `SDMA0_BASE` (189), `UVD0_BASE` (VCN, 224).
  Adresse octet = `(BASE.seg[REG_BASE_IDX] + mmREG) * 4` dans la BAR MMIO.
- **BAR** : BAR5 = registres (`amdgpu_device.c:3941`), BAR2 = doorbells (`amdgpu_doorbell_mgr.c:210`), BAR0 = ouverture sur la
  « VRAM » (carve-out UMA). Sur APU x86-64, Linux accède directement au carve-out par son adresse physique
  (`gmc_v9_0_mc_init`, `gmc_v9_0.c:1694`, `aper_base = gfxhub get_mc_fb_offset`).
- **Sorties vidéo du Trigkey** : **non relevées dans le dépôt** (seul `GOP 1920×1080×32`). DCN 2.1 : 4 OTG, 4 OPP, 5 encodeurs de flux,
  5 DDC, 3 DSC, 16 VMID (`dcn21_resource.c:592-601`). Pas d'eDP attendu sur un mini-PC ; HDMI et/ou DP (USB-C alt-mode ?) à établir par
  la table d'objets VBIOS (VBIOS d'APU dans l'ACPI **VFCT**, `amdgpu_bios.c:458`; format `include/atomfirmware.h`).

## 3. Firmwares requis pour 0x1638 (préfixe `green_sardine_`)

| Bloc | Fichier | Où Linux le demande | Chargé par |
|---|---|---|---|
| PSP ASD | `amdgpu/green_sardine_asd.bin` | `psp_v12_0.c:39`, `:54` | PSP (optionnel pour le rendu) |
| PSP TA (HDCP/DTM/RAP/securedisplay) | `amdgpu/green_sardine_ta.bin` | `psp_v12_0.c:40`, `:58` | PSP — **inutile au départ** |
| GFX CE/PFP/ME/MEC/RLC | `amdgpu/green_sardine_{ce,pfp,me,mec,rlc}.bin` | `gfx_v9_0.c:122-127` | PSP `LOAD_IP_FW` |
| GFX MEC2 | `green_sardine_mec2.bin` déclaré l.126 mais **jamais demandé** : `gfx_v9_0_load_mec2_fw_bin_support` renvoie faux pour 9.3.0 (`:1548-1556`) | — | MEC2 réutilise MEC |
| SDMA | `amdgpu/green_sardine_sdma.bin` | `sdma_v4_0.c:73` | PSP |
| VCN/JPEG | `amdgpu/green_sardine_vcn.bin` | `amdgpu_vcn.c:46` | PSP |
| DMCUB | `amdgpu/green_sardine_dmcub.bin` | `amdgpu_dm_dmub.h:49`, `amdgpu_dm_dmub.c:727-730` | PSP (`:231-236`) ou chargement direct |
| Découverte IP | aucun fichier : table en mémoire réservée (`amdgpu_discovery.c:307-396`) | | firmware plate-forme |
| **SMU (PMFW)** | **aucun** : firmware dans le BIOS de l'APU (smu12 ne demande rien ; version lue via ATOM `firmwareinfo`, `smu_v12_0.c:276-314`) | | plate-forme |
| **PSP sOS/sys_drv** | **aucun** : `psp_v12_0_init_microcode` ne charge que ASD/TA (`:45-67`); sOS déjà actif, `psp_hw_start` saute les chargeurs (`amdgpu_psp.c:3415-3510`) | | plate-forme |

Mode de chargement : `AMDGPU_FW_LOAD_PSP` (défaut, `amdgpu_ucode.c:560-602`). En-têtes des fichiers : `amdgpu_ucode.h` (MIT).
Les firmwares sont **signés** et vérifiés par le PSP : un fichier faux est refusé, pas exécuté.

## 4. Séquence d'initialisation Linux (référence)

1. `amdgpu_device_init` (`amdgpu_device.c:3797`) → `amdgpu_device_ip_early_init` (`:1992`) : drapeaux APU, lecture de la table de découverte
   (attente IFWI prête `MP0_SMN_C2PMSG_33 bit31`, `amdgpu_discovery.c:323-328` ; offset `vram_size - 64 KiB` ou `DRIVER_SCRATCH_0/1/2`,
   `:341-387`; format `include/discovery.h` MIT), enregistrement des blocs dans l'ordre (`amdgpu_discovery.c:4036-4110`) :
   **COMMON (soc15) → GMC v9 → IH (vega10) → PSP v12 → SMU v12 → DM (DCN 2.1) → GFX v9 → SDMA v4 → VCN v2/JPEG v2**.
2. `amdgpu_device_ip_init` (`:2393`) : `sw_init` de tous ; GMC `hw_init` anticipé + scratch + write-back (`amdgpu_wb_init`) ; pool d'IB ; BO des ucodes.
3. `hw_init_phase1` (`:2211`) : COMMON et IH seulement.
4. `amdgpu_device_fw_loading` (`:2266`) : `psp_hw_init` (`amdgpu_psp.c:4181`) → `psp_load_fw` (`:4090`) : anneau KM
   (`psp_v12_0_ring_create`, `psp_v12_0.c:146-173` : adresse dans `C2PMSG_69/70`, taille `C2PMSG_71`, commande `C2PMSG_64`, attente bit 31),
   TMR 4 Mio aligné 1 Mio (`psp_tmr_init`, `:1075`; `amdgpu_psp.h:40-41`, `GFX_CMD_ID_SETUP_TMR`), puis `psp_load_non_psp_fw` (`:4008`) :
   `GFX_CMD_ID_LOAD_IP_FW` (`psp_gfx_if.h:101`) par ucode, puis ASD/TA.
5. `hw_init_phase2` (`:2241`) : SMU (messages, tables pilote), DM (DMCUB `dm_dmub_hw_init`, `amdgpu_dm_dmub.c:165`, `dmub_srv_hw_init`
   `dmub_srv.c:815` ; DC `dcn10_init_hw` via `dcn21_init.c:35`), GFX (`gfx_v9_0_hw_init`, `:4036` : golden, constantes, `rlc.resume`, `cp_resume`),
   SDMA (`sdma_v4_0_start`, `:1354`), VCN.

## 5. Mémoire GPU

- **Carve-out UMA** (« VRAM » de l'APU) : taille réservée par le BIOS, lue par `nbio get_memsize` (`RCC_CONFIG_MEMSIZE`,
  `nbio_7_0_offset.h:4250`) ; position MC `MC_VM_FB_LOCATION_*`, offset physique `MC_VM_FB_OFFSET`. Zones déjà occupées au boot :
  framebuffer GOP, table de découverte (haut − 64 Kio), éventuels TMR plate-forme.
- **Hubs** : GFXHUB (`gfxhub_v1_0.c`) et MMHUB (`mmhub_v1_0.c`) programmés à l'identique. Ouverture système + contournement Renoir/Green
  Sardine (+1 sur `SYSTEM_APERTURE_HIGH`, `mmhub_v1_0.c:95-110`, `gfxhub_v1_0.c:105-110`).
- **GART** = VMID 0, 1 Gio pour GC 9.3.0 (`gmc_v9_0.c:1748-1749`, commentaire « DCE SG support ») ; `gfxhub_v1_0_gart_enable` (`:328`),
  `init_gart_aperture_regs` (`:54`), `setup_vmid_config` (`:255`).
- **GPUVM** : 48 bits, 4 niveaux, blocs 9 bits (`gmc_v9_0.c:1923-1934`, `amdgpu_vm_adjust_size(256*1024, 9, 3, 48)`), VMID 1-15 pour les
  contextes. PTE/PDE : `amdgpu_vm.h:57-99` (VALID, SYSTEM, SNOOPED, PDE_PTE, MTYPE) ; `gmc_v9_0_get_vm_pde/pte` (`:1021`, `:1163`).
  Invalidation TLB : `gmc_v9_0_flush_gpu_tlb` (`:778`) et version émise dans l'anneau (`:922`).
- **Scanout** depuis le carve-out par défaut ; depuis la GTT seulement avec BO USWC (`amdgpu_display.c:557-578`).

## 6. Interruptions

- **Un seul vecteur MSI** (`amdgpu_irq.c:372`, `pci_alloc_irq_vectors(…,1,1,…)`). Bouchaud a déjà MSI/MSI-X (`arch/x86_64/pci/decodage.rs:182-191`).
- **Anneau IH** en mémoire système (bus addr) : `vega10_ih_irq_init` (`vega10_ih.c:261`), `IH_CHICKEN.MC_SPACE_GPA_ENABLE` propre à Renoir
  (`:275-282`), entrée SOC15 de 32 octets (client, src_id, ring_id, vmid, pasid, données) décodée par `amdgpu_ih_decode_iv_helper`
  (`amdgpu_ih.c:263`) ; clients `include/soc15_ih_clientid.h`, sources `include/ivsrcid/*` (MIT). Exemple : fin de pipe GFX = client
  `GRBM_CP`, src 181 (`irqsrcs_gfx_9_0.h:34`, `gfx_v9_0.c:2289`).

## 7. Soumission de commandes et synchronisation

- **GFX** (PM4 type-3, opcodes `soc15d.h`, MIT) : anneau `CP_RB0_*` + doorbell BAR2 ; IB : `gfx_v9_0_ring_emit_ib_gfx` (`:5509`) ;
  barrière `gfx_v9_0_ring_emit_fence` (`:5645`, `RELEASE_MEM` fin de pipe → écriture de la séquence 64 bits + interruption) ;
  changement de VM `emit_vm_flush` (`:5724`). Tests canoniques : `ring_test_ring` (`:1194`, scratch) et `ring_test_ib` (`:1224`).
  Calcul : KIQ + MQD (`v9_structs.h`, `gfx_v9_0_kiq_init_queue` `:3848`).
- **SDMA** (paquets `vega10_sdma_pkt_open.h`, MIT) : `sdma_v4_0_ring_emit_ib` (`:807`), `emit_fence` (`:886`, FENCE + TRAP),
  copie linéaire `emit_copy_buffer` (`:2516`), `ring_test_ring` (`:1433`).
- **Barrières → objets** : `amdgpu_fence` (séquence par anneau), ordonnanceur DRM, `amdgpu_cs_ioctl` (`amdgpu_cs.c:1443` ; BO `:884`, soumission
  `:1296`), VMID dynamiques `amdgpu_vmid_grab` (`amdgpu_ids.c:452`). GFX9 **ne valide pas le PM4** : l'isolation repose sur le VMID et
  sur les fautes de registres privilégiés (`priv_reg_irq`, `gfx_v9_0_hw_init`).

## 8. Affichage (DCN 2.1)

- Chemin : DCHUB/HUBP (lecture surface) → DPP → MPC → OPP → OTG (timing) → DIO/encodeur de flux → PHY (HDMI/DP). DMCUB (microcontrôleur
  d'affichage) obligatoire pour les fonctions avancées (PSR, ABM, aux) ; DMCU désactivé selon version (`amdgpu_dm.c:532-538`).
- **Horloges d'affichage via une boîte aux lettres SMU distincte** : `MP1_C2PMSG_67/83/91` (`rn_clk_mgr_vbios_smu.c:85-131`), messages
  `SetDispclkFreq 0x4`, `SetDppclkFreq 0x7`, `SetHardMinDcfclkByFreq 0x8`, `SetDisplayCount 0xC` (`:52-66`).
- **Bascule minimale sans modeset** : l'UEFI GOP a déjà allumé un pipe. Registres (offsets `dcn_2_1_0_offset.h`, BASE_IDX 2) :
  `HUBPREQ0_DCSURF_PRIMARY_SURFACE_ADDRESS{,_HIGH}` 0x060a/0x060b (l.2184-2186), `DCSURF_FLIP_CONTROL` 0x061b (l.2218),
  `DCSURF_SURFACE_PITCH` 0x0607, `HUBP0_DCSURF_SURFACE_CONFIG` 0x05e5, `OTG0_OTG_CONTROL` 0x1b41. Lire l'adresse MC courante
  ↔ adresse physique GOP donne la correspondance carve-out ↔ MC ; réécrire l'adresse = flip synchronisé VBLANK.
- **Modeset atomique complet** (Linux : `amdgpu_dm_atomic_check`, `amdgpu_dm_atomic_commit_tail` `amdgpu_dm.c:5279`, `commit_planes` `:3883`) :
  EDID/DDC, calcul de bande passante DML, DCCG, encodeurs, liens DP (entraînement), HDMI (scrambling > 340 MHz). C'est le plus gros
  morceau du pilote (DC ≈ centaines de milliers de lignes) : à **ADAPTER** de façon très réduite (un pipe, un format, HDMI/DP 1080p60).

## 9. Accélération

- 2D : il n'existe plus de moteur 2D ; copies/remplissages par **SDMA** (copie linéaire, `CONST_FILL`) ; composition par shaders GFX.
- 3D/compute : shaders GCN5 (GFX9) compilés par ACO (Mesa) ; le noyau ne compile rien.
- Vidéo : VCN 2.2 (décodage H.264/HEVC/VP9) — hors périmètre initial.

## 10. Ce que RADV attend du noyau

- RADV n'appelle pas le matériel : il passe par `libdrm_amdgpu` (MIT) et `ac_linux_drm.c` (Mesa, MIT). Version exigée : **DRM amdgpu
  ≥ 3.59** (`amd_family.h:17`, refus `ac_gpu_info.c:1542-1548`) ; Linux actuel 3.65 (`amdgpu_drv.c:132-133`).
- Ioctls amdgpu (`include/uapi/drm/amdgpu_drm.h:41-62`, MIT ; table `amdgpu_drv.c:3106-3128`) effectivement utilisés par Mesa :
  `INFO` (DEV_INFO, MEMORY, versions FW, MAX_IBS…), `GEM_CREATE` (via libdrm), `GEM_MMAP`, `GEM_VA` (map/unmap dans la VM du client),
  `GEM_METADATA`, `GEM_OP`, `GEM_WAIT_IDLE`, `CTX` (alloc/free/priorité/état), `CS` (`ac_drm_cs_submit_raw2`, `ac_linux_drm.c:524-544`),
  `WAIT_CS`, `VM`, `BO_LIST`. `USERQ*` : hors sujet pour GFX9.
- DRM génériques : `VERSION`, `GET_CAP`, **syncobj** (create/destroy/wait/timeline/transfer/import-export sync_file, `ac_linux_drm.c:451-522`),
  **PRIME** (dma-buf fd ↔ handle) pour le partage avec le compositeur, `mmap` sur le fd de rendu.
- Pour WSI : export dma-buf + modificateurs (`drm_fourcc.h`, MIT) + présentation par le compositeur.

## 11. Décisions de réutilisation (fichier par fichier)

| Décision | Fichiers (Linux `drivers/gpu/drm/amd/…` sauf mention) | Licence vérifiée | Usage Bouchaud |
|---|---|---|---|
| **RÉUTILISER** (génération de constantes Rust, notice AMD conservée dans `THIRD_PARTY_NOTICES.md`) | `include/renoir_ip_offset.h` ; `include/asic_reg/gc/gc_9_0_{offset,sh_mask,default}.h` ; `mmhub/mmhub_1_0_*`, `mmhub/mmhub_2_0_0_offset.h` ; `athub/athub_1_0_offset.h` ; `oss/osssys_4_0_*` ; `mp/mp_12_0_0_*` ; `smuio/smuio_12_0_0_*` ; `nbio/nbio_7_0_*` ; `hdp/hdp_4_0_*` ; `sdma0/sdma0_4_0_offset.h`, `sdma0/sdma0_4_1_default.h` ; `vcn/vcn_2_0_0_*` ; `dcn/dcn_2_1_0_{offset,sh_mask}.h` ; `dpcs/dpcs_2_1_0_*` ; `include/ivsrcid/{gfx,sdma0,dcn}/*` ; `include/soc15_ih_clientid.h` | MIT (en-tête X11 vérifié, §1) | générateur hôte `tools/` → module Rust **limité aux registres utilisés** (pas de copie intégrale de 56 000 lignes) |
| **RÉUTILISER** (format binaire / protocole) | `include/discovery.h` ; `include/atomfirmware.h` ; `amdgpu/amdgpu_ucode.h` ; `amdgpu/psp_gfx_if.h` ; `amdgpu/soc15d.h` ; `amdgpu/vega10_sdma_pkt_open.h` ; `include/v9_structs.h` ; `pm/swsmu/inc/pmfw_if/smu_v12_0_ppsmc.h`, `smu12_driver_if.h` ; `display/dmub/inc/dmub_cmd.h` | MIT | structures `#[repr(C)]` transcrites, notice conservée |
| **RÉUTILISER** (ABI) | `include/uapi/drm/amdgpu_drm.h`, `drm.h`, `drm_fourcc.h` ; Mesa `libdrm_amdgpu`, RADV | MIT | ABI de `/dev/dri/renderD128` amdgpu → RADV quasi inchangé |
| **ADAPTER** (logique réécrite en Rust, licence MIT permettant aussi une transcription avec notice) | `amdgpu_discovery.c`, `psp_v12_0.c` + `amdgpu_psp.c` (sous-ensemble KM ring/TMR/LOAD_IP_FW), `smu_cmn.c` (boîte aux lettres), `gmc_v9_0.c`, `gfxhub_v1_0.c`, `mmhub_v1_0.c`, `vega10_ih.c`, `sdma_v4_0.c`, `gfx_v9_0.c` (+ `clearstate_gfx9.h`, golden RN), `rn_clk_mgr_vbios_smu.c`, `dmub_srv.c`/`dmub_dcn21.c` | MIT | réécriture ciblée Rust ; séquences et valeurs magiques reprises avec citation |
| **ÉTUDE** | `display/dc/**` (DML, link training, hwseq dcn10/20/21), `amdgpu_vm*.c`, `amdgpu_cs.c`, ordonnanceur DRM, `renoir_ppt.c` | MIT, mais volume et dépendances Linux | comprendre ; réimplémenter un sous-ensemble minimal |
| **REJETER** | `amdgpu_atpx_handler.c` (GPL-2.0-only, PX portables), `amdgpu_vkms.*` (GPL-2.0+), `dcn_4_1_0_sh_mask.h` (pas de licence), `amdkfd/**` (ROCm), TA HDCP/DTM/RAP, VCN au départ, overdrive SMU | — | hors périmètre ou non réutilisable |

Règle : toute ligne reprise d'un fichier MIT porte la notice AMD ; **aucune** reprise depuis un fichier non vérifié ; les sources du reste du
noyau Linux (DRM core, `kernel/`) restent consultatives (non vérifiées ici).

## 12. Architecture proposée pour Bouchaud

Principe : le noyau donne **l'accès** au périphérique, un service ring 3 en fait un **GPU** ; le rendu CPU et le GOP restent le filet.

**Ring 0 — `gpu-acces` (petit, générique, réutilisable par d'autres pilotes ring 3)**
1. Revendication PCI exclusive de `04:00.0` ; octroi de capacités à **un** processus de confiance : mapping BAR5 (registres, non cache),
   BAR2 (doorbells), BAR0/carve-out (WC). Révocation à la mort du processus.
2. MSI → objet événement noyau (le service dort, pas de polling) ; compteur et horodatage pour l'observabilité.
3. Allocateur DMA : pages système épinglées, adresse physique rendue au service, comptabilité par propriétaire, **libération différée**
   tant que le GPU peut y accéder (même règle que `virtio_gpu_dma.rs` : page incertaine = page conservée).
4. **Restauration GOP** : le noyau mémorise au démarrage `DCSURF_PRIMARY_SURFACE_ADDRESS{,_HIGH}` (2 registres DCN, constantes générées) et
   les réécrit si le service meurt ou en panique ; puis `gfx` repasse au backend GOP existant (`drivers/api/gpu.rs`). Seule connaissance DCN en ring 0.
5. Plus tard : pilote **AMD-Vi (IOMMU)** — sans lui, un service qui programme le GART peut adresser toute la RAM : il fait partie de la
   base de confiance, comme les pilotes ring 0 actuels. À déclarer explicitement dans `SECURITY_MODEL.md`.

**Ring 3 — `gpud` (service pilote)** : découverte IP, PSP/SMU (liste blanche de messages), GMC/GART/VM, IH, anneaux GFX/SDMA, barrières,
ordonnancement par contexte, DCN/DMCUB, chargement des firmwares depuis `/system/firmware/amdgpu/` (empreintes épinglées).

**Interface clients** : ABI `amdgpu_drm.h` sur `/dev/dri/renderD128` (nœud déjà synthétique pour VIRGL, `P10_GPU_RING3.md`) ; le noyau
relaie ioctl → IPC `gpud` et porte la sémantique fd (syncobj, dma-buf, mmap). Pour le compositeur, un nœud maître séparé (KMS minimal :
plan primaire, flip, VBLANK) — pas d'API de modeset pour les applications.

**Isolation entre clients** : une VM GPU (VMID 1-15, tables possédées par `gpud`) par fd ; BO par handle et quota (comme les textures VIRGL) ;
fautes VM → contexte coupable marqué perdu, pas de reset global ; reset `mode2` (`smu_v12_0_mode2_reset`, `smu_v12_0.c:170`) en dernier recours.

**Secours** : compositeur avec chemin CPU conservé (déjà exigé par P10) ; perte de `gpud` → restauration GOP + bascule CPU, mesurée.

## 13. Jalons incrémentaux

| # | Contenu | Critère de preuve (niveau) | Risque matériel |
|---|---|---|---|
| J0 | Générateur MIT → constantes Rust (offsets/masques utilisés), parseur de table de découverte et de VFCT/ATOM, notices | tests hôte sur valeurs connues (HOST) | aucun |
| J1 | **Lecture seule** : BAR0/2/5, `RCC_CONFIG_MEMSIZE`, `MC_VM_FB_LOCATION`, `C2PMSG_33/81`, dump de la table de découverte et de la VFCT, registres HUBP0/OTG0 ; affichage à l'écran + fichier sur clé | versions IP réelles, sorties connectées, correspondance GOP↔MC au SHA (PHYSICAL) | quasi nul. Ne **pas** lire GC avant la gestion GFXOFF (lectures possibles incohérentes/blocage) |
| J2 | **Flip DCN sans modeset** : 2 tampons dans le carve-out hors GOP/haut réservé, écriture de l'adresse de surface, attente `SURFACE_UPDATE_PENDING`, restauration GOP | mire exacte sur l'écran réel, compteur de flips, retour GOP après arrêt du service (PHYSICAL) | écran noir récupérable par redémarrage |
| J3 | Accès ring 0 générique (BAR, MSI→événement, DMA comptabilisé) + migration du code J1/J2 dans `gpud` | tests hôte + QEMU (périphérique factice) puis PHYSICAL | nul |
| J4 | SMU : `TestMessage`, `GetSmuVersion`, `GetDriverIfVersion`, `PowerUpSdma`, `PowerUpGfx`/`DisableGfxOff` (liste blanche) ; PSP : anneau KM, TMR, `LOAD_IP_FW` SDMA | réponses `PPSMC_Result_OK`/statut PSP 0, version lue (PHYSICAL) | blocage jusqu'au cycle d'alimentation possible ; **jamais** de messages overdrive (`0x1F`) ni d'horloges |
| J5 | GART (VMID 0) + IH + MSI + anneau SDMA : copie linéaire, FENCE+TRAP | 64 Mio copiés au hachage près, barrière reçue par MSI, latences (PHYSICAL) | DMA erroné = corruption mémoire : image de banc sur clé, **NVMe non monté**, motifs de garde autour des tampons |
| J6 | GFX : RLC/CE/PFP/ME/MEC via PSP, golden RN, clear state, anneau GFX, `WRITE_DATA`/IB/`RELEASE_MEM` ; puis compute trivial (binaire GCN5 compilé hors ligne) | équivalents `ring_test_ring`/`ring_test_ib`, résultat de shader vérifié (PHYSICAL) | blocage CP récupérable par reset/cycle |
| J7 | VM par client, BO/VA/CTX/CS/syncobj/PRIME dans `gpud`, nœud `renderD128` amdgpu ; port de `libdrm_amdgpu` + RADV | `vulkaninfo`, sous-ensemble dEQP-VK, isolation (accès hors VM = faute du seul client) (PHYSICAL) | faible |
| J8 | Modeset DCN minimal (EDID, 1 pipe, HDMI/DP 1080p60, DMCUB via PSP), hotplug, KMS compositeur | changement de mode puis retour, mire exacte (PHYSICAL) | timings hors norme refusés par l'écran ; aucun dommage connu ; PHY HDMI/DP sans risque électrique au niveau registre |
| J9 | GFXOFF/économie, suspension, reset mode2, VCN | cycles S3/reset sans perte du bureau | faible |

QEMU ne couvre aucune de ces étapes (pas d'émulation amdgpu) : J1-J9 n'ont de preuve qu'au niveau **PHYSICAL**, regroupées aux jalons Lab.

## 14. Risques réels (aucun dommage matériel identifié par le pilote seul)

- Tension, thermique et ventilation sont tenues par le **PMFW SMU** dans les limites fusibles ; Renoir n'expose qu'un overdrive d'horloge
  (`SetGfxclkOverdriveByFreqVid` 0x1F, `renoir_ppt.c:71`) : **interdit** par liste blanche. Pas d'accès aux fusibles par le pilote.
- Le PSP refuse les firmwares non signés ; un mauvais usage le bloque jusqu'à un **démarrage à froid** (pas un redémarrage à chaud) : à
  documenter dans la procédure Lab.
- Le vrai danger est **logiciel** : DMA GPU vers une mauvaise adresse physique (pas d'IOMMU dans Bouchaud) → corruption du noyau ou de
  données en transit vers un disque. Mesures : NVMe interne jamais monté dans les images GPU, tampons à motifs de garde, AMD-Vi à terme.
- Écran figé/noir : restauration GOP par le noyau, sinon redémarrage.

## 15. Inconnues à lever en premier (J1)

Versions IP exactes (MMHUB, OSSSYS, NBIO), sorties physiques et connecteurs, taille du carve-out (BIOS UMA), présence d'IVRS/AMD-Vi,
version DMCUB/SMU embarquée, état GFXOFF au moment de la reprise du GOP, texte exact de `LICENSE.amdgpu`.
