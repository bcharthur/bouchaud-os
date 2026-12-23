#!/usr/bin/env python3
"""Etat de depart du pipeline graphique GFX9, en paquets SET_CONTEXT_REG.

    tools/gpu/etat_initial.py clearstate_gfx9.h > src/drivers/gpu/amd/programmes/etat_initial.bin

Source : Linux v6.12, amdgpu/clearstate_gfx9.h (AMD, licence MIT).
"""
import re, struct, sys

t = open(sys.argv[1]).read()
tables = {nom: [int(v, 16) for v in re.findall(r'^\s*(0x[0-9a-f]+|0),', corps, re.M)]
          for nom, corps in re.findall(r'unsigned int (\w+)\[\] = \{(.*?)\};', t, re.S)}
mots = []
for nom, registre, n in re.findall(r'\{(gfx9_\w+), (0x[0-9a-f]+), (\d+) \}', t):
    valeurs = tables[nom]
    assert len(valeurs) == int(n), nom
    mots += [3 << 30 | len(valeurs) << 16 | 0x69 << 8, int(registre, 16) - 0xa000, *valeurs]
sys.stdout.buffer.write(struct.pack(f'<{len(mots)}I', *mots))
