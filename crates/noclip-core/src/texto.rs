use crate::unicode_tabela;

const HANGUL_S_BASE: u32 = 0xAC00;
const HANGUL_S_END: u32 = 0xD7A3;
const HANGUL_L_BASE: u32 = 0x1100;
const HANGUL_L_END: u32 = 0x1112;
const HANGUL_V_BASE: u32 = 0x1161;
const HANGUL_V_END: u32 = 0x1175;
const HANGUL_T_BASE: u32 = 0x11A7;
const HANGUL_T_FIRST: u32 = 0x11A8;
const HANGUL_T_END: u32 = 0x11C2;
const HANGUL_V_COUNT: u32 = 21;
const HANGUL_T_COUNT: u32 = 28;
const HANGUL_N_COUNT: u32 = HANGUL_V_COUNT * HANGUL_T_COUNT;

fn decompor_hangul(cp: u32, destino: &mut Vec<char>) {
    let s_index = cp - HANGUL_S_BASE;
    let l = HANGUL_L_BASE + s_index / HANGUL_N_COUNT;
    let v = HANGUL_V_BASE + (s_index % HANGUL_N_COUNT) / HANGUL_T_COUNT;
    let t = HANGUL_T_BASE + s_index % HANGUL_T_COUNT;
    if let Some(c) = char::from_u32(l) {
        destino.push(c);
    }
    if let Some(c) = char::from_u32(v) {
        destino.push(c);
    }
    if t != HANGUL_T_BASE
        && let Some(c) = char::from_u32(t)
    {
        destino.push(c);
    }
}

fn ordenar_canonico(chars: &mut [char]) {
    let mut i = 0;
    while i < chars.len() {
        if unicode_tabela::combining(chars[i]) == 0 {
            i += 1;
            continue;
        }
        let inicio = i;
        while i < chars.len() && unicode_tabela::combining(chars[i]) != 0 {
            i += 1;
        }
        // Insertion sort estável nos diacríticos combinantes consecutivos.
        for pos in (inicio + 1)..i {
            let atual = chars[pos];
            let ccc_atual = unicode_tabela::combining(atual);
            let mut j = pos;
            while j > inicio && unicode_tabela::combining(chars[j - 1]) > ccc_atual {
                chars[j] = chars[j - 1];
                j -= 1;
            }
            chars[j] = atual;
        }
    }
}

fn decompor_nfd_chars(texto: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(texto.len());
    for ch in texto.chars() {
        let cp = ch as u32;
        if (HANGUL_S_BASE..=HANGUL_S_END).contains(&cp) {
            decompor_hangul(cp, &mut out);
        } else if let Some(decomp) = unicode_tabela::nfd_decomp(ch) {
            out.extend(decomp.chars());
        } else {
            out.push(ch);
        }
    }
    ordenar_canonico(&mut out);
    out
}

fn compor_hangul(a: char, b: char) -> Option<char> {
    let ca = a as u32;
    let cb = b as u32;
    if (HANGUL_L_BASE..=HANGUL_L_END).contains(&ca) && (HANGUL_V_BASE..=HANGUL_V_END).contains(&cb)
    {
        let l_idx = ca - HANGUL_L_BASE;
        let v_idx = cb - HANGUL_V_BASE;
        return char::from_u32(HANGUL_S_BASE + (l_idx * HANGUL_V_COUNT + v_idx) * HANGUL_T_COUNT);
    }
    if (HANGUL_S_BASE..=HANGUL_S_END).contains(&ca)
        && (ca - HANGUL_S_BASE).is_multiple_of(HANGUL_T_COUNT)
        && (HANGUL_T_FIRST..=HANGUL_T_END).contains(&cb)
    {
        return char::from_u32(ca + (cb - HANGUL_T_BASE));
    }
    None
}

