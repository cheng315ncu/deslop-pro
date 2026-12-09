import contextlib
import json
import logging
from pathlib import Path


def save_snapshot(path: Path, body: str) -> None:
    # expect: swallowed-error
    with contextlib.suppress(Exception):
        path.write_text(body)


def log_snapshot(path: Path, body: str) -> None:
    try:
        path.write_text(body)
    # expect: swallowed-error
    except OSError as error:
        logging.warning("snapshot failed: %s", error)


def load_snapshots(paths: list[Path]) -> list[str]:
    bodies = []
    for path in paths:
        try:
            bodies.append(path.read_text())
        # expect: swallowed-error
        except Exception:
            continue
    return bodies


def store_snapshot(path: Path, body: str) -> None:
    try:
        path.write_text(body)
    # clean: swallowed-error
    except OSError as cause:
        raise RuntimeError(f"snapshot {path}") from cause


def snapshot_owners(path: Path) -> dict[str, int]:
    try:
        return json.loads(path.read_text())
    # expect: silent-fallback
    except Exception:
        return {}


def snapshot_size(path: Path) -> int:
    try:
        return path.stat().st_size
    # expect: silent-fallback
    except (OSError, ValueError):
        return 0


def snapshot_title(path: Path) -> str:
    try:
        return path.read_text().strip()
    # expect: silent-fallback
    except BaseException:
        return ""


# clean: silent-fallback
def shelf_stock(stock: dict[str, int], sku: str) -> int:
    return stock.get(sku, 0)


def snapshot_exists(path: Path) -> bool:
    try:
        path.stat()
    # clean: swallowed-error
    # clean: silent-fallback
    except FileNotFoundError:
        return False
    return True
