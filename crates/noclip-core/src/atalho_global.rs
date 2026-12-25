const MOD_ALT: u32 = 0x0001;
const MOD_CTRL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_WIN: u32 = 0x0008;
const MOD_NOREPEAT: u32 = 0x4000;

/// `"ctrl+alt+m"` -> `Some((modificadores, tecla_virtual))` do `RegisterHotKey`; `None` se não der.
pub fn parse_hotkey(combo: &str) -> Option<(u32, u32)> {
    let limpo = combo.to_lowercase().replace(' ', "");
    let partes: Vec<&str> = limpo.split('+').collect();
    let (tecla, modificadores) = partes.split_last()?;
    if modificadores.is_empty() {
        return None;
    }

    let mut flags = MOD_NOREPEAT;
    for &nome in modificadores {
        let bit = match nome {
            "alt" => MOD_ALT,
            "ctrl" => MOD_CTRL,
            "shift" => MOD_SHIFT,
            "win" => MOD_WIN,
            _ => return None,
        };
        flags |= bit;
    }

    let codigo = codigo_tecla(tecla)?;
    Some((flags, codigo))
}

pub fn hotkey_label(combo: &str) -> String {
    combo
        .replace(' ', "")
        .split('+')
        .map(capitalizar)
        .collect::<Vec<_>>()
        .join("+")
}

fn codigo_tecla(tecla: &str) -> Option<u32> {
    match tecla {
        "space" => return Some(0x20),
        "enter" => return Some(0x0D),
        "tab" => return Some(0x09),
        _ => {}
    }

    if let Some(resto) = tecla.strip_prefix('f')
        && !resto.is_empty()
        && !resto.starts_with('0')
        && resto.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = resto.parse::<u32>()
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }

    if tecla.len() == 1 {
        let b = tecla.as_bytes()[0];
        if b.is_ascii_alphanumeric() {
            return Some(u32::from(b.to_ascii_uppercase()));
        }
    }

    None
}

fn capitalizar(parte: &str) -> String {
    let mut chars = parte.chars();
    let Some(primeiro) = chars.next() else {
        return String::new();
    };
    let mut saida = String::with_capacity(parte.len());
    for c in primeiro.to_uppercase() {
        saida.push(c);
    }
    for c in chars {
        for low in c.to_lowercase() {
            saida.push(low);
        }
    }
    saida
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkey_validos() {
        assert_eq!(
            parse_hotkey("ctrl+alt+m"),
            Some((0x4000 | 0x0002 | 0x0001, 0x4D))
        );
        assert_eq!(
            parse_hotkey(" CTRL + Shift + 9 "),
            Some((0x4000 | 0x0002 | 0x0004, b'9' as u32))
        );
        assert_eq!(parse_hotkey("win+space"), Some((0x4000 | 0x0008, 0x20)));
        assert_eq!(parse_hotkey("alt+enter"), Some((0x4000 | 0x0001, 0x0D)));
        assert_eq!(parse_hotkey("ctrl+tab"), Some((0x4000 | 0x0002, 0x09)));
        assert_eq!(parse_hotkey("ctrl+f1"), Some((0x4000 | 0x0002, 0x70)));
        assert_eq!(parse_hotkey("ctrl+f24"), Some((0x4000 | 0x0002, 0x87)));
    }

    #[test]
    fn parse_hotkey_invalidos() {
        for invalido in [
            "", "m", "ctrl+", "+m", "ctrl++m", "meta+m", "ctrl+f0", "ctrl+f01", "ctrl+f25",
            "ctrl+esc", "ctrl+á", "ctrl+m\n",
        ] {
            assert_eq!(
                parse_hotkey(invalido),
                None,
                "esperava None para {invalido:?}"
            );
        }
    }

    #[test]
    fn hotkey_label_igual_python() {
        assert_eq!(hotkey_label("ctrl+alt+m"), "Ctrl+Alt+M");
        assert_eq!(hotkey_label(" CTRL + ALT + F12 "), "Ctrl+Alt+F12");
        assert_eq!(hotkey_label("win+SPACE"), "Win+Space");
        assert_eq!(hotkey_label("ctrl+aBC"), "Ctrl+Abc");
        assert_eq!(hotkey_label(""), "");
    }
}