/// Equivalente a `unicodedata.normalize("NFC", texto)`.
pub fn nfc(texto: &str) -> String {
    let mut chars = decompor_nfd_chars(texto);
    let mut starter_idx: Option<usize> = None;
    let mut last_ccc: u8 = 0;
    let mut write_idx: usize = 0;

    for read_idx in 0..chars.len() {
        let ch = chars[read_idx];
        let ccc = unicode_tabela::combining(ch);
        if let Some(s_idx) = starter_idx
            && (last_ccc == 0 || last_ccc < ccc)
        {
            let starter = chars[s_idx];
            let composto =
                compor_hangul(starter, ch).or_else(|| unicode_tabela::compose_pair(starter, ch));
            if let Some(novo) = composto {
                chars[s_idx] = novo;
                continue;
            }
        }
        if ccc == 0 {
            starter_idx = Some(write_idx);
            last_ccc = 0;
        } else {
            last_ccc = ccc;
        }
        chars[write_idx] = ch;
        write_idx += 1;
    }
    chars.truncate(write_idx);
    chars.into_iter().collect()
}

/// Equivalente a `unicodedata.normalize("NFKC", text)`.
pub fn nfkc(text: &str) -> String {
    let mut decomp = String::with_capacity(text.len());
    for ch in text.chars() {
        if let Some(d) = unicode_tabela::nfkd_decomp(ch) {
            decomp.push_str(d);
        } else {
            decomp.push(ch);
        }
    }
    nfc(&decomp)
}

fn empurrar_nfkd_sem_combinantes(ch: char, destino: &mut Vec<char>) {
    let cp = ch as u32;
    if (HANGUL_S_BASE..=HANGUL_S_END).contains(&cp) {
        decompor_hangul(cp, destino);
    } else if let Some(decomp) = unicode_tabela::nfkd_decomp(ch) {
        for d in decomp.chars() {
            if unicode_tabela::combining(d) == 0 {
                destino.push(d);
            }
        }
    } else if unicode_tabela::combining(ch) == 0 {
        destino.push(ch);
    }
}

fn juntar_espacos_python(chars: impl IntoIterator<Item = char>) -> String {
    let mut out = String::new();
    let mut em_palavra = false;
    let mut precisa_espaco = false;
    for c in chars {
        if unicode_tabela::is_space(c) {
            if em_palavra {
                precisa_espaco = true;
                em_palavra = false;
            }
        } else {
            if precisa_espaco {
                out.push(' ');
                precisa_espaco = false;
            }
            out.push(c);
            em_palavra = true;
        }
    }
    out
}

/// Equivalente a `politica._norm(text)`: casefold, `’` -> `'`, NFKD sem combinantes nem `Cf`, espaços simples.
pub fn norm_politica(text: &str) -> String {
    let mut decomp = Vec::with_capacity(text.len());
    for ch in text.chars() {
        if let Some(cf) = unicode_tabela::casefold_char(ch) {
            for c in cf.chars() {
                let ajustado = if c == '\u{2019}' { '\'' } else { c };
                empurrar_nfkd_sem_combinantes(ajustado, &mut decomp);
            }
        } else {
            let ajustado = if ch == '\u{2019}' { '\'' } else { ch };
            empurrar_nfkd_sem_combinantes(ajustado, &mut decomp);
        }
    }
    juntar_espacos_python(decomp.into_iter().filter(|&c| !unicode_tabela::is_cf(c)))
}

/// Equivalente a `atalhos._fold(text)`: minúsculas sem acento, caractere a caractere, preservando índices em `chars`.
pub fn fold_atalhos(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        let cp = ch as u32;
        let base = if (HANGUL_S_BASE..=HANGUL_S_END).contains(&cp) {
            let l = HANGUL_L_BASE + (cp - HANGUL_S_BASE) / HANGUL_N_COUNT;
            char::from_u32(l).unwrap_or(ch)
        } else if let Some(decomp) = unicode_tabela::nfd_decomp(ch) {
            decomp.chars().next().unwrap_or(ch)
        } else {
            ch
        };

        if let Some(low) = unicode_tabela::lower_char(base) {
            if low.chars().count() == 1 {
                out.push_str(low);
            } else {
                out.push(base);
            }
        } else {
            out.push(base);
        }
    }
    out
}

