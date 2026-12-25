"""Gera crates/noclip-core/src/unicode_tabela.rs a partir do unicodedata do Python 3.12.

Uso:
  python -B -X utf8 ferramentas\\gerar_unicode.py
"""
from __future__ import annotations

from pathlib import Path
import re
import sys
import unicodedata

REPO_ROOT = Path(__file__).resolve().parent.parent
OUT_PATH = REPO_ROOT / "crates" / "noclip-core" / "src" / "unicode_tabela.rs"

HANGUL_S_BASE = 0xAC00
HANGUL_S_END = 0xD7A3


def iter_codepoints():
    for cp in range(0x110000):
        if 0xD800 <= cp <= 0xDFFF:
            continue
        yield cp


def build_bool_ranges(pred) -> list[tuple[int, int]]:
    out: list[tuple[int, int]] = []
    start: int | None = None
    prev = -2
    for cp in iter_codepoints():
        if pred(cp):
            if start is None:
                start = cp
            elif cp != prev + 1:
                out.append((start, prev))
                start = cp
            prev = cp
        else:
            if start is not None:
                out.append((start, prev))
                start = None
    if start is not None:
        out.append((start, prev))
    return out


def build_u8_ranges(getter) -> list[tuple[int, int, int]]:
    out: list[tuple[int, int, int]] = []
    start: int | None = None
    prev = -2
    prev_val = 0
    for cp in iter_codepoints():
        val = getter(cp)
        if val != 0:
            if start is None:
                start = cp
                prev_val = val
            elif cp != prev + 1 or val != prev_val:
                out.append((start, prev, prev_val))
                start = cp
                prev_val = val
            prev = cp
        else:
            if start is not None:
                out.append((start, prev, prev_val))
                start = None
    if start is not None:
        out.append((start, prev, prev_val))
    return out


def pack_str_table(entries: list[tuple[int, str]]) -> tuple[bytes, list[tuple[int, int]]]:
    """Empacota mapeamentos cp -> str em um bloco UTF-8 único + índice (cp, (off << 8) | len)."""
    blob = bytearray()
    dedup: dict[bytes, tuple[int, int]] = {}
    index: list[tuple[int, int]] = []
    for cp, text in entries:
        raw = text.encode("utf-8")
        if len(raw) > 255:
            raise ValueError(f"Decomposição longa demais para U+{cp:04X}: {len(raw)} bytes")
        loc = dedup.get(raw)
        if loc is None:
            off = len(blob)
            blob.extend(raw)
            loc = (off, len(raw))
            dedup[raw] = loc
        off, length = loc
        if off >= (1 << 24):
            raise ValueError(f"Offset estourou 24 bits: {off}")
        index.append((cp, (off << 8) | length))
    return bytes(blob), index


def build_canonical_composition() -> list[tuple[int, int]]:
    """Extrai todos os pares (a, b) -> composto da composição canônica (exceto Hangul)."""
    pairs: dict[tuple[int, int], int] = {}
    for cp in iter_codepoints():
        if HANGUL_S_BASE <= cp <= HANGUL_S_END:
            continue
        ch = chr(cp)
        if unicodedata.normalize("NFC", ch) != ch:
            continue
        nfd = unicodedata.normalize("NFD", ch)
        if len(nfd) < 2:
            continue
        prefix = unicodedata.normalize("NFC", nfd[:-1])
        if len(prefix) == 1 and unicodedata.normalize("NFC", prefix + nfd[-1]) == ch:
            pair = (ord(prefix), ord(nfd[-1]))
            pairs[pair] = cp
    out = [((a << 21) | b, comp) for (a, b), comp in pairs.items()]
    out.sort(key=lambda item: item[0])
    return out


def escape_rust_str(data: bytes) -> str:
    s = data.decode("utf-8")
    parts: list[str] = []
    for ch in s:
        cp = ord(ch)
        if ch == "\\":
            parts.append("\\\\")
        elif ch == '"':
            parts.append('\\"')
        elif ch == "\n":
            parts.append("\\n")
        elif ch == "\r":
            parts.append("\\r")
        elif ch == "\t":
            parts.append("\\t")
        elif 0x20 <= cp <= 0x7E:
            parts.append(ch)
        else:
            parts.append(f"\\u{{{cp:x}}}")
    return "".join(parts)


def format_ranges_u32(name: str, ranges: list[tuple[int, int]]) -> str:
    lines = [f"const {name}: &[(u32, u32)] = &["]
    for a, b in ranges:
        lines.append(f"    (0x{a:04X}, 0x{b:04X}),")
    lines.append("];")
    return "\n".join(lines)


def format_ranges_u8(name: str, ranges: list[tuple[int, int, int]]) -> str:
    lines = [f"const {name}: &[(u32, u32, u8)] = &["]
    for a, b, v in ranges:
        lines.append(f"    (0x{a:04X}, 0x{b:04X}, {v}),")
    lines.append("];")
    return "\n".join(lines)


