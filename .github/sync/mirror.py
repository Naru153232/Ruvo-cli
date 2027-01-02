"""npmの公開済み安定版を検査し、CLIとビルド用ソースだけをGitに記録する。"""

import argparse
import base64
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import urllib.request


REGISTRY = "https://registry.npmjs.org/@ruvodev/"
# https://registry.npmjs.org/-/npm/v1/keys の署名鍵。鍵交代時は確認して更新する。
KEY_ID = "SHA256:DhQ8wR5APBvFHLF/+Tc+AYvPOdTpcIDqOhxsBHRwC7U"
PUBLIC_KEY = """-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEY6Ya7W++7aUPzvMTrezH6Ycx3c+
HOKYCcNGybJZSCJq/fd7Qa8uuAKtdIkUQtQiEKERhAmE5lMMJhP8OkDOa2g==
-----END PUBLIC KEY-----
"""
STABLE = re.compile(r"(?:0|[1-9]\d{0,8})(?:\.(?:0|[1-9]\d{0,8})){2}", re.ASCII)
CLI = {"LICENSE", "README.md", "bin/project.mjs", "bin/ruvo.mjs", "package.json"}
SOURCE = {"LICENSE", "package.json", "Cargo.toml", "Cargo.lock", "rust-toolchain.toml",
          "packages/ruvo/package.json", "docs/ai-guide.md", "examples/counter/tsconfig.json"}
CODE = re.compile(r"(?:crates/ruvo-[a-z0-9-]+/|packages/ruvo/src/)"
                  r"(?:[A-Za-z0-9_-][A-Za-z0-9_.-]*/)*[A-Za-z0-9_-][A-Za-z0-9_.-]*"
                  r"\.(?:rs|toml|ts|tsx|css|js|cjs|mjs|json|java|swift|tsv|cpp|plist|xml|h|html|svg|md)")
MIB = 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def version(value):
    require(STABLE.fullmatch(value), "Expected a stable numeric version")
    return tuple(map(int, value.split(".")))


def pending(current, metadata):
    latest = metadata["dist-tags"]["latest"]
    low, high = version(current), version(latest)
    require(high >= low, "Refusing to downgrade")
    versions = [v for v, info in metadata["versions"].items()
                if STABLE.fullmatch(v) and low < version(v) <= high and not info.get("deprecated")]
    require(low == high or latest in versions, "Latest is missing or deprecated")
    return sorted(versions, key=version)


def fetch(url, limit):
    # 固定ホストのURLだけを組み立て、転送先やnpm設定ファイルには依存しない。
    opener = urllib.request.build_opener(NoRedirect())
    with opener.open(url, timeout=30) as response:
        data = response.read(limit + 1)
        require(response.status == 200 and len(data) <= limit, "Invalid registry response")
        return data


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def verify_signature(name, release, dist):
    message = f"@ruvodev/{name}@{release}:{dist['integrity']}".encode()
    with tempfile.TemporaryDirectory() as directory:
        key = Path(directory, "key.pem")
        key.write_text(PUBLIC_KEY)
        sig = Path(directory, "signature")
        for entry in dist["signatures"]:
            if entry["keyid"] == KEY_ID:
                sig.write_bytes(base64.b64decode(entry["sig"], validate=True))
                result = subprocess.run(["openssl", "dgst", "-sha256", "-verify", key,
                                         "-signature", sig], input=message, capture_output=True)
                if result.returncode == 0:
                    return
    raise ValueError("Invalid npm registry signature or unknown signing key")


def read_files(name, archive):
    # extractall は使わない。展開量を制限し、検査が完了するまで一切書き出さない。
    with gzip.GzipFile(fileobj=io.BytesIO(archive)) as gz:
        data = gz.read(48 * MIB + 1)
    require(len(data) <= 48 * MIB, "Oversized archive")
    files, seen = {}, set()
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as tar:
        for entry in tar:
            require(entry.type in (tarfile.REGTYPE, tarfile.AREGTYPE) and not entry.sparse
                    and 0 <= entry.size <= 4 * MIB and len(files) < 5000, "Invalid archive member")
            require(entry.name.startswith("package/"), "Missing package prefix")
            path = entry.name[8:]
            require(len(path) <= 240 and path.lower() not in seen and ".." not in path
                    and all(not p.endswith(".") for p in path.split("/")), "Invalid or duplicate path")
            # source の README.md は 0.1.24 から入る。以前の版にはないので必須にはしない。
            allowed = (path in CLI if name == "cli"
                       else path in SOURCE or path == "README.md" or CODE.fullmatch(path))
            require(allowed, "Unexpected package path")
            seen.add(path.lower())
            content = tar.extractfile(entry).read()
            text = content.decode("utf-8")
            require("\x00" not in text and "/Users/" not in text and "@icloud.com" not in text.lower()
                    and not re.search(r"-----BEGIN [A-Z ]*PRIVATE KEY-----", text),
                    "Binary, private key or personal data detected")
            files[path] = content
    return files


