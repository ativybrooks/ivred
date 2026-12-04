"""Download public document-image datasets into test-data/ (git-ignored).

Never commit downloaded data: these datasets have their own licences
(research use) and are not redistributed with IVRed.

  FUNSD  - 199 scanned forms (Jaume et al., 2019)
           https://guillaumejaume.github.io/FUNSD/
  SROIE  - ~1000 scanned receipts (ICDAR 2019 SROIE), via a public mirror
           https://github.com/zzzDavid/ICDAR-2019-SROIE

The images are copied flat into test-data/datasets/<name>/images so they
can be fed straight to the batch harness:

  cargo run --release --features harness -- --batch test-data/datasets/funsd/images test-data/funsd-out

These datasets have no ground truth for IVRed's categories; they measure
false positives, unread-area flagging and speed on real scans.

Usage:  python tools/fetch_datasets.py [funsd] [sroie]   (default: both)
"""

import hashlib
import shutil
import sys
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "test-data" / "datasets"
DATASETS = {
    "funsd": "https://guillaumejaume.github.io/FUNSD/dataset.zip",
    "sroie": "https://github.com/zzzDavid/ICDAR-2019-SROIE/archive/refs/heads/master.zip",
}
IMAGE_EXT = {".png", ".jpg", ".jpeg"}


def download(url: str, dest: Path):
    print(f"downloading {url}")
    req = urllib.request.Request(url, headers={"User-Agent": "dataset-fetch"})
    h = hashlib.sha256()
    with urllib.request.urlopen(req) as r, open(dest, "wb") as f:
        while chunk := r.read(1 << 20):
            f.write(chunk)
            h.update(chunk)
    print(f"  {dest.stat().st_size / 1e6:.1f} MB, sha256 {h.hexdigest()}")


def fetch(name: str):
    target = ROOT / name
    images = target / "images"
    if images.exists() and any(images.iterdir()):
        print(f"{name}: already present in {images}")
        return
    target.mkdir(parents=True, exist_ok=True)
    archive = target / "download.zip"
    download(DATASETS[name], archive)
    with zipfile.ZipFile(archive) as z:
        for member in z.namelist():
            # Refuse paths that would escape the target folder.
            if member.startswith("/") or ".." in Path(member).parts:
                raise SystemExit(f"unsafe path in archive: {member}")
        z.extractall(target / "raw")
    archive.unlink()
    images.mkdir(exist_ok=True)
    count = 0
    for p in sorted((target / "raw").rglob("*")):
        if p.suffix.lower() in IMAGE_EXT and p.is_file() and not p.name.startswith("."):
            dest = images / f"{p.parent.name}_{p.name}"
            if not dest.exists():
                shutil.copyfile(p, dest)
                count += 1
    print(f"{name}: {count} images in {images}")


def main():
    names = [a.lower() for a in sys.argv[1:]] or list(DATASETS)
    for n in names:
        if n not in DATASETS:
            sys.exit(f"unknown dataset {n!r}; choose from {', '.join(DATASETS)}")
        fetch(n)


if __name__ == "__main__":
    main()
