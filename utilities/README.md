# Noolagam utilities

Small command-line programs the app starts only when needed, then they exit.
They read a job from a JSON file (or stdin) and print one JSON object per line
on stdout, so the app can show progress. Each can also be run by hand.

| Utility | What it does | Phase |
| --- | --- | --- |
| `thumbnails/noolagam_thumbs.py` | Makes cover thumbnails (about 300 px tall, JPEG, under 40 KB) named by file fingerprint | 1 |

## Set up for development

```powershell
cd utilities
py -m venv .venv
.venv\Scripts\pip install -r requirements.txt
```

## Run by hand

```powershell
.venv\Scripts\python thumbnails\noolagam_thumbs.py --job job.json --out "$env:APPDATA\app.noolagam.desktop\covers"
```

`job.json` is a list of books:

```json
[{ "fingerprint": "9f2c41d07a1be3c8", "path": "E:\\Books\\Kalki - Ponniyin Selvan.epub", "format": "epub" }]
```

Output, one line per book, then a summary:

```json
{"event": "done", "fingerprint": "9f2c41d07a1be3c8", "cover": "9f2c41d07a1be3c8.jpg", "bytes": 21844}
{"event": "skipped", "fingerprint": "...", "reason": "no image found"}
{"event": "finished", "made": 1, "skipped": 0, "failed": 0}
```

## Ship

The app ships each utility as one bundled `.exe`, so Subbu doesn't need Python:

```powershell
.venv\Scripts\pip install pyinstaller
.venv\Scripts\pyinstaller --onefile --name noolagam-thumbs thumbnails\noolagam_thumbs.py
```

Wiring the bundled exe into the Tauri app as a sidecar comes with the thumbnail step of phase 1.
