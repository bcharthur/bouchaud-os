#!/usr/bin/env python3
"""Serveur DHCP minimal de banc (BOUCHAUD_LAB_PHYSIQUE_V1, repetition QEMU).

    dhcp_banc.py INTERFACE IP_SERVEUR IP_CLIENT [JOURNAL]

Un seul bail, pour la seule machine du segment TAP de `repetition_qemu.sh`.
Il existe parce que dnsmasq ne peut pas abandonner ses privileges dans un
espace de noms utilisateur sans `newuidmap`. DISCOVER -> OFFER, REQUEST ->
ACK ; tout le reste est ignore. Jamais sur un vrai reseau.
DHCP_BANC_BAIL_S : duree du bail annoncee (defaut 3600 ; la repetition
reseau l'abaisse pour jouer renouvellement et expiration).
"""
import os
import socket
import struct
import sys
import time

MAGIC = b"\x63\x82\x53\x63"


def options(brut: bytes) -> dict:
    o, i = {}, 0
    while i < len(brut) and brut[i] != 255:
        if brut[i] == 0:
            i += 1
            continue
        o[brut[i]] = brut[i + 2:i + 2 + brut[i + 1]]
        i += 2 + brut[i + 1]
    return o


def reponse(requete: bytes, genre: int, serveur: bytes, client: bytes) -> bytes:
    xid, flags, chaddr = requete[4:8], requete[10:12], requete[28:44]
    entete = struct.pack("!BBBB", 2, 1, 6, 0) + xid + b"\0\0" + flags + b"\0" * 4 + client + serveur + b"\0" * 4
    opts = (bytes([53, 1, genre]) + bytes([54, 4]) + serveur + bytes([51, 4]) + struct.pack("!I", int(os.environ.get("DHCP_BANC_BAIL_S", "3600")))
            + bytes([1, 4, 255, 255, 255, 0]) + bytes([3, 4]) + serveur + bytes([6, 4]) + serveur + b"\xff")
    return entete + chaddr + b"\0" * 192 + MAGIC + opts


def main() -> int:
    interface, serveur, client = sys.argv[1], socket.inet_aton(sys.argv[2]), socket.inet_aton(sys.argv[3])
    journal = open(sys.argv[4], "a", buffering=1) if len(sys.argv) > 4 else sys.stdout
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_BINDTODEVICE, interface.encode())
    s.bind(("0.0.0.0", 67))
    while True:
        brut, _ = s.recvfrom(2048)
        if len(brut) < 240 or brut[0] != 1 or brut[236:240] != MAGIC:
            continue
        genre = options(brut[240:]).get(53, b"\0")[0]
        if genre in (1, 3):  # DISCOVER, REQUEST
            s.sendto(reponse(brut, 2 if genre == 1 else 5, serveur, client), ("255.255.255.255", 68))
            journal.write(f"{time.strftime('%H:%M:%S')} {'OFFER' if genre == 1 else 'ACK'} {sys.argv[3]}\n")


if __name__ == "__main__":
    raise SystemExit(main())
