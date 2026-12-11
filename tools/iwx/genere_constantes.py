#!/usr/bin/env python3
"""Extrait de `if_iwxreg.h` (OpenBSD, ISC) les constantes du pilote iwx et ecrit
`src/drivers/network/iwx/regs.rs`. Une constante recopiee a la main se trompe ;
une constante evaluee par ce script reste celle du fichier source.

    genere_constantes.py CHEMIN/if_iwxreg.h CHEMIN/if_iwxvar.h > src/drivers/network/iwx/regs.rs
"""
import re, sys

PREFIXES = ("IWX_RFH", "IWX_NVM_GET_INFO", "IWX_INIT_NVM", "IWX_INIT_EXTENDED_CFG_CMD", "IWX_TX_ANT_CONFIGURATION_CMD", "IWX_INIT_COMPLETE", "IWX_CTXT_INFO", "IWX_CSR_", "IWX_HBUS_", "IWX_FH_", "IWX_UREG_", "IWX_HPM_", "IWX_PREG_",
            "IWX_PERSISTENCE", "IWX_DEVICE_FAMILY", "IWX_ALIVE", "IWX_LONG_GROUP", "IWX_SYSTEM_GROUP",
            "IWX_MAC_CONF_GROUP", "IWX_DATA_PATH_GROUP", "IWX_REGULATORY_AND_NVM_GROUP",
            "IWX_CMD_", "IWX_PHY_CONFIGURATION_CMD", "IWX_INIT_COMPLETE_NOTIF", "IWX_SCD_QUEUE",
            "IWX_TFD_", "IWX_TX_CMD", "IWX_NVM_", "IWX_MCC_UPDATE_CMD", "IWX_UCODE_ALIVE_NTFY",
            "IWX_REPLY_RX", "IWX_REPLY_ERROR", "IWX_DQA", "IWX_FIRST_TB_SIZE", "IWX_MAX_TFD_QUEUES",
            "IWX_RX_MQ", "IWX_RX_PKT", "IWX_RB_", "IWX_MAX_SCATTER", "IWX_TX_RING", "IWX_RX_RING",
            "IWX_NUM_OF_FH", "IWX_MVM_", "IWX_STA_", "IWX_MAC_", "IWX_FW_CMD_ID",
            "IWX_SCAN_", "IWX_UMAC_", "IWX_BINDING_CONTEXT_CMD", "IWX_PHY_CONTEXT_CMD",
            "IWX_ADD_STA", "IWX_REMOVE_STA", "IWX_TIME_EVENT", "IWX_SESSION_PROTECTION",
            "IWX_MGMT_MCAST_KEY", "IWX_WIDE_ID", "IWX_NOTIFICATION_", "IWX_FSEQ", "IWX_CTXT_INFO",
            "IWX_PRPH", "IWX_MAX_DRAM_ENTRY", "IWX_RX_QUEUE", "IWX_MQ_RX", "IWX_APMG", "IWX_SB_CPU", "IWX_LMPM", "IWX_CNVI", "IWX_WFPM", "IWX_RELEASE_CPU",
            "IWX_SECURE", "IWX_DBG", "IWX_UCODE_SECTION")

defs = {}
ordre = []

def evalue(expr):
    e = re.sub(r"/\*.*?\*/", "", expr).strip()
    e = re.sub(r"\b(0[xX][0-9a-fA-F]+|\d+)[uUlL]+\b", r"\1", e)
    e = re.sub(r"\(\s*(?:uint32_t|uint8_t|uint16_t|int|u_int32_t)\s*\)", "", e)
    e = e.replace("&&", " and ").replace("||", " or ")
    def sub(m):
        n = m.group(0)
        if n in defs: return str(defs[n])
        raise KeyError(n)
    e2 = re.sub(r"\bIWX_[A-Za-z0-9_]+\b", sub, e)
    if re.search(r"[A-Za-z_]", re.sub(r"0[xX][0-9a-fA-F]+", "", e2)):
        raise ValueError(e2)
    v = eval(e2, {"__builtins__": {}}, {})
    if not isinstance(v, int): raise ValueError
    return v

texte = "\n".join(open(f, encoding="utf-8", errors="replace").read() for f in sys.argv[1:])
texte = texte.replace("\\\n", " ")
motifs = list(re.finditer(r"^#define\s+(IWX_[A-Za-z0-9_]+)(?:\s+|\t+)(.+)$", texte, re.M))
motifs += list(re.finditer(r"^\s+(IWX_[A-Za-z0-9_]+)\s*=\s*([^,/]+?)\s*,?\s*(?:/\*.*)?$", texte, re.M))
motifs.sort(key=lambda m: m.start())
for m in motifs:
    nom, expr = m.group(1), m.group(2)
    if "(" in nom: continue
    try:
        defs[nom] = evalue(expr)
    except Exception:
        continue
    if nom.startswith(PREFIXES) and nom not in ordre:
        ordre.append(nom)

print("// SPDX-License-Identifier: BSD-3-Clause")
print("// Copyright(c) 2017 Intel Deutschland GmbH ; Copyright(c) 2018 - 2019 Intel Corporation.")
print("//! Constantes du pilote iwx, GENEREES par `tools/iwx/genere_constantes.py` depuis")
print("//! `sys/dev/pci/if_iwxreg.h` d'OpenBSD (commit e0d6a1edf51b), fichier Intel sous double licence")
print("//! BSD/GPLv2 : l'option BSD-3-Clause est retenue. Texte et obligations :")
print("//! `THIRD_PARTY_LICENSES/intel-iwlwifi-BSD-3-Clause.txt`. Ne pas editer a la main.")
print("#![allow(dead_code)]")
vus = set()
for n in ordre:
    v = defs[n]
    if v < 0 or v > 0xFFFFFFFF or n in vus: continue
    vus.add(n)
    print(f"pub const {n[4:]}: u32 = {v:#x};")