def package(name, release, meta):
    require(name in ("cli", "source") and STABLE.fullmatch(release), "Unexpected package")
    info = meta["versions"][release]
    dist = info["dist"]
    url = f"{REGISTRY}{name}/-/{name}-{release}.tgz"
    require(not info.get("deprecated") and dist["tarball"] == url, "Invalid distribution")
    verify_signature(name, release, dist)
    archive = fetch(url, 12 * MIB)
    digest = base64.b64encode(hashlib.sha512(archive).digest()).decode()
    require(dist["integrity"] == "sha512-" + digest, "Invalid SHA-512 digest")
    files = read_files(name, archive)
    require(len(files) == dist["fileCount"] and (CLI if name == "cli" else SOURCE) <= files.keys(),
            "Incomplete package")
    manifest = json.loads(files["package.json"])
    require(manifest["name"] == "@ruvodev/" + name and manifest["version"] == release
            and manifest["license"] == "MIT" and not manifest.get("scripts")
            and files["LICENSE"] == Path("LICENSE").read_bytes(), "Unexpected package metadata")
    if name == "cli":
        require(manifest["dependencies"] == {"@ruvodev/source": release}
                and manifest["bin"] == {"ruvo": "bin/ruvo.mjs"}, "Unexpected CLI dependency")
    else:
        cargo = tomllib.loads(files["Cargo.toml"].decode())
        require(cargo["workspace"]["package"]["version"] == release
                and json.loads(files["packages/ruvo/package.json"])["version"] == release
                and {"crates/ruvo-cli/src/main.rs", "packages/ruvo/src/index.ts"} <= files.keys(),
                "Mismatched source version")
    return files


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


# 全言語の版番号とリンクを先に検査し、どれか一つでも合わなければ更新を中止する。
def readme_updates(current, release):
    replacements = {}
    for path in [Path("README.md"), *sorted(Path("languages/readme").glob("*.md"))]:
        require(path.resolve() == Path.cwd() / path, "Unexpected README symlink")
        text = path.read_text(encoding="utf-8")
        for prefix in ("**", "@ruvodev/cli@", "@ruvodev/cli/v/", "@ruvodev/source/v/"):
            pattern = re.escape(prefix + current) + r"(?![0-9.])"
            text, count = re.subn(pattern, prefix + release, text)
            require(count == 1, f"Unexpected version reference in {path}")
        replacements[path] = text
    return replacements


def snapshot(current, release, cli, source, scanner):
    print(f"Checking v{release}", flush=True)
    with tempfile.TemporaryDirectory(dir=".") as directory:
        stage = Path(directory)
        for name, metadata in [("cli", cli), ("source", source)]:
            for path, data in package(name, release, metadata).items():
                dest = stage / name / path
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(data)
                dest.chmod(0o755 if path == "bin/ruvo.mjs" else 0o644)
        subprocess.run([scanner, "dir", "--redact=100", "--ignore-gitleaks-allow",
                        "--no-banner", str(stage.resolve())], check=True, cwd=stage)
        if current == release:
            for name in ("cli", "source"):
                expected = {p.relative_to(stage) for p in (stage / name).rglob("*") if p.is_file()}
                actual = {p for p in Path(name).rglob("*") if p.is_file()}
                require(actual == expected and all(p.read_bytes() == (stage / p).read_bytes()
                        for p in actual), "Mirror differs from npm")
            return
        updates = readme_updates(current, release)
        for path, text in updates.items():
            path.write_text(text, encoding="utf-8")
        for name in ("cli", "source"):
            shutil.rmtree(name)
            (stage / name).rename(name)
    git("add", "-f", "--", "cli", "source", *updates)
    git("commit", "-qm", f"Sync npm v{release}")
    git("tag", f"v{release}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--scanner", type=Path)
    args = parser.parse_args()
    current = json.loads(Path("cli/package.json").read_bytes())["version"]
    cli = json.loads(fetch(REGISTRY + "cli", 8 * MIB))
    releases = pending(current, cli)
    if args.check:
        print("yes" if releases else "no")
        return
    require(args.scanner and not git("status", "--porcelain"), "Expected clean checkout and scanner")
    source = json.loads(fetch(REGISTRY + "source", 8 * MIB))
    for release in releases or [current]:
        snapshot(current, release, cli, source, args.scanner.resolve())
        current = release
    print(f"Verified through v{current}", flush=True)


if __name__ == "__main__":
    main()
