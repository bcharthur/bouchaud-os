"""Fige le disque NVMe de QEMU, commandes en vol, jusqu'a la premiere echeance de l'invite.

  nvme_fige.py SOCKET_MONITEUR JOURNAL_SERIE

Tout le disque se tait puis repart, comme un SSD qui fait son menage. Les
commandes en vol expirent ensemble : c'est UN silence, pas plusieurs.
"""
import socket
import sys
import time
from pathlib import Path


def attend(chemin, motif, delai):
    fin = time.monotonic() + delai
    while time.monotonic() < fin:
        if chemin.exists() and motif in chemin.read_bytes():
            return
        time.sleep(0.01)
    raise SystemExit(f"NVME_FIGE_ECHEC absent : {motif.decode()}")


def main():
    moniteur, serie = sys.argv[1], Path(sys.argv[2])
    fin = time.monotonic() + 20
    while True:
        try:
            s = socket.socket(socket.AF_UNIX)
            s.connect(moniteur)
            break
        except OSError:
            if time.monotonic() > fin:
                raise SystemExit("NVME_FIGE_ECHEC moniteur absent")
            time.sleep(0.05)
    s.settimeout(5)

    def commande(texte):
        s.sendall(texte.encode() + b"\n")
        recu = b""
        while b"(qemu) " not in recu:
            recu += s.recv(4096)
        return recu

    while b"(qemu) " not in s.recv(4096):
        pass
    attend(serie, b"NVME_PAR_BEGIN", 200)
    # Un octet par seconde : plus rien ne s'acheve.
    print(commande("block_set_io_throttle nvm 1 0 0 0 0 0").decode(errors="replace").strip()[-80:])
    print("NVME_FIGE_RETIENT", flush=True)
    attend(serie, b"NVME_IO_DELAI cid=", 60)
    time.sleep(0.3)
    commande("block_set_io_throttle nvm 0 0 0 0 0 0")
    print("NVME_FIGE_LIBERE", flush=True)


if __name__ == "__main__":
    main()
