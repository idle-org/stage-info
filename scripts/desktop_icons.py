"""Stage Info application artwork location (no third-party Python dependencies)."""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APPS = {
    "stage-info": ("Stage Info", "assets", "stage-info"),
}
ARTWORK = {name: folder for name, (_, folder, _) in APPS.items()}
