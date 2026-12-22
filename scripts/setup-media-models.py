#!/usr/bin/env python3
"""Fetch or verify registered Ubuntu media weights. Voice builds require a local Qwen 9B file."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


def verify(path, expected):
    with path.open("rb") as file:
        if hashlib.file_digest(file, "sha256").hexdigest() != expected:
            raise SystemExit(f"SHA-256 mismatch: {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="extracted package or build profile directory")
    parser.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    config = json.loads((args.root / "runner/configs/text.json").read_text())
    dest = args.root / "models"
    dest.mkdir(exist_ok=True)
    voice = config.get("text", {}).get("id") == "q9" and "speech" in config
    if voice:
        verify(dest / "Qwen3.5-9B-Q5_K_M.gguf", config["text"]["sha256"])
    for role, repo, name, remote in [
        ("speech", "handy-computer/whisper-tiny-gguf", "whisper-tiny-Q8_0.gguf", "whisper-tiny-Q8_0.gguf"),
        ("text", "unsloth/Qwen3.5-0.8B-GGUF", "Qwen3.5-0.8B-Q4_K_M.gguf", "Qwen3.5-0.8B-Q4_K_M.gguf"),
        ("vision", "unsloth/Qwen3.5-0.8B-GGUF", "mmproj-Qwen3.5-0.8B-F16.gguf", "mmproj-F16.gguf"),
    ]:
        if voice and role != "speech":
            continue
        entry = config.get(role, {})
        revision = entry.get("revision", "")
        if entry.get("path") != "../../models/" + name or not re.fullmatch("[a-f0-9]{40}", revision):
            raise SystemExit("Expected the bundled --media configuration")
        path = dest / name
        if not args.verify_only and not path.exists():
            url = f"https://huggingface.co/{repo}/resolve/{revision}/{remote}"
            with tempfile.TemporaryDirectory(dir=dest) as tmp:
                partial = Path(tmp) / name
                subprocess.run(["curl", "--proto", "=https", "-fSL", "--retry", "3",
                                "-o", str(partial), url], check=True)
                verify(partial, entry["sha256"])
                os.link(partial, path)
        else:
            verify(path, entry["sha256"])
        print(f"Verified {name}")


if __name__ == "__main__":
    main()
