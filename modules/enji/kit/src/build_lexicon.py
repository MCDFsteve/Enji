#!/usr/bin/env python3
"""
Build the compact embedded Japanese kanji lexicon (`jp_lexicon.zip`) for Enji
lyrics furigana alignment from SudachiDict raw CSV archives.

Data source & license:
  Works Applications Co., Ltd. — SudachiDict (`small_lex.zip` + `core_lex.zip`,
  release 20261015, derived from UniDic / SudachiDict).
  Licensed under the Apache License, Version 2.0:
  https://github.com/WorksApplications/SudachiDict

Output format (`lex.tsv` inside `jp_lexicon.zip`, DEFLATE level 9):
  UTF-8 lines sorted in UTF-8 lexicographic order (matching Rust `str::cmp`).
  Each line is either:
    <surface>\t<standalone_readings>
  or:
    <surface>\t<standalone_readings>\t<okurigana_stem_readings>
  where readings are comma-separated hiragana strings and <standalone_readings>
  may be empty when a kanji stem only appears with okurigana.

Usage:
  python3 build_lexicon.py <small_lex.zip> <core_lex.zip> [output.zip]
"""

import collections
import csv
import io
import os
import sys
import zipfile


def is_kanji(c: str) -> bool:
    cp = ord(c)
    return (
        0x3400 <= cp <= 0x4DBF
        or 0x4E00 <= cp <= 0x9FFF
        or 0xF900 <= cp <= 0xFAFF
        or 0x20000 <= cp <= 0x323AF
        or c in ("々", "〆", "〇")
    )


def is_hira(c: str) -> bool:
    return "ぁ" <= c <= "ゖ"


def kata_to_hira(s: str) -> str:
    return "".join(chr(ord(c) - 0x60) if "ァ" <= c <= "ヶ" else c for c in s)


def valid_reading(hira: str) -> bool:
    return bool(hira) and all(is_hira(c) or c == "ー" for c in hira)


def build_lexicon(small_zip: str, core_zip: str, out_zip: str) -> None:
    standalone: dict[str, set[str]] = collections.defaultdict(set)
    okuri: dict[str, set[str]] = collections.defaultdict(set)
    empty: set[str] = set()

    # 1. Base lexicon (`small_lex.csv`): UniDic Short-Unit Words + inflected
    #    verb/adjective/noun okurigana stems.
    with zipfile.ZipFile(small_zip) as zf:
        with zf.open(zf.namelist()[0]) as raw:
            for row in csv.reader(io.TextIOWrapper(raw, encoding="utf-8")):
                if len(row) < 16 or row[1] == "-1":
                    continue
                surf = row[0]
                cost = int(row[3])
                pos1, pos2, pos3 = row[5], row[6], row[7]
                reading = row[11]
                unit = row[14]
                if not surf or not reading or reading == "*":
                    continue
                if pos1 in ("記号", "補助記号", "空白"):
                    continue
                hira = kata_to_hira(reading)
                if not valid_reading(hira):
                    continue

                if pos2 == "固有名詞":
                    # Keep only high-frequency place/country names (e.g. 日本, 東京)
                    # while avoiding obscure person/organization readings.
                    if (
                        pos3 == "地名"
                        and cost <= 5500
                        and unit == "A"
                        and 1 <= len(surf) <= 4
                        and all(is_kanji(c) for c in surf)
                    ):
                        standalone[surf].add(hira)
                    continue

                if all(is_kanji(c) for c in surf):
                    if len(surf) <= 4 and (
                        unit == "A" or (pos1 == "名詞" and unit in ("B", "C"))
                    ):
                        standalone[surf].add(hira)
                else:
                    # Extract leading kanji stem from Unit-A okurigana forms
                    # (e.g. 響いて -> 響:ひび, 上げて -> 上:あ, 優しい -> 優:やさ).
                    # Compound Unit-B verbs (e.g. 見上げる -> 見+上げる) are skipped
                    # so each verb stem keeps its own boundary.
                    k = 0
                    while k < len(surf) and is_kanji(surf[k]):
                        k += 1
                    if 1 <= k <= 3 and k < len(surf) and unit == "A":
                        tail = surf[k:]
                        if (
                            all(is_hira(c) for c in tail)
                            and hira.endswith(tail)
                            and len(hira) > len(tail)
                        ):
                            okuri[surf[:k]].add(hira[: -len(tail)])

    # 2. Core delta (`core_lex.csv`): established 2–4 kanji lexicalized nouns,
    #    derived words (e.g. 七変化, 存在感, 真夜中), and 4-kanji idioms
    #    (e.g. 五臓六腑, 臨機応変, 一生懸命).
    with zipfile.ZipFile(core_zip) as zf:
        with zf.open(zf.namelist()[0]) as raw:
            for row in csv.reader(io.TextIOWrapper(raw, encoding="utf-8")):
                if len(row) < 16 or row[1] == "-1":
                    continue
                surf = row[0]
                pos1, pos2 = row[5], row[6]
                reading = row[11]
                unit = row[14]
                if not surf or not reading or reading == "*":
                    continue
                if pos1 not in ("名詞", "形状詞", "代名詞", "副詞") or pos2 == "固有名詞":
                    continue
                if not (2 <= len(surf) <= 4 and all(is_kanji(c) for c in surf)):
                    continue
                hira = kata_to_hira(reading)
                if not valid_reading(hira):
                    continue
                if unit in ("A", "B") or (unit == "C" and len(surf) == 4):
                    standalone[surf].add(hira)

    all_keys = sorted(set(standalone.keys()) | set(okuri.keys()))
    # Verify strict UTF-8 byte ordering matches Rust `str::cmp`.
    encoded_keys = [k.encode("utf-8") for k in all_keys]
    assert all(
        encoded_keys[i] < encoded_keys[i + 1] for i in range(len(encoded_keys) - 1)
    ), "Keys are not strictly sorted in UTF-8 order"

    lines = []
    for k in all_keys:
        st = sorted(standalone.get(k, empty))
        ok = sorted(okuri.get(k, empty) - standalone.get(k, empty))
        if ok:
            lines.append(f"{k}\t{','.join(st)}\t{','.join(ok)}")
        else:
            lines.append(f"{k}\t{','.join(st)}")

    payload = ("\n".join(lines) + "\n").encode("utf-8")
    with zipfile.ZipFile(
        out_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9
    ) as zout:
        info = zipfile.ZipInfo("lex.tsv", date_time=(2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        zout.writestr(info, payload)

    print(
        f"Wrote {out_zip}: {len(all_keys):,} entries, "
        f"{len(payload):,} bytes raw -> {os.path.getsize(out_zip):,} bytes zip"
    )


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(f"Usage: {sys.argv[0]} <small_lex.zip> <core_lex.zip> [output.zip]")
    out = (
        sys.argv[3]
        if len(sys.argv) >= 4
        else os.path.join(os.path.dirname(os.path.abspath(__file__)), "jp_lexicon.zip")
    )
    build_lexicon(sys.argv[1], sys.argv[2], out)
