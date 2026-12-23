#!/usr/bin/env python3
"""What ends up in the programs of ReclaimFS, with licenses and checksums.

One source for the license texts and for the list of dependencies, so that the two agree. It uses
the standard library only and downloads nothing itself. `spdx` also runs no code of a dependency.

    components.py licenses <file>                     the license texts
    components.py inventory <folder> <file.json>      what is in the packages of a folder
    components.py spdx <file.json> <folder> <out>     the list of dependencies, SPDX 2.3

Exit status: 0 written, 1 a license is missing or not allowed, or something could not be read.
"""

import base64
import hashlib
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parent.parent
UI = ROOT / "apps" / "desktop"
TARGET = "x86_64-unknown-linux-gnu"
PROGRAMS = ("reclaimfs-cli", "reclaimfs-desktop")
REPOSITORY = "https://github.com/ayushchandrapatel7051/ReclaimFS"
# Allowed for the UI bundle only. They are not in deny.toml, because cargo-deny reads crates.
BUNDLE_ONLY = {"0BSD", "ISC", "OFL-1.1"}
# Crates of the standard library that only tests and macros use, so no program contains them.
STD_UNUSED = {"getopts", "proc_macro", "rustc_literal_escaper", "test"}
LICENSE_FILE = re.compile(r"(?i)^(licen[cs]es?|copying|copyright|notice|unlicense)([-_.].*)?$")

MIT = """MIT License

Copyright (c) {holders}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT
OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
"""

BSD3 = """Copyright (c) {holders}

Redistribution and use in source and binary forms, with or without modification, are permitted
provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions
   and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of
   conditions and the following disclaimer in the documentation and/or other materials provided
   with the distribution.
3. Neither the name of the copyright holder nor the names of its contributors may be used to
   endorse or promote products derived from this software without specific prior written
   permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
"""


class Failure(Exception):
    pass


def run(command, cwd=ROOT):
    done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, check=False)
    if done.returncode != 0:
        raise Failure(f"{' '.join(command[:3])} failed:\n{done.stderr.strip()}")
    return done.stdout


def read(path):
    return Path(path).read_text(encoding="utf-8", errors="replace")


def version():
    return tomllib.loads(read(ROOT / "Cargo.toml"))["workspace"]["package"]["version"]


# --- Licenses ---


def normalize(expression):
    # Old crates write `MIT/Apache-2.0` for a choice.
    return re.sub(r"\s*/\s*", " OR ", expression.strip())


def atoms(expression):
    return [a for a in re.split(r"\s*(?:\(|\)|\bAND\b|\bOR\b)\s*", expression) if a]


def satisfied(expression, allowed):
    tokens = re.findall(r"\(|\)|[^\s()]+", expression)
    position = 0

    def peek():
        return tokens[position] if position < len(tokens) else None

    def take():
        nonlocal position
        position += 1
        return tokens[position - 1]

    def either():
        value = both()
        while peek() == "OR":
            take()
            value = both() or value
        return value

    def both():
        value = one()
        while peek() == "AND":
            take()
            value = one() and value
        return value

    def one():
        token = take()
        if token == "(":
            value = either()
            take()
            return value
        if peek() == "WITH":
            take()
            token = f"{token} WITH {take()}"
        return token in allowed

    return either()


def license_texts(folder, extra=None):
    """The license files that come with a package, as (name, text)."""
    found = {}
    for entry in sorted(Path(folder).iterdir()):
        if not LICENSE_FILE.match(entry.name):
            continue
        for path in sorted(entry.rglob("*")) if entry.is_dir() else [entry]:
            # A source file called `license.rs` is not a license.
            if path.is_file() and path.suffix not in {".rs", ".js", ".ts", ".py"}:
                found[str(path.relative_to(folder))] = read(path)
    if extra:
        path = Path(folder) / extra
        if path.is_file():
            found[extra] = read(path)
    return sorted(found.items())


def standard_texts(component, others):
    """For a package that ships no text: the standard one of each license, with its authors."""
    holders = ", ".join(component["authors"]) or f"the authors of {component['name']}"
    texts = []
    for license_id in atoms(component["license"]):
        if license_id not in component["allowed"]:
            continue
        if license_id == "MIT":
            text = MIT.format(holders=holders)
        elif license_id == "BSD-3-Clause":
            text = BSD3.format(holders=holders)
        elif license_id.startswith("Apache-2.0"):
            text = read(ROOT / "LICENSE-APACHE")
        elif license_id == "MPL-2.0":
            # Its text is the same everywhere, so another package that has it will do.
            text = next(
                (
                    body
                    for other in others
                    for _, body in other["texts"]
                    if body.lstrip().startswith("Mozilla Public License Version 2.0")
                ),
                None,
            )
        else:
            text = None
        if text is None:
            raise Failure(f"no text for {license_id}, which {component['name']} needs")
        texts.append((f"standard text of {license_id}, by {holders}", text))
    return texts


