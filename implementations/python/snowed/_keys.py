"""
Object key normalization (spec §6.1).

Keys are compared in Unicode Normalization Form C. Encoders normalize before
writing; decoders normalize before exposing or matching a key. Two keys in one
object that differ as written but are equal after NFC are a collision and an
error. Pure-ASCII keys are already NFC, so they skip normalization.
"""
from __future__ import annotations

import unicodedata


def nfc_key(key: str) -> str:
    """Return *key* in NFC, skipping the normalizer for pure-ASCII keys."""
    if key.isascii():
        return key
    return unicodedata.normalize("NFC", key)
