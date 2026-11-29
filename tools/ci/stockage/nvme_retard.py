"""Disque NBD en lecture seule. Retient une lecture jusqu'à son échéance invitée."""
import os
from pathlib import Path
import stat
import sys
import threading
import time

import nbdkit

API_VERSION = 2
options = {}
verrou = threading.Lock()
injecte = False
CIBLE = (8192 + 23 * 8) * 512


def config(key, value):
    if key not in ("image", "serie"):
        raise ValueError(key)
    options[key] = value


def thread_model():
    return nbdkit.THREAD_MODEL_PARALLEL


def open(readonly):
    fd = os.open(options["image"], os.O_RDONLY | os.O_NOFOLLOW)
    if not stat.S_ISREG(os.fstat(fd).st_mode):
        os.close(fd)
        raise ValueError("image ordinaire requise")
    return fd


def close(fd):
    os.close(fd)


def get_size(fd):
    return os.fstat(fd).st_size


def pread(fd, buf, offset, flags):
    global injecte
    with verrou:
        retenir = offset == CIBLE and len(buf) == 4096 and not injecte
        if retenir:
            injecte = True
    if retenir:
        print("NVME_NBD_RETIENT", file=sys.stderr, flush=True)
        fin = time.monotonic() + 30
        serie = Path(options["serie"])
        while b"NVME_IO_DELAI cid=" not in serie.read_bytes():
            if time.monotonic() >= fin:
                raise TimeoutError("échéance invitée absente")
            time.sleep(0.01)
        print("NVME_NBD_LIBERE", file=sys.stderr, flush=True)
    buf[:] = os.pread(fd, len(buf), offset)
