"""Reproduce the two locally verified Ubuntu archives for the 0.1.1 drafts."""
from concurrent.futures import ThreadPoolExecutor
import hashlib
import os
from pathlib import Path
import subprocess
import tarfile
from urllib.parse import quote

cache = Path(os.environ.get("SOURCE_CACHE", "target/jammy"))
cache.mkdir(parents=True, exist_ok=True)
archives = {"0.1.1-rc.2": 1798425691, "0.1.1": 1798426796}
sources = Path(__file__).with_name("jammy-sources.sha256").read_text().splitlines()
snapshot = "https://snapshot.ubuntu.com/ubuntu/"
archive = "https://archive.ubuntu.com/ubuntu/"


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def retrieve(line):
    checksum, name = line.split()
    if Path(name).is_absolute() or ".." in Path(name).parts:
        raise ValueError(name)
    path = cache / name
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.is_file() and digest(path) == checksum:
        return path
    if name.startswith("snapshot-20261213/"):
        urls = [snapshot + "20261213T000000Z/" + name.split("/", 1)[1]]
    else:
        urls = [snapshot + stamp + "/" + quote(name, safe="/+~")
                for stamp in ("20261227T100000Z", "20261213T000000Z")]
        if name.startswith("pool/") or name.startswith("dists/jammy/"):
            urls.insert(0, archive + quote(name, safe="/+~"))
    for url in urls:
        result = subprocess.run(["curl", "-fsSL", "--retry", "3", "--proto", "=https",
                                 "--max-time", "300", "-o", path, url])
        if result.returncode == 0 and digest(path) == checksum:
            return path
    raise ValueError("No matching Ubuntu source for " + name)


with ThreadPoolExecutor(6) as pool:
    files = list(pool.map(retrieve, sources))
for version, timestamp in archives.items():
    output = Path("reclaimfs-" + version + "-ubuntu-sources.tar")
    with tarfile.open(output, "w") as tar:
        for path in files:
            member = tar.gettarinfo(str(path), "ubuntu-src/" + path.relative_to(cache).as_posix())
            member.uid = member.gid = 0
            member.uname = member.gname = ""
            member.mtime = timestamp
            member.mode = 0o664
            with path.open("rb") as stream:
                tar.addfile(member, stream)
    print(digest(output), output)
