#!/usr/bin/env python3
"""Sauvegarde locale de développement. Ne restaure, ne pousse et ne déploie rien."""
import argparse
import fcntl
import gzip
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import time


def git(repo, *args):
    return subprocess.check_output(["git", "--no-optional-locks", "-C", str(repo), *args])


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def sync_dir(path):
    fd = os.open(path, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def state(repo):
    head = git(repo, "rev-parse", "HEAD").strip().decode()
    branch = git(repo, "rev-parse", "--abbrev-ref", "HEAD").strip().decode()
    if git(repo, "ls-files", "-u"):
        raise ValueError(f"{repo}: index en conflit, conserver le dernier point valide")
    patches = {}
    for key, args in [("index", ["--cached"]), ("travail", [])]:
        # La restauration par git apply retire un composant de chemin (-p1).
        patches[key] = git(repo, "diff", "--no-color", "--src-prefix=a/", "--dst-prefix=b/",
                           "--binary", "--full-index", "--no-ext-diff",
                           "--no-textconv", "--no-renames", *args, "--")
    others = git(repo, "ls-files", "-z", "--others", "--exclude-standard")
    files = [os.fsdecode(n) for n in others.split(b"\0") if n]
    return head, branch, patches, files


def snapshot(repo, dest, put):
    if Path(os.fsdecode(git(repo, "rev-parse", "--show-toplevel").rstrip(b"\n"))) != repo:
        raise ValueError("racine de worktree requise")
    before = state(repo)
    head, branch, patches, names = before
    obj = {"chemin": str(repo), "sha": head, "branche": branch}
    for key, data in patches.items():
        if data:
            path = dest / (key + ".patch")
            path.write_bytes(data)
            obj[key] = put(path)
    if names:
        path = dest / "non-suivis.tar.gz"
        with gzip.GzipFile(path, "wb", mtime=0) as compressed, \
                tarfile.open(fileobj=compressed, mode="w", dereference=False) as archive:
            for name in names:
                src = repo / name
                if not (src.is_symlink() or src.is_file()):
                    raise ValueError(f"entrée spéciale ou dépôt imbriqué: {src}")
                archive.add(src, arcname=name, recursive=False)
        with tarfile.open(path) as archive:
            for item in archive:
                src = repo / item.name
                if item.issym():
                    if os.readlink(src) != item.linkname:
                        raise ValueError("lien modifié")
                elif digest(src) != hashlib.file_digest(archive.extractfile(item), "sha256").hexdigest():
                    raise ValueError("fichier modifié pendant la sauvegarde")
        obj["non_suivis"] = put(path)
    if before != state(repo):
        raise ValueError(f"{repo}: modification concurrente")
    return obj


def checkpoint(root, plan):
    root.mkdir(exist_ok=True, parents=True, mode=0o700)
    if root.stat().st_mode & 0o077:
        raise ValueError("dossier privé requis (0700)")
    with (root / "verrou").open("a") as lock, tempfile.TemporaryDirectory(dir=root) as tmp:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        objects = root / "objets"
        objects.mkdir(exist_ok=True)

        def put(path):
            name = digest(path)
            target = objects / name
            if target.exists():
                if digest(target) != name:
                    raise ValueError("objet corrompu")
            else:
                with path.open("rb") as f:
                    os.fsync(f.fileno())
                os.replace(path, target)
            return name

        planfile = Path(plan)
        raw = planfile.read_bytes()
        meta = json.loads(raw)
        repos = [Path(p).expanduser().resolve(strict=True) for p in meta["worktrees"]]
        if not repos or any(root.resolve().is_relative_to(p) for p in repos):
            raise ValueError("choisir des worktrees et une destination extérieure")
        meta["worktrees"] = [snapshot(repo, Path(tmp), put) for repo in repos]
        meta["artefacts"] = {p: digest(Path(p).expanduser()) for p in meta.get("artefacts", [])}
        if raw != planfile.read_bytes():
            raise ValueError("plan modifié pendant la sauvegarde")
        sync_dir(objects)
        previous = root / "dernier.json"
        if previous.exists():
            old = json.loads(previous.read_bytes())
            old.pop("date_ns")
            if old == meta:
                return previous.resolve()
        now = time.time_ns()
        data = json.dumps(dict(meta, date_ns=now), ensure_ascii=True, indent=2) + "\n"
        path = Path(tmp) / "point"
        path.write_text(data)
        with path.open("rb") as f:
            os.fsync(f.fileno())
        final = root / f"{now}.json"
        os.replace(path, final)
        sync_dir(root)
        link = Path(tmp) / "dernier"
        link.symlink_to(final.name)
        os.replace(link, root / "dernier.json")
        sync_dir(root)
        return final


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("plan", type=Path)
    a = parser.parse_args()
    print(checkpoint(a.destination, a.plan))
