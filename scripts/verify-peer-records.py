#!/usr/bin/env python3
"""Verify the signed peer records served by one or more live nodes."""
import argparse
import base64
import json
import struct
import sys
import urllib.request

from blake3 import blake3
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

DOMAIN = b"nocturne/peer-record/v1"


def get(url: str) -> dict:
    with urllib.request.urlopen(url, timeout=10) as response:
        return json.load(response)


def hd(domain: str, data: bytes) -> bytes:
    h = blake3()
    h.update(struct.pack("<Q", len(domain)))
    h.update(domain.encode())
    h.update(struct.pack("<Q", len(data)))
    h.update(data)
    return h.digest()


def address(pk: bytes) -> str:
    payload = hd("nocturne/address", pk)[:20]
    checksum = hd("nocturne/address-checksum", payload)[:4]
    return "noct1" + base64.b32encode(payload + checksum).decode().lower().rstrip("=")


def verify(base: str) -> int:
    body = get(base.rstrip("/") + "/v1/peers")
    records = body.get("records", [])
    if not records:
        raise AssertionError(f"{base} returned no signed records")
    seen = set()
    for record in records:
        pk = bytes.fromhex(record["public_key"])
        url, seq = record["url"], record["sequence"]
        message = (
            DOMAIN
            + struct.pack(">I", len(url))
            + url.encode()
            + pk
            + struct.pack(">Q", seq)
        )
        Ed25519PublicKey.from_public_bytes(pk).verify(
            bytes.fromhex(record["signature"]), message
        )
        if address(pk) != record["address"]:
            raise AssertionError(f"{url}: address does not match public key")
        if url in seen:
            raise AssertionError(f"{url}: duplicate record")
        seen.add(url)
    if body.get("advertise") and body["advertise"] not in seen:
        raise AssertionError(f"{base}: own advertise URL is not in its records")
    print(f"{base}: verified {len(records)} signed peer records")
    return len(records)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("url", nargs="+")
    args = parser.parse_args()
    for url in args.url:
        verify(url)
    return 0


if __name__ == "__main__":
    sys.exit(main())
