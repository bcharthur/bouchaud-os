"""Disque de test nbdkit. Les écritures en attente disparaissent à la coupure."""
import errno
import os
import stat
import sys
import time

import nbdkit

API_VERSION = 2
options = {}
attente = []
phase = None
refus = False


def config(key, value):
    if key not in ("image", "faute", "reprise", "lenteur"):
        raise ValueError(key)
    options[key] = value


def thread_model():
    return nbdkit.THREAD_MODEL_SERIALIZE_ALL_REQUESTS


def open(readonly):
    fd = os.open(options["image"], os.O_RDWR | os.O_NOFOLLOW)
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise ValueError("image ordinaire requise")
    return fd


def close(fd):
    os.close(fd)


def get_size(fd):
    return os.fstat(fd).st_size


def pread(fd, buf, offset, flags):
    data = os.pread(fd, len(buf), offset)
    buf[:] = data
    for start, pending in attente:
        left = max(start, offset)
        right = min(start + len(pending), offset + len(buf))
        if left < right:
            buf[left-offset:right-offset] = pending[left-start:right-start]


def injecte(point):
    global refus
    refus |= options["faute"] == point
    if refus:
        print("DISQUE_EIO " + point, file=sys.stderr, flush=True)
        nbdkit.set_error(errno.EIO)
        raise OSError(errno.EIO, point)


def pwrite(fd, buf, offset, flags):
    global phase, refus
    data = bytes(buf)
    base = get_size(fd) - 128 * 1024 * 1024
    nouvelle = b"BOUCHAUD-BARRIERE-NEUVE-V1" in data
    reprise = b"BOUCHAUD-BARRIERE-REPRISE-V2" in data
    if offset >= base and (nouvelle or reprise):
        # Seule la nouvelle transaction de l'application rétablit le disque.
        # Un flush différé de la version précédente doit encore échouer.
        if reprise and refus and "reprise" in options and os.path.exists(options["reprise"]):
            refus = False
            options["faute"] = "aucune"
            print("DISQUE_REPRIS", file=sys.stderr, flush=True)
        print("DISQUE_CONTENU", offset, file=sys.stderr, flush=True)
        phase = "contenu"
        injecte("ecriture-contenu")
    if phase and offset in (base, base + 512):
        phase = "superbloc"
        injecte("ecriture-superbloc")
    attente.append((offset, data))


def can_flush(fd):
    return True


def flush(fd, flags):
    if phase == "contenu":
        time.sleep(float(options.get("lenteur", 0)))
    if phase:
        injecte("barriere-" + phase)
    for offset, data in attente:
        if os.pwrite(fd, data, offset) != len(data):
            raise OSError(errno.EIO, "écriture courte")
    os.fdatasync(fd)
    attente.clear()
    if phase:
        print("DISQUE_DURABLE " + phase, file=sys.stderr, flush=True)
    if phase == "superbloc":
        injecte("barriere-superbloc-apres")