# --- Crates, the standard library and SQLite ---


def tree(edges):
    out = run(
        ["cargo", "tree", "--locked", "--target", TARGET, "-e", edges, "--prefix", "none"]
        + ["-f", "{p}"]
        + [part for name in PROGRAMS for part in ("-p", name)]
    )
    return {tuple(line.split()[:2]) for line in out.splitlines() if line}


def crates():
    # `cargo tree` knows which features the programs turn on. `cargo metadata` also turns on
    # those of tests, so it only serves for the details.
    used = tree("normal,build")
    at_run_time = tree("normal")
    metadata = json.loads(
        run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET])
    )
    lock = tomllib.loads(read(ROOT / "Cargo.lock"))
    checksums = {(p["name"], p["version"]): p.get("checksum") for p in lock["package"]}

    components = []
    for package in metadata["packages"]:
        name, number = package["name"], package["version"]
        key = (name, f"v{number}")
        if key not in used or package["source"] is None:
            continue
        folder = Path(package["manifest_path"]).parent
        components.append(
            {
                "kind": "crate",
                "name": name,
                "version": number,
                "license": normalize(package["license"] or ""),
                "authors": package["authors"],
                "download": f"https://crates.io/api/v1/crates/{name}/{number}/download",
                "checksum": ["SHA256", checksums[(name, number)]],
                "build_only": key not in at_run_time,
                "texts": license_texts(folder, package["license_file"]),
            }
        )
        if name == "libsqlite3-sys":
            components.append(sqlite(folder))
    return components


def sqlite(folder):
    header = read(folder / "sqlite3" / "sqlite3.h")
    number = re.search(r'^#define SQLITE_VERSION\s+"([^"]+)"', header, re.M).group(1)
    blessing = (
        "SQLite is in the public domain (https://sqlite.org/copyright.html). Its authors disclaim\n"
        "copyright. In place of a legal notice, here is a blessing:\n\n"
        "    May you do good and not evil.\n"
        "    May you find forgiveness for yourself and forgive others.\n"
        "    May you share freely, never taking more than you give.\n"
    )
    return {
        "kind": "sqlite",
        "name": "SQLite",
        "version": number,
        "license": "blessing",
        "authors": [],
        "download": "NOASSERTION",
        "checksum": None,
        "build_only": False,
        "texts": [("public domain", blessing)],
    }


def standard_library():
    """Rust's standard library and the crates inside of it, which `cargo` does not list."""
    sysroot = Path(run(["rustc", "--print", "sysroot"]).strip())
    number = run(["rustc", "--version"]).split()[1]
    docs = sysroot / "share" / "doc" / "rust"
    linked = {
        path.name[3:].rsplit("-", 1)[0]
        for path in (sysroot / "lib" / "rustlib" / TARGET / "lib").glob("lib*.rlib")
    } - STD_UNUSED

    def component(name, number, license_id, authors, texts):
        return {
            "kind": "rust-std",
            "name": name,
            "version": number,
            "license": normalize(license_id),
            "authors": authors,
            "download": "NOASSERTION",
            "checksum": None,
            "build_only": False,
            "texts": texts,
        }

    own = [
        (f"LICENSE ({license_id})", read(docs / "licenses" / f"{license_id}.txt"))
        for license_id in ("Apache-2.0", "MIT")
    ]
    components = [
        component("Rust standard library", number, "MIT OR Apache-2.0", ["The Rust Project Developers"], own)
    ]
    sections = re.split(r"<h3>\N{PACKAGE} ", read(docs / "COPYRIGHT-library.html"))[1:]
    for section in sections:
        title = section.split("</h3>", 1)[0]
        name, _, crate_version = title.rpartition("-")
        if name not in linked and name.replace("-", "_") not in linked:
            continue
        license_id = re.search(r"<b>License:</b>\s*([^<]+)</p>", section)
        authors = re.search(r"<b>Authors:</b>\s*([^<]*)</p>", section)
        texts = re.findall(r"<code>([^<]+)</code></summary>\s*<pre>(.*?)</pre>", section, re.S)
        components.append(
            component(
                name,
                crate_version,
                license_id.group(1) if license_id else "",
                [html.unescape(a) for a in [authors.group(1).strip()] if authors and a],
                [(file, html.unescape(text)) for file, text in texts],
            )
        )
    if len(components) == 1:
        raise Failure("found no crates of the standard library, so COPYRIGHT-library.html changed")
    return components