/// Equivalente a `atalhos._key(name)`: remove `Cf`, aplica NFC, `fold_atalhos` e normaliza espaços.
pub fn key_atalhos(name: &str) -> String {
    let visivel: String = name
        .chars()
        .filter(|&c| !unicode_tabela::is_cf(c))
        .collect();
    let composto = nfc(&visivel);
    let dobrado = fold_atalhos(&composto);
    juntar_espacos_python(dobrado.chars())
}

/// Equivalente a `janelas._fold(text)`: NFKD sem combinantes, casefold, mantém `\w` (sem `_`), `+` e `#`.
pub fn fold_janelas(text: &str) -> String {
    let mut sem_combinantes = Vec::with_capacity(text.len());
    for ch in text.chars() {
        empurrar_nfkd_sem_combinantes(ch, &mut sem_combinantes);
    }

    let mut out = String::with_capacity(sem_combinantes.len());
    let mut em_palavra = false;
    let mut precisa_espaco = false;

    let mut processar = |c: char| {
        let permitido = (unicode_tabela::is_word_char(c) && c != '_') || c == '+' || c == '#';
        if permitido {
            if precisa_espaco {
                out.push(' ');
                precisa_espaco = false;
            }
            out.push(c);
            em_palavra = true;
        } else if em_palavra {
            precisa_espaco = true;
            em_palavra = false;
        }
    };

    for ch in sem_combinantes {
        if let Some(cf) = unicode_tabela::casefold_char(ch) {
            for c in cf.chars() {
                processar(c);
            }
        } else {
            processar(ch);
        }
    }
    out
}

/// Equivalente a `janelas._clean(text, limit)`: não imprimíveis viram espaço, espaços simples, corta em `limit` caracteres.
pub fn clean_janelas(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut em_palavra = false;
    let mut precisa_espaco = false;
    let mut contagem = 0usize;

    for ch in text.chars() {
        let eh_espaco = !unicode_tabela::is_printable(ch) || unicode_tabela::is_space(ch);
        if eh_espaco {
            if em_palavra {
                precisa_espaco = true;
                em_palavra = false;
            }
        } else {
            if precisa_espaco {
                if contagem >= limit {
                    break;
                }
                out.push(' ');
                contagem += 1;
                precisa_espaco = false;
            }
            if contagem >= limit {
                break;
            }
            out.push(ch);
            contagem += 1;
            em_palavra = true;
        }
    }
    out
}

/// Equivalente a `politica._tokens(text)`: `re.findall(r"\w+", text)`.
pub fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut inicio: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if unicode_tabela::is_word_char(ch) {
            if inicio.is_none() {
                inicio = Some(idx);
            }
        } else if let Some(ini) = inicio.take() {
            out.push(&text[ini..idx]);
        }
    }
    if let Some(ini) = inicio {
        out.push(&text[ini..]);
    }
    out
}

/// Equivalente a `atalhos._segments(title)`: `re.split(r" [-–—|] ", _key(title))`.
pub fn segments(title: &str) -> Vec<String> {
    let key = key_atalhos(title);
    let mut out = Vec::new();
    let bytes = key.as_bytes();
    let mut inicio = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b' ' {
            let resto = &key[i + 1..];
            if let Some(sep) = resto.chars().next()
                && matches!(sep, '-' | '\u{2013}' | '\u{2014}' | '|')
            {
                let apos_sep = i + 1 + sep.len_utf8();
                if apos_sep < bytes.len() && bytes[apos_sep] == b' ' {
                    out.push(key[inicio..i].to_string());
                    i = apos_sep + 1;
                    inicio = i;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push(key[inicio..].to_string());
    out
}
