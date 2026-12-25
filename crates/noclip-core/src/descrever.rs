use std::net::Ipv6Addr;

use crate::contrato::{TabInfo, WindowInfo};
use crate::texto;
use crate::unicode_tabela;

pub const FRIENDLY_APPS: &[(&str, &str)] = &[
    ("chrome.exe", "Chrome"),
    ("msedge.exe", "Edge"),
    ("explorer.exe", "Explorador de Arquivos"),
    ("code.exe", "VS Code"),
    ("windowsterminal.exe", "Terminal"),
    ("winword.exe", "Word"),
    ("powerpnt.exe", "PowerPoint"),
    ("systemsettings.exe", "Configurações"),
    ("notepad.exe", "Bloco de Notas"),
];

/// Equivalente a `janelas._friendly(app)`.
pub fn friendly(app: &str) -> String {
    for &(exe, nome) in FRIENDLY_APPS {
        if app == exe {
            return nome.to_owned();
        }
    }
    let sem_exe = app.strip_suffix(".exe").unwrap_or(app);
    if sem_exe.is_empty() {
        return "Aplicativo".to_owned();
    }
    capitalize_python(sem_exe)
}

fn empurrar_lower(ch: char, destino: &mut String) {
    if let Some(low) = unicode_tabela::lower_char(ch) {
        destino.push_str(low);
    } else {
        destino.push(ch);
    }
}

fn empurrar_title_python(ch: char, destino: &mut String) {
    let cp = ch as u32;
    match cp {
        0x01C4..=0x01C6 => {
            destino.push('\u{01C5}');
            return;
        }
        0x01C7..=0x01C9 => {
            destino.push('\u{01C8}');
            return;
        }
        0x01CA..=0x01CC => {
            destino.push('\u{01CB}');
            return;
        }
        0x01F1..=0x01F3 => {
            destino.push('\u{01F2}');
            return;
        }
        0x10D0..=0x10FF => {
            destino.push(ch);
            return;
        }
        0x1F80..=0x1FAF => {
            let alvo = if (cp & 0x0F) < 8 { cp + 8 } else { cp };
            destino.push(char::from_u32(alvo).unwrap_or(ch));
            return;
        }
        0x1FB2 => {
            destino.push_str("\u{1FBA}\u{0345}");
            return;
        }
        0x1FB3 | 0x1FBC => {
            destino.push('\u{1FBC}');
            return;
        }
        0x1FB4 => {
            destino.push_str("\u{0386}\u{0345}");
            return;
        }
        0x1FB7 => {
            destino.push_str("\u{0391}\u{0342}\u{0345}");
            return;
        }
        0x1FC2 => {
            destino.push_str("\u{1FCA}\u{0345}");
            return;
        }
        0x1FC3 | 0x1FCC => {
            destino.push('\u{1FCC}');
            return;
        }
        0x1FC4 => {
            destino.push_str("\u{0389}\u{0345}");
            return;
        }
        0x1FC7 => {
            destino.push_str("\u{0397}\u{0342}\u{0345}");
            return;
        }
        0x1FF2 => {
            destino.push_str("\u{1FFA}\u{0345}");
            return;
        }
        0x1FF3 | 0x1FFC => {
            destino.push('\u{1FFC}');
            return;
        }
        0x1FF4 => {
            destino.push_str("\u{038F}\u{0345}");
            return;
        }
        0x1FF7 => {
            destino.push_str("\u{03A9}\u{0342}\u{0345}");
            return;
        }
        _ => {}
    }

    let mut upper = ch.to_uppercase();
    if let Some(primeiro) = upper.next() {
        destino.push(primeiro);
        for resto in upper {
            empurrar_lower(resto, destino);
        }
    }
}

fn capitalize_python(texto: &str) -> String {
    let mut chars = texto.chars();
    let Some(primeiro) = chars.next() else {
        return String::new();
    };
    let mut out = String::with_capacity(texto.len());
    empurrar_title_python(primeiro, &mut out);
    for ch in chars {
        empurrar_lower(ch, &mut out);
    }
    out
}