def format_pairs_u32(name: str, pairs: list[tuple[int, int]]) -> str:
    lines = [f"const {name}: &[(u32, u32)] = &["]
    for k, v in pairs:
        lines.append(f"    (0x{k:04X}, 0x{v:08X}),")
    lines.append("];")
    return "\n".join(lines)


def format_pairs_u64_u32(name: str, pairs: list[tuple[int, int]]) -> str:
    lines = [f"const {name}: &[(u64, u32)] = &["]
    for k, v in pairs:
        lines.append(f"    (0x{k:011X}, 0x{v:04X}),")
    lines.append("];")
    return "\n".join(lines)


def main() -> None:
    w_re = re.compile(r"\w")

    printable = build_bool_ranges(lambda c: chr(c).isprintable())
    space = build_bool_ranges(lambda c: chr(c).isspace())
    combining = build_u8_ranges(lambda c: unicodedata.combining(chr(c)))
    cf = build_bool_ranges(lambda c: unicodedata.category(chr(c)) == "Cf")
    unsafe_cat = build_bool_ranges(
        lambda c: unicodedata.category(chr(c)) in ("Cc", "Cf", "Cs", "Zl", "Zp")
    )
    word_char = build_bool_ranges(lambda c: bool(w_re.match(chr(c))))
    alpha = build_bool_ranges(lambda c: chr(c).isalpha())
    digit = build_bool_ranges(lambda c: chr(c).isdigit())
    title = build_bool_ranges(lambda c: unicodedata.category(chr(c)) == "Lt")

    lower_entries = [
        (cp, chr(cp).lower())
        for cp in iter_codepoints()
        if chr(cp).lower() != chr(cp)
    ]
    casefold_entries = [
        (cp, chr(cp).casefold())
        for cp in iter_codepoints()
        if chr(cp).casefold() != chr(cp)
    ]
    nfd_entries = [
        (cp, unicodedata.normalize("NFD", chr(cp)))
        for cp in iter_codepoints()
        if not (HANGUL_S_BASE <= cp <= HANGUL_S_END)
        and unicodedata.normalize("NFD", chr(cp)) != chr(cp)
    ]
    nfkd_entries = [
        (cp, unicodedata.normalize("NFKD", chr(cp)))
        for cp in iter_codepoints()
        if not (HANGUL_S_BASE <= cp <= HANGUL_S_END)
        and unicodedata.normalize("NFKD", chr(cp)) != chr(cp)
    ]

    lower_blob, lower_idx = pack_str_table(lower_entries)
    casefold_blob, casefold_idx = pack_str_table(casefold_entries)
    nfd_blob, nfd_idx = pack_str_table(nfd_entries)
    nfkd_blob, nfkd_idx = pack_str_table(nfkd_entries)
    compose_pairs = build_canonical_composition()

    py_ver = f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}"
    uni_ver = unicodedata.unidata_version

    header = f"""// Arquivo gerado automaticamente por ferramentas/gerar_unicode.py.
// Não edite à mão. Para regerar:
//   python -B -X utf8 ferramentas\\gerar_unicode.py
// Origem: Python {py_ver}, Unicode {uni_ver}.

fn em_intervalo(tabela: &[(u32, u32)], cp: u32) -> bool {{
    tabela
        .binary_search_by(|&(ini, fim)| {{
            if cp < ini {{
                std::cmp::Ordering::Greater
            }} else if cp > fim {{
                std::cmp::Ordering::Less
            }} else {{
                std::cmp::Ordering::Equal
            }}
        }})
        .is_ok()
}}

fn buscar_str<'a>(dados: &'a str, indice: &[(u32, u32)], cp: u32) -> Option<&'a str> {{
    let pos = indice.binary_search_by_key(&cp, |&(k, _)| k).ok()?;
    let empacotado = indice[pos].1;
    let inicio = (empacotado >> 8) as usize;
    let tamanho = (empacotado & 0xFF) as usize;
    dados.get(inicio..inicio + tamanho)
}}

/// Equivalente a `str.isprintable()` do Python 3.12 (Unicode {uni_ver}) para um caractere.
pub fn is_printable(c: char) -> bool {{
    em_intervalo(IS_PRINTABLE, c as u32)
}}

/// Equivalente a `str.isspace()` do Python 3.12 (Unicode {uni_ver}) para um caractere.
pub fn is_space(c: char) -> bool {{
    em_intervalo(IS_SPACE, c as u32)
}}

/// Equivalente a `unicodedata.combining(c)` do Python 3.12 (Unicode {uni_ver}).
pub fn combining(c: char) -> u8 {{
    let cp = c as u32;
    match COMBINING.binary_search_by(|&(ini, fim, _)| {{
        if cp < ini {{
            std::cmp::Ordering::Greater
        }} else if cp > fim {{
            std::cmp::Ordering::Less
        }} else {{
            std::cmp::Ordering::Equal
        }}
    }}) {{
        Ok(pos) => COMBINING[pos].2,
        Err(_) => 0,
    }}
}}

/// Equivalente a `unicodedata.category(c) == "Cf"` do Python 3.12 (Unicode {uni_ver}).
pub fn is_cf(c: char) -> bool {{
    em_intervalo(CATEGORIA_CF, c as u32)
}}

/// Equivalente a `unicodedata.category(c) in ("Cc", "Cf", "Cs", "Zl", "Zp")` do Python 3.12.
pub fn is_unsafe_category(c: char) -> bool {{
    em_intervalo(CATEGORIAS_INSEGURAS, c as u32)
}}

/// Equivalente a `bool(re.match(r"\\w", c))` do Python 3.12 (Unicode {uni_ver}).
pub fn is_word_char(c: char) -> bool {{
    em_intervalo(REGEX_WORD, c as u32)
}}

/// Equivalente a `str.isalpha()` do Python 3.12 (Unicode {uni_ver}) para um caractere.
pub fn is_alpha(c: char) -> bool {{
    em_intervalo(IS_ALPHA, c as u32)
}}

/// Equivalente a `str.isdigit()` do Python 3.12 (Unicode {uni_ver}) para um caractere.
pub fn is_digit(c: char) -> bool {{
    em_intervalo(IS_DIGIT, c as u32)
}}

/// Equivalente a `unicodedata.category(c) == "Lt"` do Python 3.12: letras como `ǅ`.
pub fn is_titlecase(c: char) -> bool {{
    em_intervalo(CATEGORIA_LT, c as u32)
}}

/// Equivalente a `c.lower()` de um único caractere no Python 3.12 (retorna `None` se inalterado).
pub fn lower_char(c: char) -> Option<&'static str> {{
    buscar_str(LOWER_DADOS, LOWER_INDICE, c as u32)
}}

/// Equivalente a `c.casefold()` do Python 3.12 (retorna `None` se inalterado).
pub fn casefold_char(c: char) -> Option<&'static str> {{
    buscar_str(CASEFOLD_DADOS, CASEFOLD_INDICE, c as u32)
}}

/// Decomposição NFD completa para não-Hangul no Python 3.12 (retorna `None` se inalterado).
pub fn nfd_decomp(c: char) -> Option<&'static str> {{
    buscar_str(NFD_DADOS, NFD_INDICE, c as u32)
}}

/// Decomposição NFKD completa para não-Hangul no Python 3.12 (retorna `None` se inalterado).
pub fn nfkd_decomp(c: char) -> Option<&'static str> {{
    buscar_str(NFKD_DADOS, NFKD_INDICE, c as u32)
}}

/// Composição canônica de par não-Hangul no Python 3.12.
pub fn compose_pair(a: char, b: char) -> Option<char> {{
    let chave = ((a as u64) << 21) | (b as u64);
    let pos = COMPOSICAO_CANONICA
        .binary_search_by_key(&chave, |&(k, _)| k)
        .ok()?;
    char::from_u32(COMPOSICAO_CANONICA[pos].1)
}}
"""

    sections = [
        header.rstrip("\n"),
        format_ranges_u32("IS_PRINTABLE", printable),
        format_ranges_u32("IS_SPACE", space),
        format_ranges_u8("COMBINING", combining),
        format_ranges_u32("CATEGORIA_CF", cf),
        format_ranges_u32("CATEGORIAS_INSEGURAS", unsafe_cat),
        format_ranges_u32("REGEX_WORD", word_char),
        format_ranges_u32("IS_ALPHA", alpha),
        format_ranges_u32("IS_DIGIT", digit),
        format_ranges_u32("CATEGORIA_LT", title),
        f'const LOWER_DADOS: &str = "{escape_rust_str(lower_blob)}";',
        format_pairs_u32("LOWER_INDICE", lower_idx),
        f'const CASEFOLD_DADOS: &str = "{escape_rust_str(casefold_blob)}";',
        format_pairs_u32("CASEFOLD_INDICE", casefold_idx),
        f'const NFD_DADOS: &str = "{escape_rust_str(nfd_blob)}";',
        format_pairs_u32("NFD_INDICE", nfd_idx),
        f'const NFKD_DADOS: &str = "{escape_rust_str(nfkd_blob)}";',
        format_pairs_u32("NFKD_INDICE", nfkd_idx),
        format_pairs_u64_u32("COMPOSICAO_CANONICA", compose_pairs),
    ]

    content = "\n\n".join(sections) + "\n"
    OUT_PATH.write_bytes(content.encode("utf-8"))
    print(
        f"Gerado {OUT_PATH} ({len(content)} bytes): "
        f"printable={len(printable)} space={len(space)} combining={len(combining)} "
        f"cf={len(cf)} unsafe={len(unsafe_cat)} word={len(word_char)} "
        f"lower={len(lower_idx)} casefold={len(casefold_idx)} "
        f"nfd={len(nfd_idx)} nfkd={len(nfkd_idx)} compose={len(compose_pairs)}"
    )


if __name__ == "__main__":
    main()
