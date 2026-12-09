"""Run with: python -m pytest utilities/thumbnails  (or python utilities/thumbnails/test_thumbs.py)"""

import io
import json
import sys
import tempfile
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import noolagam_thumbs as t  # noqa: E402
from PIL import Image  # noqa: E402


def _png(w=600, h=900, colour=(14, 107, 103)) -> bytes:
    buf = io.BytesIO()
    Image.new("RGB", (w, h), colour).save(buf, "PNG")
    return buf.getvalue()


def test_cbz_and_epub():
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        cbz = d / "comic.cbz"
        with zipfile.ZipFile(cbz, "w") as z:
            z.writestr("page10.png", _png(colour=(0, 0, 0)))
            z.writestr("page2.png", _png())
        epub = d / "book.epub"
        with zipfile.ZipFile(epub, "w") as z:
            z.writestr("META-INF/container.xml",
                       '<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>')
            z.writestr("OEBPS/content.opf",
                       '<package><metadata><meta name="cover" content="c"/></metadata>'
                       '<manifest><item id="c" href="img/front.png"/></manifest></package>')
            z.writestr("OEBPS/img/front.png", _png())
        job = d / "job.json"
        job.write_text(json.dumps([
            {"fingerprint": "aaa", "path": str(cbz), "format": "cbz"},
            {"fingerprint": "bbb", "path": str(epub), "format": "epub"},
            {"fingerprint": "ccc", "path": str(d / "missing.pdf"), "format": "pdf"},
        ]))
        out = d / "covers"
        assert t.main(["--job", str(job), "--out", str(out)]) == 0
        for fp in ("aaa", "bbb"):
            p = out / f"{fp}.jpg"
            assert p.exists() and p.stat().st_size <= t.MAX_BYTES
            assert Image.open(p).height == t.TARGET_HEIGHT
        # Natural order: page2 comes before page10, so the cover is not black.
        assert Image.open(out / "aaa.jpg").getpixel((10, 10))[1] > 50
        assert not (out / "ccc.jpg").exists()


if __name__ == "__main__":
    test_cbz_and_epub()
    print("ok")