# --- npm packages in the UI bundle ---

# Asks the bundler which modules it put into the bundle. package.json would name too much and too
# little: tools that are not shipped, and not what the packages depend on.
MODULES = """
import { build } from "vite";
const ids = new Set();
await build({
  logLevel: "silent",
  build: { write: false },
  plugins: [{
    name: "list-modules",
    generateBundle(_, bundle) {
      for (const chunk of Object.values(bundle)) {
        if (chunk.type === "chunk") chunk.moduleIds.forEach((id) => ids.add(id));
      }
    },
  }],
});
process.stdout.write("\\n" + JSON.stringify([...ids]));
"""


def package_folder(specifier):
    parts = specifier.split("/")
    name = "/".join(parts[:2] if specifier.startswith("@") else parts[:1])
    return UI / "node_modules" / name


def bundled_folders():
    ids = json.loads(run(["node", "--input-type=module", "-e", MODULES], cwd=UI).splitlines()[-1])
    folders = set()
    styles = []
    for module in ids:
        path = module.lstrip("\0").split("?")[0]
        if "/node_modules/" in path:
            before, after = path.rsplit("/node_modules/", 1)
            parts = after.split("/")
            name = "/".join(parts[:2] if after.startswith("@") else parts[:1])
            folders.add(Path(before) / "node_modules" / name)
        elif path.startswith(("vite/", "rolldown/")):
            # Helpers that the bundler writes into the bundle itself.
            folders.add(package_folder(path))
        elif not Path(path).is_file():
            raise Failure(f"the bundle has a module of unknown origin: {path!r}")
        if path.endswith(".css"):
            styles.append(Path(path))
    # Imports inside of style sheets are not modules of their own.
    while styles:
        for specifier in re.findall(r'@import\s+["\']([^"\'./][^"\']*)["\']', read(styles.pop())):
            folder = package_folder(specifier)
            if folder not in folders:
                folders.add(folder)
                styles.extend(folder.glob("index.css"))
    return sorted(folders)


def npm_packages():
    lock = json.loads(read(UI / "package-lock.json"))["packages"]
    components = []
    for folder in bundled_folders():
        manifest = json.loads(read(folder / "package.json"))
        entry = lock[folder.relative_to(UI).as_posix()]
        author = manifest.get("author")
        author = author.get("name") if isinstance(author, dict) else author
        algorithm, digest = entry["integrity"].split()[0].split("-", 1)
        texts = license_texts(folder)
        # Vite's file goes on with the licenses of its tools, which are not in the bundle.
        if manifest["name"] == "vite":
            texts = [(n, t.split("# Licenses of bundled dependencies")[0]) for n, t in texts]
        if manifest.get("license") == "OFL-1.1":
            texts = [(n, reserved_name(t) + t) for n, t in texts]
        components.append(
            {
                "kind": "npm",
                "name": manifest["name"],
                "version": manifest["version"],
                "license": normalize(manifest.get("license") or ""),
                "authors": [author] if author else [],
                "download": entry["resolved"],
                "checksum": [algorithm.upper(), base64.b64decode(digest).hex()],
                "build_only": False,
                "texts": texts,
            }
        )
    return components


def reserved_name(text):
    """Says which names a font keeps for itself, which a changed copy may not use."""
    copyright_line = text.strip().splitlines()[0]
    names = re.search(r"with Reserved Font Names? (.+)", copyright_line, re.I)
    said = f"Reserved Font Name: {names.group(1)}" if names else "No Reserved Font Name is declared."
    return f"Font under the SIL Open Font License. {said}\n\n"


def everything():
    deny = tomllib.loads(read(ROOT / "deny.toml"))["licenses"]["allow"]
    components = crates()
    # A crate that the programs and the standard library share is named once.
    known = {(c["name"], c["version"]) for c in components}
    components += [c for c in standard_library() if (c["name"], c["version"]) not in known]
    components += npm_packages()
    problems = []
    for component in components:
        allowed = set(deny) | {"blessing"}
        if component["kind"] == "npm":
            allowed |= BUNDLE_ONLY
        component["allowed"] = allowed
        label = f"{component['name']} {component['version']}"
        if not component["license"]:
            problems.append(f"{label} states no license")
        elif not satisfied(component["license"], allowed):
            problems.append(f"{label} has a license that is not allowed: {component['license']}")
    if problems:
        raise Failure("\n".join(problems))
    components.sort(key=lambda c: (c["name"].lower(), c["version"], c["kind"]))
    for component in components:
        if not component["texts"]:
            component["texts"] = standard_texts(component, components)
    return components