/// Linhas `"[3] Chrome — título (ativa)"` e `"[7] título (janela 3)"`.
/// Janelas com `elevated` incluem o estado `"administrador"`.
pub fn describe(windows: &[WindowInfo], tabs: &[TabInfo]) -> (String, String) {
    let mut window_lines = Vec::with_capacity(windows.len());
    for item in windows {
        let mut estados: [&str; 2] = [""; 2];
        let mut qtd = 0usize;
        if item.active {
            estados[qtd] = "ativa";
            qtd += 1;
        } else if item.minimized {
            estados[qtd] = "minimizada";
            qtd += 1;
        }
        if item.elevated {
            estados[qtd] = "administrador";
            qtd += 1;
        }

        let app = friendly(&item.app);
        let title = texto::clean_janelas(&item.title, 80);
        let linha = match qtd {
            0 => format!("[{}] {app} — {title}", item.id),
            1 => format!("[{}] {app} — {title} ({})", item.id, estados[0]),
            _ => format!(
                "[{}] {app} — {title} ({}, {})",
                item.id, estados[0], estados[1]
            ),
        };
        window_lines.push(linha);
    }

    let mut tab_lines = Vec::with_capacity(tabs.len());
    for tab in tabs {
        let title = texto::clean_janelas(&tab.title, 80);
        let ativa = if tab.active { ", ativa" } else { "" };
        tab_lines.push(format!(
            "[{}] {title} (janela {}{ativa})",
            tab.id, tab.window_id
        ));
    }

    (window_lines.join("\n"), tab_lines.join("\n"))
}

/// Regras de `open_url`: `http`/`https`, tem host, sem `usuário:senha@`, até 2048 caracteres,
/// sem barra invertida, sem espaço nem caractere não imprimível.
pub fn valid_url(url: &str) -> bool {
    if url.chars().count() > 2048 || url.contains('\\') {
        return false;
    }
    if url
        .chars()
        .any(|ch| unicode_tabela::is_space(ch) || !unicode_tabela::is_printable(ch))
    {
        return false;
    }

    let Some(colon) = url.find(':') else {
        return false;
    };
    let scheme = &url[..colon];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }

    let rest = &url[colon + 1..];
    let Some(after_slashes) = rest.strip_prefix("//") else {
        return false;
    };

    let netloc_end = after_slashes
        .find(['/', '?', '#'])
        .unwrap_or(after_slashes.len());
    let netloc = &after_slashes[..netloc_end];
    if netloc.is_empty() || netloc.contains('@') {
        return false;
    }

    if !check_netloc_nfkc(netloc) {
        return false;
    }

    let has_open = netloc.contains('[');
    let has_close = netloc.contains(']');
    if has_open != has_close {
        return false;
    }
    if has_open {
        return check_bracketed_netloc(netloc);
    }

    let hostname = netloc.split(':').next().unwrap_or("");
    !hostname.is_empty()
}

fn check_netloc_nfkc(netloc: &str) -> bool {
    if netloc.is_ascii() {
        return true;
    }
    let sem_delims: String = netloc
        .chars()
        .filter(|&c| !matches!(c, '@' | ':' | '#' | '?'))
        .collect();
    let normalizado = texto::nfkc(&sem_delims);
    if normalizado == sem_delims {
        return true;
    }
    !normalizado
        .chars()
        .any(|c| matches!(c, '/' | '?' | '#' | '@' | ':'))
}

fn check_bracketed_netloc(netloc: &str) -> bool {
    let Some((before, bracketed)) = netloc.split_once('[') else {
        return false;
    };
    if !before.is_empty() {
        return false;
    }
    let Some((hostname, after)) = bracketed.split_once(']') else {
        return false;
    };
    if !after.is_empty() && !after.starts_with(':') {
        return false;
    }
    if hostname.is_empty() {
        return false;
    }
    check_bracketed_host(hostname)
}

fn check_bracketed_host(hostname: &str) -> bool {
    if let Some(resto) = hostname.strip_prefix('v') {
        let Some((hex, tail)) = resto.split_once('.') else {
            return false;
        };
        return !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) && !tail.is_empty();
    }

    let addr = match hostname.split_once('%') {
        Some((ip, scope)) => {
            if scope.is_empty() || scope.contains('%') {
                return false;
            }
            ip
        }
        None => hostname,
    };
    addr.parse::<Ipv6Addr>().is_ok()
}
