# Noolagam utilities

Small command-line programs the app starts only when needed, then they exit.
They read a job from a JSON file (or stdin) and print one JSON object per line
on stdout, so the app can show progress. Each can also be run by hand.

| Utility | What it does | Phase |
| --- | --- | --- |
| `extract/noolagam_extract.py` | Covers (about 300 px tall, JPEG, under 40 KB, named by fingerprint), PDF title/author/pages and text check | 1 |

## Set up for development

```powershell
cd utilities
py -m venv .venv
.venv\Scripts\pip install -r requirements.txt
```

## Run by hand

```powershell
.venv\Scripts\python extract\noolagam_extract.py --job job.json --out "$env:APPDATA\app.noolagam.desktop\covers"
```

`job.json` is a list of books:

```json
[{ "fileId": 12, "fingerprint": "9f2c41d07a1be3c8", "path": "E:\\Books\\Moby-Dick.pdf", "format": "pdf" }]
```

Output, one line per book, then a summary:

```json
{"event": "item", "fileId": 12, "cover": "9f2c41d07a1be3c8.jpg", "pdf": {"title": "Moby-Dick", "author": "Herman Melville", "pages": 640, "text": "other"}}
{"event": "finished", "covers": 1, "noCover": 0, "failed": 0}
```

## Ship

The app ships the utility as one bundled exe, so Subbu doesn't need Python:

```powershell
npm run utils:build
```

This runs `build.ps1`, which uses `noolagam-utils.spec` to leave out the parts of
PyMuPDF we never use (layout models, dev libraries), keeping the exe near 30 MB,
and copies it to `src-tauri\binaries\` for Tauri to bundle.
