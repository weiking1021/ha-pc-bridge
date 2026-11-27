"""Encrypted 4-digit PIN pairing client for PC Bridge."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
import os
from typing import Any

import aiohttp
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import x25519
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF


class PairingError(Exception):
    """Base error during PIN pairing."""

    def __init__(self, reason: str, message: str = "") -> None:
        super().__init__(message or reason)
        self.reason = reason


def _b64e(data: bytes) -> str:
    return base64.b64encode(data).decode("ascii")


def _b64d(text: str) -> bytes:
    return base64.b64decode(text.encode("ascii"))


def derive_pair_key(shared_secret: bytes, pin: str) -> bytes:
    """Derive 32-byte AES-256-GCM / HMAC key from X25519 shared secret and 4-digit PIN."""
    hkdf = HKDF(
        algorithm=hashes.SHA256(),
        length=32,
        salt=pin.encode("utf-8"),
        info=b"ha-pc-bridge-pair-v1",
    )
    return hkdf.derive(shared_secret)


async def perform_pin_pairing(
    session: aiohttp.ClientSession,
    host: str,
    port: int,
    pin: str,
    ha_uuid: str,
    ha_name: str,
    ws_url: str,
    device_token: str,
) -> None:
    """Execute X25519 + HMAC + AES-256-GCM 4-digit PIN pairing with a PC."""
    ha_sk = x25519.X25519PrivateKey.generate()
    ha_pk_bytes = ha_sk.public_key().public_bytes(
        encoding=serialization.Encoding.Raw,
        format=serialization.PublicFormat.Raw,
    )

    base_url = f"http://{host}:{port}"
    try:
        async with session.post(
            f"{base_url}/pair/init",
            json={
                "ha_pk": _b64e(ha_pk_bytes),
                "ha_uuid": ha_uuid,
                "ha_name": ha_name,
                "ws_url": ws_url,
            },
            timeout=aiohttp.ClientTimeout(total=10),
        ) as resp:
            if resp.status == 403:
                raise PairingError("not_pairing")
            if resp.status == 429:
                raise PairingError("too_many_attempts")
            if resp.status != 200:
                raise PairingError("cannot_connect", f"HTTP {resp.status}")
            init_data: dict[str, Any] = await resp.json()
    except aiohttp.ClientError as exc:
        raise PairingError("cannot_connect", str(exc)) from exc

    try:
        pc_pk = x25519.X25519PublicKey.from_public_bytes(_b64d(init_data["pc_pk"]))
        challenge = _b64d(init_data["challenge"])
        pc_proof = _b64d(init_data["proof"])
    except (KeyError, ValueError) as exc:
        raise PairingError("invalid_response", str(exc)) from exc

    shared_secret = ha_sk.exchange(pc_pk)
    pair_key = derive_pair_key(shared_secret, pin)
    expected_proof = hmac.new(pair_key, challenge, hashlib.sha256).digest()

    if not hmac.compare_digest(pc_proof, expected_proof):
        # Notify PC of failed attempt so its rate limiter counts it
        try:
            async with session.post(
                f"{base_url}/pair/complete",
                json={"nonce": _b64e(os.urandom(12)), "ciphertext": _b64e(b"invalid")},
                timeout=aiohttp.ClientTimeout(total=5),
            ) as _:
                pass
        except aiohttp.ClientError:
            pass
        raise PairingError("invalid_pin")

    payload = json.dumps(
        {
            "device_token": device_token,
            "ha_uuid": ha_uuid,
            "ha_name": ha_name,
            "ws_url": ws_url,
        }
    ).encode("utf-8")
    nonce = os.urandom(12)
    ciphertext = AESGCM(pair_key).encrypt(nonce, payload, None)

    try:
        async with session.post(
            f"{base_url}/pair/complete",
            json={
                "nonce": _b64e(nonce),
                "ciphertext": _b64e(ciphertext),
            },
            timeout=aiohttp.ClientTimeout(total=10),
        ) as resp:
            if resp.status == 429:
                raise PairingError("too_many_attempts")
            if resp.status != 200:
                raise PairingError("invalid_pin")
    except aiohttp.ClientError as exc:
        raise PairingError("cannot_connect", str(exc)) from exc
