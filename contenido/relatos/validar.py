#!/usr/bin/env python3
"""Valida el paquete de relatos de contenido/relatos.

No toca el juego ni necesita dependencias: solo lee los JSON del paquete y
comprueba estructura, placeholders, duplicados, cifras crudas y largos.

    python contenido/relatos/validar.py
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
FILES = ("eventos.json", "contexto.json", "extendido.json")

PLACEHOLDER_RE = re.compile(r"\{([a-z_]+)\}")
DIGIT_RE = re.compile(r"[0-9]")
DOUBLE_SPACE_RE = re.compile(r"  +")
REPLACEMENT_RE = re.compile("\ufffd")

MIN_LEN = 18
MAX_LEN = 190

# Placeholders que el integrador sabe completar (ver README.md).
ALLOWED_PLACEHOLDERS = {
    "home",
    "away",
    "name",
    "rival",
    "score",
    "pct",
    "completed",
    "attempts",
    "fouls",
    "cards",
    "home_fouls",
    "away_fouls",
    "minute",
    "shots",
    "round",
    "round_prefix",
    "table_clause",
    "form",
    "streak_clause",
    "team",
    "player",
    "scorer",
    "player_in",
    "player_out",
}


def groups_of(data: dict, filename: str):
    if "claves" in data:
        yield from data["claves"].items()
    elif "categorias" in data:
        yield from data["categorias"].items()
    elif "grupos" in data:
        yield from data["grupos"].items()
    else:
        raise SystemExit(f"{filename}: no encuentro claves/categorias/grupos")


def main() -> int:
    errors: list[str] = []
    seen: dict[str, tuple[str, str]] = {}
    total = 0

    for filename in FILES:
        path = HERE / filename
        try:
            data = json.loads(path.read_text(encoding="utf-8"))
        except Exception as exc:  # noqa: BLE001
            errors.append(f"{filename}: JSON invalido: {exc}")
            continue

        for group_name, group in groups_of(data, filename):
            variants = group.get("variantes")
            required = group.get("requiere")
            if not isinstance(variants, list) or not variants:
                errors.append(f"{filename}:{group_name}: falta la lista variantes")
                continue
            if not isinstance(required, list):
                errors.append(f"{filename}:{group_name}: falta la lista requiere")
                continue
            unknown_required = set(required) - ALLOWED_PLACEHOLDERS
            if unknown_required:
                errors.append(
                    f"{filename}:{group_name}: requiere placeholders desconocidos: "
                    f"{sorted(unknown_required)}"
                )
            total += len(variants)

            if len(set(variants)) != len(variants):
                errors.append(f"{filename}:{group_name}: hay variantes repetidas dentro del grupo")

            for index, text in enumerate(variants, start=1):
                where = f"{filename}:{group_name}[{index}]"
                if not isinstance(text, str) or not text.strip():
                    errors.append(f"{where}: texto vacio")
                    continue
                if text != text.strip():
                    errors.append(f"{where}: espacios al principio o al final")
                if DOUBLE_SPACE_RE.search(text):
                    errors.append(f"{where}: doble espacio")
                if DIGIT_RE.search(text):
                    errors.append(f"{where}: usa cifras crudas: {text!r}")
                if REPLACEMENT_RE.search(text):
                    errors.append(f"{where}: contiene caracter de reemplazo (encoding roto)")
                if not MIN_LEN <= len(text) <= MAX_LEN:
                    errors.append(f"{where}: largo {len(text)} fuera de [{MIN_LEN}, {MAX_LEN}]")
                if text.count("¡") != text.count("!"):
                    errors.append(f"{where}: signos de exclamacion desbalanceados")
                if text.count("¿") != text.count("?"):
                    errors.append(f"{where}: signos de interrogacion desbalanceados")

                used = set(PLACEHOLDER_RE.findall(text))
                unknown = used - ALLOWED_PLACEHOLDERS
                if unknown:
                    errors.append(f"{where}: placeholders desconocidos: {sorted(unknown)}")
                missing = used - set(required)
                if missing:
                    errors.append(
                        f"{where}: usa placeholders no declarados en requiere: {sorted(missing)}"
                    )

                # Duplicados globales (comparacion exacta).
                key = text.strip()
                if key in seen:
                    other_file, other_group = seen[key]
                    errors.append(
                        f"{where}: duplicado exacto de {other_file}:{other_group}"
                    )
                else:
                    seen[key] = (filename, group_name)

    if errors:
        print(f"FALLARON {len(errors)} controles:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1

    print(f"OK: {total} lineas en {len(FILES)} archivos, sin duplicados ni cifras crudas.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