def write_licenses(out):
    components = everything()
    lines = [
        "Third-party software in ReclaimFS",
        "",
        "ReclaimFS itself is under the MIT or the Apache 2.0 license. Its programs contain the",
        "software below. The list comes first, then each license text with everything that uses it.",
        "",
    ]
    texts = {}
    for component in components:
        label = f"{component['name']} {component['version']}"
        lines.append(f"  {label}: {component['license']}")
        for _, text in component["texts"]:
            body = "\n".join(line.rstrip() for line in text.strip("\n").splitlines())
            # The same license is often wrapped or indented in another way.
            key = " ".join(body.split())
            users = texts.setdefault(key, (body, []))[1]
            if label not in users:
                users.append(label)
    for body, users in sorted(texts.values(), key=lambda t: (t[1][0].lower(), t[0])):
        lines += ["", "=" * 80, "Used by: " + ", ".join(users), "=" * 80, "", body]
    Path(out).write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"{out}: {len(components)} components, {len(texts)} license texts", file=sys.stderr)


# --- Libraries that the AppImage brings from the build system ---


def release_files(folder):
    number = version()
    return [
        Path(folder) / name
        for name in (
            f"reclaimfs_{number}_amd64.deb",
            f"reclaimfs-{number}-1.x86_64.rpm",
            f"ReclaimFS-{number}-x86_64.AppImage",
            f"reclaimfs-{number}-x86_64-linux.tar.gz",
        )
    ]


def appimage_libraries(appimage):
    """The packages of the build system whose files are inside, and the files of no package."""
    with appimage.open("rb") as file:
        if file.read(4) != b"\x7fELF":
            print(f"{appimage.name} is not a program, so its libraries are not listed", file=sys.stderr)
            return [], []
    with tempfile.TemporaryDirectory(dir=appimage.parent.parent) as folder:
        copy = Path(folder) / "app.AppImage"
        shutil.copyfile(appimage, copy)
        copy.chmod(0o700)
        run([str(copy), "--appimage-extract"], cwd=folder)
        root = Path(folder) / "squashfs-root"
        files = []
        for path in sorted(root.rglob("*")):
            if path.is_symlink() or not path.is_file() or path.name.startswith("reclaimfs"):
                continue
            with path.open("rb") as file:
                if file.read(4) == b"\x7fELF":
                    files.append(path.relative_to(root).as_posix())

    patterns = sorted({"*/" + Path(f).name for f in files})
    # Exit status 1 only says that some file belongs to no package.
    search = subprocess.run(
        ["dpkg-query", "-S", *patterns], capture_output=True, text=True, check=False
    )
    owners = {}
    for line in search.stdout.splitlines():
        packages, _, path = line.partition(": ")
        owners[path] = packages.split(",")[0].split(":")[0]
    names, unknown = set(), []
    for file in files:
        relative = file.removeprefix("usr/").removeprefix("lib/")
        matches = [p for p in owners if p.endswith("/" + relative)] or [
            p for p in owners if Path(p).name == Path(file).name
        ]
        # The library that the build links against, not a copy for another purpose.
        matches.sort(key=lambda p: ("x86_64-linux-gnu" not in p, len(p), p))
        if matches:
            names.add(owners[matches[0]])
        else:
            unknown.append(file)
    libraries = []
    for name in sorted(names):
        number = run(["dpkg-query", "-W", "-f", "${Version}", f"{name}:amd64"])
        libraries.append({"name": name, "version": number})
    return libraries, unknown


def write_inventory(folder, out):
    appimage = release_files(folder)[2]
    libraries, unknown = appimage_libraries(appimage.resolve())
    components = everything()
    for component in components:
        del component["texts"], component["allowed"]
    created = os.environ.get("SOURCE_DATE_EPOCH") or run(["git", "log", "-1", "--format=%ct"]).strip()
    inventory = {
        "version": version(),
        "created": int(created),
        "components": components,
        "appimage": {"libraries": libraries, "unknown": unknown},
    }
    Path(out).write_text(json.dumps(inventory, indent=1, sort_keys=True) + "\n", encoding="utf-8")


