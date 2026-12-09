# PyInstaller spec for the bundled utility (see build.ps1).
# Keeps the exe small: PyMuPDF ships layout models and dev libraries we never use.
import os

HERE = os.path.dirname(os.path.abspath(SPEC))
DROP_PATHS = ("pymupdf\layout", "pymupdf/layout", "mupdf-devel", "_avif", "pymupdf4llm")
DROP_MODULES = [
    "tkinter", "unittest", "pydoc", "numpy", "onnxruntime", "pymupdf_layout", "pymupdf4llm",
    "networkx", "yaml", "psutil", "pandas", "fontTools", "cryptography", "Crypto", "cppyy",
    "mupdf_cppyy", "ssl", "_ssl", "http", "email", "ftplib", "multiprocessing",
]

a = Analysis(
    [os.path.join(HERE, "extract", "noolagam_extract.py")],
    excludes=DROP_MODULES,
    noarchive=False,
)
keep = lambda toc: [e for e in toc if not any(d in e[0] or d in (e[1] or "") for d in DROP_PATHS)]
a.binaries = keep(a.binaries)
a.datas = keep(a.datas)
pyz = PYZ(a.pure)
exe = EXE(
    pyz, a.scripts, a.binaries, a.datas, [],
    name="noolagam-utils",
    console=False,
    upx=False,
    strip=False,
)
