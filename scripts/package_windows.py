"""Append the self-contained, offline Emma payload to Team Link's Windows exe."""
import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tarfile

ROOT = Path(__file__).resolve().parent.parent
RUNTIME = ROOT / "scripts" / "kokoro"
VCRUNTIME = ("msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll")


def packaged_files(node: Path, matchup_cues: list[str]):
    yield node, "node.exe"
    yield node.with_name("LICENSE"), "licenses/Node.js.txt"
    for name in VCRUNTIME:
        yield Path(os.environ["SystemRoot"]) / "System32" / name, name
    yield RUNTIME / "speak.mjs", "speak.mjs"
    for name in ("config.json", "tokenizer_config.json", "tokenizer.json", "onnx/model_quantized.onnx"):
        yield RUNTIME / "model" / name, "model/" + name
    for file in sorted((RUNTIME / "node_modules").rglob("*")):
        if not file.is_file() or file.is_symlink():
            continue
        name = file.relative_to(RUNTIME).as_posix()
        if name.startswith("node_modules/.bin/") or file.suffix == ".map":
            continue
        prefix = "node_modules/onnxruntime-node/bin/napi-v3/"
        if name.startswith(prefix) and not name.startswith(prefix + "win32/x64/"):
            continue
        if name.startswith("node_modules/kokoro-js/voices/") and file.name != "bf_emma.bin":
            continue
        if file.suffix == ".wasm" and "/phonemizer/" not in name:
            continue
        yield file, name

    # Ship only generated application phrases. Keep machine-specific cache data out.
    source = (ROOT / "crates" / "agent" / "src" / "comeback.rs").read_text(encoding="utf-8")
    phrases = set(re.findall(r'"([^"\n]+)"', source)) | {
        "Teammate", "Faceless Void", "Lina", "needs help.",
        *(f"needs help, {area}." for area in ("top", "mid", "bottom", "base", "enemy base")),
    }
    for phrase in sorted(phrases.union(matchup_cues)):
        name = hashlib.sha256(f"emma-q8-1.12-v1:{phrase}".encode()).hexdigest() + ".pcm"
        file = RUNTIME / "cache" / name
        if file.is_file():
            yield file, "cache/" + name


class DigestWriter:
    def __init__(self, output):
        self.output = output
        self.digest = hashlib.sha256()
        self.size = 0

    def write(self, data):
        self.digest.update(data)
        self.size += len(data)
        return self.output.write(data)

    def flush(self):
        self.output.flush()


def add(archive, name, file, size):
    entry = tarfile.TarInfo(name)
    entry.size = size
    archive.addfile(entry, file)


def package(source: Path, destination: Path, node: Path):
    # Ask the release binary for its exact utterances so the practice and live
    # coaches have the matching Emma audio even on their first offline run.
    matchup_cues = json.loads(subprocess.check_output(
        [str(source.resolve()), "--list-matchup-cues"], timeout=30, encoding="utf-8"))
    if not isinstance(matchup_cues, list) or not matchup_cues or not all(
        isinstance(line, str) and 0 < len(line) <= 180 for line in matchup_cues
    ):
        raise ValueError("Invalid matchup voice lines from the release binary")
    subprocess.run([str(node), str(RUNTIME / "speak.mjs"), "--prepare", *matchup_cues],
                   check=True, timeout=600)
    destination.parent.mkdir(parents=True, exist_ok=True)
    partial = destination.with_suffix(".partial")
    try:
        with source.open("rb") as exe, partial.open("wb") as out:
            shutil.copyfileobj(exe, out)
            writer = DigestWriter(out)
            with gzip.GzipFile(fileobj=writer, mode="wb", compresslevel=5, mtime=0) as compressed:
                with tarfile.open(fileobj=compressed, mode="w|") as archive:
                    for path, name in packaged_files(node, matchup_cues):
                        with path.open("rb") as file:
                            add(archive, name, file, path.stat().st_size)
                    notice = (
                        "Kokoro-82M-v1.0-ONNX with bf_emma, Apache 2.0. "
                        "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX\n"
                        "See node_modules/kokoro-js/LICENSE and the included dependency notices.\n"
                    ).encode()
                    add(archive, "licenses/Kokoro.txt", io.BytesIO(notice), len(notice))
                    add(archive, ".bundle-complete", io.BytesIO(b""), 0)
            out.write(struct.pack("<Q32s16s", writer.size, writer.digest.digest(), b"TEAM-LINK-VOICE1"))
        partial.replace(destination)
    finally:
        partial.unlink(missing_ok=True)
    print(f"Packaged {destination} ({destination.stat().st_size:,} bytes)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("node", type=Path)
    inputs = parser.parse_args()
    package(inputs.source, inputs.destination, inputs.node)