# --- SPDX ---


def sha256(path):
    with Path(path).open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def write_spdx(source, folder, out):
    inventory = json.loads(read(source))
    number = inventory["version"]
    if number != version():
        raise Failure(f"the inventory is of version {number}, Cargo.toml says {version()}")
    packages, relationships, identifiers = [], [], set()

    def package(name, package_version, license_id, download, purl=None, checksum=None, **more):
        base = "SPDXRef-" + re.sub(r"[^A-Za-z0-9.-]", "-", f"{name}-{package_version}")
        identifier, suffix = base, 1
        while identifier in identifiers:
            suffix += 1
            identifier = f"{base}-{suffix}"
        identifiers.add(identifier)
        entry = {
            "SPDXID": identifier,
            "name": name,
            "versionInfo": package_version,
            "downloadLocation": download,
            "filesAnalyzed": False,
            "licenseConcluded": "NOASSERTION",
            "licenseDeclared": license_id,
            "copyrightText": "NOASSERTION",
            **more,
        }
        if checksum:
            entry["checksums"] = [{"algorithm": checksum[0], "checksumValue": checksum[1]}]
        if purl:
            entry["externalRefs"] = [
                {"referenceCategory": "PACKAGE-MANAGER", "referenceType": "purl", "referenceLocator": purl}
            ]
        packages.append(entry)
        return identifier

    def relate(one, kind, other):
        relationships.append(
            {"spdxElementId": one, "relationshipType": kind, "relatedSpdxElement": other}
        )

    program = package("reclaimfs", number, "MIT OR Apache-2.0", REPOSITORY)
    appimage = None
    for path in release_files(folder):
        identifier = package(
            path.name,
            number,
            "NOASSERTION",
            f"{REPOSITORY}/releases/download/v{number}/{path.name}",
            checksum=["SHA256", sha256(path)],
            packageFileName=path.name,
        )
        relate("SPDXRef-DOCUMENT", "DESCRIBES", identifier)
        relate(identifier, "GENERATED_FROM", program)
        if path.suffix == ".AppImage":
            appimage = identifier

    for component in inventory["components"]:
        name, at = component["name"], component["version"]
        purl = None
        if component["kind"] == "crate":
            purl = f"pkg:cargo/{name}@{quote(at)}"
        elif component["kind"] == "npm":
            purl = f"pkg:npm/{quote(name)}@{quote(at)}"
        identifier = package(
            name, at, component["license"], component["download"], purl, component["checksum"]
        )
        if component["build_only"]:
            relate(identifier, "BUILD_DEPENDENCY_OF", program)
        else:
            relate(program, "DEPENDS_ON", identifier)

    for library in inventory["appimage"]["libraries"]:
        name, at = library["name"], library["version"]
        purl = f"pkg:deb/ubuntu/{quote(name)}@{quote(at)}?arch=amd64"
        identifier = package(name, at, "NOASSERTION", "NOASSERTION", purl)
        relate(appimage, "CONTAINS", identifier)
    if inventory["appimage"]["unknown"]:
        listed = ", ".join(inventory["appimage"]["unknown"])
        next(p for p in packages if p["SPDXID"] == appimage)["comment"] = (
            f"Also inside, from no package of the build system: {listed}"
        )

    digest = hashlib.sha256(json.dumps([packages, relationships], sort_keys=True).encode())
    document = {
        "spdxVersion": "SPDX-2.3",
        "dataLicense": "CC0-1.0",
        "SPDXID": "SPDXRef-DOCUMENT",
        "name": f"reclaimfs-{number}",
        "documentNamespace": f"{REPOSITORY}/spdx/{number}/{digest.hexdigest()}",
        "creationInfo": {
            "created": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(inventory["created"])),
            "creators": ["Tool: reclaimfs-scripts-components"],
        },
        "packages": packages,
        "relationships": relationships,
    }
    Path(out).write_text(json.dumps(document, indent=1) + "\n", encoding="utf-8")


def main(arguments):
    commands = {"licenses": (write_licenses, 1), "inventory": (write_inventory, 2), "spdx": (write_spdx, 3)}
    if not arguments or arguments[0] not in commands or len(arguments) - 1 != commands[arguments[0]][1]:
        print(__doc__, file=sys.stderr)
        return 1
    try:
        commands[arguments[0]][0](*arguments[1:])
    except (Failure, OSError, KeyError) as error:
        said = repr(error) if isinstance(error, KeyError) else error
        print(f"components.py: {said}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
