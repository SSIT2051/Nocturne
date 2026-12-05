#!/usr/bin/env python3
"""Sample a public Nocturne testnet and fail if it stalls or loses finality."""
import argparse
import csv
import json
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path


def get_json(url: str, path: str, timeout: float) -> dict:
    request = urllib.request.Request(
        url.rstrip("/") + path,
        headers={"User-Agent": "nocturne-soak/1"},
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return json.loads(response.read())


def get_text(url: str, path: str, timeout: float) -> str:
    request = urllib.request.Request(
        url.rstrip("/") + path,
        headers={"User-Agent": "nocturne-soak/1"},
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return response.read().decode("utf-8", "replace")


def metric(text: str, name: str) -> float | None:
    for line in text.splitlines():
        if line.startswith(name + " "):
            try:
                return float(line.split(None, 1)[1])
            except ValueError:
                return None
    return None


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--url", action="append", required=True)
    parser.add_argument("--minutes", type=float, default=30)
    parser.add_argument("--interval", type=float, default=15)
    parser.add_argument("--timeout", type=float, default=8)
    parser.add_argument("--out", default="/tmp/nocturne-soak")
    args = parser.parse_args()

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    csv_path = out / "samples.csv"
    json_path = out / "summary.json"
    deadline = time.time() + args.minutes * 60
    rows: list[dict] = []

    with csv_path.open("w", newline="") as handle:
        writer = csv.DictWriter(
            handle,
            fieldnames=[
                "timestamp",
                "url",
                "ok",
                "height",
                "finalized_height",
                "finality_lag",
                "finality_ahead",
                "validators",
                "peers",
                "uptime_seconds",
                "error",
            ],
        )
        writer.writeheader()
        while time.time() < deadline:
            started = time.time()
            stamp = datetime.now(timezone.utc).isoformat(timespec="seconds")
            for url in args.url:
                row = {
                    "timestamp": stamp,
                    "url": url,
                    "ok": False,
                    "height": "",
                    "finalized_height": "",
                    "finality_lag": "",
                    "finality_ahead": "",
                    "validators": "",
                    "peers": "",
                    "uptime_seconds": "",
                    "error": "",
                }
                try:
                    status = get_json(url, "/v1/status", args.timeout)
                    metrics = get_text(url, "/v1/metrics", args.timeout)
                    height = int(status["height"])
                    finalized = int(status["finalized_height"])
                    row.update(
                        ok=True,
                        height=height,
                        finalized_height=finalized,
                        finality_lag=height - finalized,
                        finality_ahead=max(0, finalized - height),
                        validators=int(status["validators"]),
                        peers=int(status["peers"]),
                        uptime_seconds=int(metric(metrics, "nocturne_uptime_seconds") or 0),
                    )
                except (urllib.error.URLError, TimeoutError, KeyError, ValueError, OSError) as exc:
                    row["error"] = f"{type(exc).__name__}: {exc}"
                writer.writerow(row)
                handle.flush()
                rows.append(row)
                print(
                    f"{stamp} {url} ok={row['ok']} height={row['height']} "
                    f"final={row['finalized_height']} lag={row['finality_lag']} "
                    f"validators={row['validators']} peers={row['peers']} {row['error']}",
                    flush=True,
                )
            remaining = args.interval - (time.time() - started)
            if remaining > 0:
                time.sleep(remaining)

    summary: dict = {"minutes": args.minutes, "interval": args.interval, "urls": {}}
    failures = 0
    for url in args.url:
        samples = [row for row in rows if row["url"] == url]
        good = [row for row in samples if row["ok"]]
        heights = [int(row["height"]) for row in good]
        lags = [max(0, int(row["finality_lag"])) for row in good]
        ahead = [int(row["finality_ahead"]) for row in good]
        validators = [int(row["validators"]) for row in good]
        peers = [int(row["peers"]) for row in good]
        entry = {
            "samples": len(samples),
            "successes": len(good),
            "failures": len(samples) - len(good),
            "success_rate": round(len(good) / max(1, len(samples)), 4),
            "first_height": heights[0] if heights else None,
            "last_height": heights[-1] if heights else None,
            "blocks_advanced": (heights[-1] - heights[0]) if len(heights) > 1 else 0,
            "max_finality_lag": max(lags) if lags else None,
            "max_finality_ahead": max(ahead) if ahead else None,
            "min_validators": min(validators) if validators else None,
            "min_peers": min(peers) if peers else None,
            "max_peers": max(peers) if peers else None,
        }
        ok = (
            entry["successes"] >= 2
            and entry["blocks_advanced"] > 0
            and entry["success_rate"] >= 0.95
            and (entry["max_finality_lag"] or 0) <= 3
            and (entry["max_finality_ahead"] or 0) <= 1
            and (entry["min_validators"] or 0) >= 3
            and (entry["min_peers"] or 0) >= 2
        )
        entry["ok"] = ok
        if not ok:
            failures += 1
        summary["urls"][url] = entry

    summary["ok"] = failures == 0
    json_path.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    print(f"wrote {csv_path} and {json_path}")
    return 0 if summary["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
