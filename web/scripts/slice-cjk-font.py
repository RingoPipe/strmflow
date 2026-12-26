#!/usr/bin/env python3
"""Slice Noto Sans SC Variable into frequency-tiered WOFF2 files with unicode-range CSS.

Usage:
    python3 web/scripts/slice-cjk-font.py \
        --input /path/to/noto-sans-sc-subset-wght.woff2 \
        --src-dir web/src \
        --out-dir web/src/assets/fonts \
        --css web/src/styles/fonts.css

Requires:
    pip install fonttools brotli
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys
from typing import Iterable, Sequence

EXT_SLICE_COUNT = 4
CSS_START_MARKER = "/* Noto Sans SC Variable (frequency-tiered unicode-range slices) */"
CSS_END_MARKER = "/* End Noto Sans SC Variable slices */"


def collect_codepoints(paths: Iterable[pathlib.Path], allowed: set[int]) -> set[int]:
    found: set[int] = set()
    for path in paths:
        if not path.is_file():
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        for ch in text:
            cp = ord(ch)
            if cp in allowed:
                found.add(cp)
    return found


def format_unicode_range(codepoints: Iterable[int]) -> str:
    sorted_cps = sorted(set(codepoints))
    if not sorted_cps:
        return ""
    for cp in sorted_cps:
        if cp < 0 or cp > 0x10FFFF:
            raise ValueError(f"Unicode codepoint out of range: {cp}")
    ranges: list[str] = []
    start = prev = sorted_cps[0]
    for cp in sorted_cps[1:]:
        if cp == prev + 1:
            prev = cp
        else:
            ranges.append(f"U+{start:04X}" if start == prev else f"U+{start:04X}-{prev:04X}")
            start = prev = cp
    ranges.append(f"U+{start:04X}" if start == prev else f"U+{start:04X}-{prev:04X}")
    return ", ".join(ranges)


def subset_woff2(input_path: pathlib.Path, output_path: pathlib.Path, codepoints: set[int]) -> None:
    from fontTools.subset import Options, Subsetter
    from fontTools.ttLib import TTFont

    with TTFont(str(input_path)) as font:
        options = Options()
        options.flavor = "woff2"
        options.layout_features = ["*"]
        options.name_IDs = ["*"]
        options.name_legacy = True
        options.name_languages = ["*"]
        options.desubroutinize = False
        subsetter = Subsetter(options=options)
        subsetter.populate(unicodes=sorted(codepoints))
        subsetter.subset(font)
        font.save(str(output_path))


def build_tiers(src_dir: pathlib.Path, font_cps: set[int]) -> list[tuple[str, set[int]]]:
    shell_dir = src_dir / "components" / "shell"
    shell_files = (
        [
            p
            for p in shell_dir.glob("*.ts*")
            if p.is_file() and not p.name.endswith(".test.ts") and not p.name.endswith(".test.tsx")
        ]
        if shell_dir.is_dir()
        else []
    )
    shell_files.extend(
        p
        for p in (src_dir / "App.tsx", src_dir / "main.tsx", src_dir / "hooks" / "useTheme.ts")
        if p.is_file()
    )

    ui_files = (
        [
            p
            for p in src_dir.rglob("*.ts*")
            if p.is_file()
            and not p.name.endswith(".test.ts")
            and not p.name.endswith(".test.tsx")
            and "test" not in p.relative_to(src_dir).parts
        ]
        if src_dir.is_dir()
        else []
    )

    punct_and_symbols = {
        cp for cp in font_cps if cp < 0x3400 or cp >= 0xFF00 or (0x3000 <= cp <= 0x303F)
    }
    core_cps = collect_codepoints(shell_files, font_cps) | punct_and_symbols
    ui_cps = collect_codepoints(ui_files, font_cps) - core_cps
    remaining = sorted(font_cps - core_cps - ui_cps)

    tiers: list[tuple[str, set[int]]] = []
    if core_cps:
        tiers.append(("core", core_cps))
    if ui_cps:
        tiers.append(("ui", ui_cps))

    if remaining:
        chunk_size = (len(remaining) + EXT_SLICE_COUNT - 1) // EXT_SLICE_COUNT
        for idx in range(EXT_SLICE_COUNT):
            slice_cps = set(remaining[idx * chunk_size : (idx + 1) * chunk_size])
            if slice_cps:
                tiers.append((f"ext-{idx + 1}", slice_cps))

    return tiers


def render_css_block(tiers: list[tuple[str, set[int]]]) -> str:
    blocks = [CSS_START_MARKER]
    for name, cps in tiers:
        unicode_range = format_unicode_range(cps)
        blocks.append(
            "\n".join(
                [
                    "@font-face {",
                    "  font-family: 'Noto Sans SC Variable';",
                    "  font-style: normal;",
                    "  font-display: swap;",
                    "  font-weight: 400 700;",
                    f"  src: url('../assets/fonts/noto-sans-sc-{name}.woff2') format('woff2-variations');",
                    f"  unicode-range: {unicode_range};",
                    "}",
                ]
            )
        )
    blocks.append(CSS_END_MARKER)
    return "\n\n".join(blocks)


def update_fonts_css(css_path: pathlib.Path, css_block: str) -> None:
    content = css_path.read_text(encoding="utf-8")
    start_idx = content.find(CSS_START_MARKER)
    end_idx = content.find(CSS_END_MARKER)

    if start_idx != -1 or end_idx != -1:
        if start_idx == -1 or end_idx == -1 or end_idx < start_idx:
            raise RuntimeError("Malformed Noto Sans SC Variable slice markers in fonts.css")
        pattern = re.compile(
            re.escape(CSS_START_MARKER) + r".*?" + re.escape(CSS_END_MARKER),
            re.DOTALL,
        )
        updated = pattern.sub(lambda _: css_block, content, count=1)
    else:
        single_face_re = re.compile(
            r"@font-face\s*\{\s*font-family:\s*'Noto Sans SC Variable';[^}]*\}",
            re.DOTALL,
        )
        updated, count = single_face_re.subn(lambda _: css_block, content, count=1)
        if count != 1:
            raise RuntimeError("Could not locate Noto Sans SC Variable @font-face block in fonts.css")
    css_path.write_text(updated, encoding="utf-8", newline="\n")


def parse_args(argv: Sequence[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--input", required=True, type=pathlib.Path)
    parser.add_argument("--src-dir", default=pathlib.Path("web/src"), type=pathlib.Path)
    parser.add_argument(
        "--out-dir", default=pathlib.Path("web/src/assets/fonts"), type=pathlib.Path
    )
    parser.add_argument("--css", default=pathlib.Path("web/src/styles/fonts.css"), type=pathlib.Path)
    return parser.parse_args(argv)


def main(argv: Sequence[str] | None = None) -> int:
    args = parse_args(argv)

    if not args.input.is_file():
        print(f"ERROR: input font file not found: {args.input}", file=sys.stderr)
        return 2
    if not args.src_dir.is_dir():
        print(f"ERROR: source directory not found: {args.src_dir}", file=sys.stderr)
        return 2
    if not args.css.is_file():
        print(f"ERROR: CSS file not found: {args.css}", file=sys.stderr)
        return 2
    if args.out_dir.exists() and not args.out_dir.is_dir():
        print(f"ERROR: output path is not a directory: {args.out_dir}", file=sys.stderr)
        return 2

    try:
        from fontTools.ttLib import TTFont
    except ImportError:
        print(
            "ERROR: fontTools is required to slice WOFF2 fonts. Install with: pip install fonttools brotli",
            file=sys.stderr,
        )
        return 2

    try:
        with TTFont(str(args.input)) as source_font:
            font_cps = set((source_font.getBestCmap() or {}).keys())

        if not font_cps:
            raise RuntimeError(f"Source font contains no cmap codepoints: {args.input}")

        tiers = build_tiers(args.src_dir, font_cps)
        args.out_dir.mkdir(parents=True, exist_ok=True)

        covered: set[int] = set()
        for name, cps in tiers:
            out_file = args.out_dir / f"noto-sans-sc-{name}.woff2"
            subset_woff2(args.input, out_file, cps)
            with TTFont(str(out_file)) as verify_font:
                out_cps = set((verify_font.getBestCmap() or {}).keys())
            overlap = covered & out_cps
            if overlap:
                raise RuntimeError(f"Slice {name} overlaps previous slices on {len(overlap)} codepoints")
            covered |= out_cps
            size_kb = out_file.stat().st_size / 1024
            print(f"wrote {out_file.name}: {len(out_cps)} codepoints, {size_kb:.1f} KiB")

        missing = font_cps - covered
        if missing:
            raise RuntimeError(f"Missing {len(missing)} codepoints across generated slices")

        css_block = render_css_block(tiers)
        update_fonts_css(args.css, css_block)
        print(
            f"updated {args.css} with {len(tiers)} slices covering {len(covered)}/{len(font_cps)} codepoints"
        )
        return 0
    except (OSError, RuntimeError, ValueError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
