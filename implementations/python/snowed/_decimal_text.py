"""
Decimal text handling shared by the encoder and decoder (spec §5.9).
"""
from __future__ import annotations

import re

# Plain decimal syntax (spec §5.9): optional '-', digits, optional '.' + digits.
PLAIN_DECIMAL = re.compile(r"-?[0-9]+(?:\.[0-9]+)?")


def canonical_decimal_text(text: str) -> str | None:
    """Return the canonical form of plain-notation decimal *text*.

    Returns ``None`` if *text* isn't plain decimal notation. Works on the
    digits directly, so it is exact for any number of digits.
    """
    if not PLAIN_DECIMAL.fullmatch(text):
        return None
    negative = text.startswith("-")
    if negative:
        text = text[1:]
    int_part, _, frac_part = text.partition(".")
    int_part = int_part.lstrip("0") or "0"
    frac_part = frac_part.rstrip("0")
    result = f"{int_part}.{frac_part}" if frac_part else int_part
    if result == "0":
        return "0"  # covers negative zero
    return "-" + result if negative else result
