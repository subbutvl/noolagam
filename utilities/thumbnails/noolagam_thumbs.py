"""Noolagam cover thumbnails.

Reads a list of books, writes <fingerprint>.jpg into the covers folder and prints
JSON lines for progress. Never writes anything next to the book files.

Sources, best first:
  EPUB  - cover image named in the OPF, else the first large image
  PDF   - first page rendered (PyMuPDF)
  CBZ   - first image in the archive (natural order)
  CBR   - first image in the archive (needs rarfile + unrar/bsdtar on PATH)
  AZW3, audio - not yet (phase 1 follow-up: embedded cover / tags)
"""

from __future__ import annotations

import argparse
import io
import json
import os
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath
from typing import Iterable
from xml.etree import ElementTree as ET

from PIL import Image

TARGET_HEIGHT = 300
MAX_BYTES = 40 * 1024
IMAGE_EXT = (".jpg", ".jpeg", ".png", ".webp", ".gif", ".bmp")


def emit(**obj) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def natural_key(s: str):
    return [int(t) if t.isdigit() else t.lower() for t in re.split(r"(\d+)", s)]


def low_priority() -> None:
    """Run in the background at low priority, as the spec asks."""
    if os.name == "nt":
        import ctypes

        BELOW_NORMAL_PRIORITY_CLASS = 0x00004000
        ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS)
    else:
        try:
            os.nice(10)
        except OSError:
            pass


# ---------- sources ----------

def epub_cover(path: Path) -> bytes | None:
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        try:
            container = ET.fromstring(z.read("META-INF/container.xml"))
            rootfile = container.find(".//{*}rootfile").get("full-path")
            opf = ET.fromstring(z.read(rootfile))
            base = PurePosixPath(rootfile).parent
            manifest = {i.get("id"): i for i in opf.iter() if i.tag.endswith("item")}
            href = None
            # EPUB 3: properties="cover-image"
            for item in manifest.values():
                if "cover-image" in (item.get("properties") or ""):
                    href = item.get("href")
                    break
            # EPUB 2: <meta name="cover" content="id">
            if href is None:
                for meta in opf.iter():
                    if meta.tag.endswith("meta") and meta.get("name") == "cover":
                        item = manifest.get(meta.get("content"))
                        if item is not None:
                            href = item.get("href")
                        break
            if href:
                target = str(base / href) if str(base) != "." else href
                if target in names:
                    return z.read(target)
        except (KeyError, ET.ParseError, AttributeError):
            pass
        # Fallback: an image with "cover" in its name, else the largest image.
        images = [n for n in names if n.lower().endswith(IMAGE_EXT)]
        named = [n for n in images if "cover" in n.lower()]
        if named:
            return z.read(named[0])
        if images:
            biggest = max(images, key=lambda n: z.getinfo(n).file_size)
            return z.read(biggest)
    return None


def pdf_cover(path: Path) -> Image.Image | None:
    import pymupdf as fitz

    with fitz.open(path) as doc:
        if doc.needs_pass or doc.page_count == 0:
            return None
        page = doc[0]
        zoom = (TARGET_HEIGHT * 2) / max(page.rect.height, 1)
        pix = page.get_pixmap(matrix=fitz.Matrix(zoom, zoom), alpha=False)
        return Image.frombytes("RGB", (pix.width, pix.height), pix.samples)


def cbz_cover(path: Path) -> bytes | None:
    with zipfile.ZipFile(path) as z:
        images = sorted((n for n in z.namelist() if n.lower().endswith(IMAGE_EXT)), key=natural_key)
        return z.read(images[0]) if images else None


def cbr_cover(path: Path) -> bytes | None:
    import rarfile

    with rarfile.RarFile(path) as r:
        images = sorted((n for n in r.namelist() if n.lower().endswith(IMAGE_EXT)), key=natural_key)
        return r.read(images[0]) if images else None


# ---------- output ----------

def save_thumb(img: Image.Image, out: Path) -> int:
    img = img.convert("RGB")
    if img.height > TARGET_HEIGHT:
        w = max(1, round(img.width * TARGET_HEIGHT / img.height))
        img = img.resize((w, TARGET_HEIGHT), Image.LANCZOS)
    tmp = out.with_suffix(".tmp")
    for quality in (82, 74, 66, 58, 50):
        buf = io.BytesIO()
        img.save(buf, "JPEG", quality=quality, optimize=True, progressive=True)
        if buf.tell() <= MAX_BYTES or quality == 50:
            tmp.write_bytes(buf.getvalue())
            os.replace(tmp, out)  # atomic: the app never sees half a file
            return buf.tell()
    return 0


def make_one(book: dict, out_dir: Path, force: bool) -> dict:
    fp = book["fingerprint"]
    out = out_dir / f"{fp}.jpg"
    if out.exists() and not force:
        return {"event": "exists", "fingerprint": fp, "cover": out.name}
    path = Path(book["path"])
    fmt = (book.get("format") or path.suffix.lstrip(".")).lower()
    img: Image.Image | None = None
    if fmt == "pdf":
        img = pdf_cover(path)
    else:
        raw = {"epub": epub_cover, "cbz": cbz_cover, "cbr": cbr_cover}.get(fmt, lambda _p: None)(path)
        if raw:
            img = Image.open(io.BytesIO(raw))
    if img is None:
        return {"event": "skipped", "fingerprint": fp, "reason": "no image found"}
    size = save_thumb(img, out)
    return {"event": "done", "fingerprint": fp, "cover": out.name, "bytes": size}


def load_job(job: str | None) -> Iterable[dict]:
    text = Path(job).read_text(encoding="utf-8") if job and job != "-" else sys.stdin.read()
    return json.loads(text)


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="Make Noolagam cover thumbnails.")
    ap.add_argument("--job", help="JSON file with [{fingerprint, path, format}], or - for stdin")
    ap.add_argument("--out", required=True, help="covers folder")
    ap.add_argument("--force", action="store_true", help="remake covers that already exist")
    args = ap.parse_args(argv)

    low_priority()
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    made = skipped = failed = 0
    for book in load_job(args.job):
        try:
            result = make_one(book, out_dir, args.force)
        except Exception as e:  # one bad file must not stop the batch
            result = {"event": "failed", "fingerprint": book.get("fingerprint"), "reason": str(e)}
        emit(**result)
        made += result["event"] == "done"
        skipped += result["event"] in ("skipped", "exists")
        failed += result["event"] == "failed"
    emit(event="finished", made=made, skipped=skipped, failed=failed)
    return 0


if __name__ == "__main__":
    sys.exit(main())
