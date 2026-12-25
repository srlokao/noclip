#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::contrato::{TabInfo, WindowInfo};
use noclip_core::descrever::{describe, friendly, valid_url};

fn janela(
    id: u32,
    hwnd: isize,
    title: &str,
    app: &str,
    minimized: bool,
    active: bool,
    elevated: bool,
) -> WindowInfo {
    WindowInfo {
        id,
        hwnd,
        pid: 1,
        title: title.to_owned(),
        app: app.to_owned(),
        minimized,
        active,
        rect: None,
        elevated,
    }
}

#[test]
fn describe_linhas_iguais_ao_python() {
    let longo = "x".repeat(200);
    let windows = vec![
        janela(3, 1, "Vídeo\n do  dia", "chrome.exe", false, true, false),
        janela(4, 2, &longo, "winword.exe", true, false, false),
        janela(5, 3, "Calc", "", false, false, false),
    ];
    let tabs = vec![
        TabInfo {
            id: 7,
            window_id: 3,
            title: "Notícias".to_owned(),
            active: false,
        },
        TabInfo {
            id: 8,
            window_id: 3,
            title: "Vídeo".to_owned(),
            active: true,
        },
    ];

    let (window_text, tab_text) = describe(&windows, &tabs);
    let w_lines: Vec<&str> = window_text.lines().collect();
    let t_lines: Vec<&str> = tab_text.lines().collect();

    assert_eq!(
        w_lines,
        vec![
            "[3] Chrome — Vídeo do dia (ativa)".to_owned(),
            format!("[4] Word — {} (minimizada)", "x".repeat(80)),
            "[5] Aplicativo — Calc".to_owned(),
        ]
    );
    assert_eq!(
        t_lines,
        vec!["[7] Notícias (janela 3)", "[8] Vídeo (janela 3, ativa)"]
    );
}

#[test]
fn describe_com_elevated_inclui_administrador() {
    let windows = vec![
        janela(1, 10, "Terminal", "windowsterminal.exe", false, true, true),
        janela(2, 11, "Editor", "notepad.exe", true, false, true),
        janela(3, 12, "Painel", "mmc.exe", false, false, true),
    ];
    let (window_text, tab_text) = describe(&windows, &[]);
    assert_eq!(tab_text, "");
    assert_eq!(
        window_text.lines().collect::<Vec<_>>(),
        vec![
            "[1] Terminal — Terminal (ativa, administrador)",
            "[2] Bloco de Notas — Editor (minimizada, administrador)",
            "[3] Mmc — Painel (administrador)",
        ]
    );
}

#[test]
fn friendly_tabela_e_fallback() {
    assert_eq!(friendly("chrome.exe"), "Chrome");
    assert_eq!(friendly("msedge.exe"), "Edge");
    assert_eq!(friendly("explorer.exe"), "Explorador de Arquivos");
    assert_eq!(friendly("code.exe"), "VS Code");
    assert_eq!(friendly("windowsterminal.exe"), "Terminal");
    assert_eq!(friendly("winword.exe"), "Word");
    assert_eq!(friendly("powerpnt.exe"), "PowerPoint");
    assert_eq!(friendly("systemsettings.exe"), "Configurações");
    assert_eq!(friendly("notepad.exe"), "Bloco de Notas");
    assert_eq!(friendly("spotify.exe"), "Spotify");
    assert_eq!(friendly("MyApp.exe"), "Myapp");
    assert_eq!(friendly(".exe"), "Aplicativo");
    assert_eq!(friendly(""), "Aplicativo");
    assert_eq!(friendly("ábaco.exe"), "Ábaco");
}

#[test]
fn valid_url_aceita_enderecos_web() {
    for url in [
        "https://youtube.com/results?search_query=lo-fi",
        "HTTP://exemplo.com.br/a%20b#c",
        "https://[::1]:8080/teste",
        "http://[fe80::1%eth0]/a",
        "https://[v1.fe80]/a",
    ] {
        assert!(valid_url(url), "esperava aceitar {url}");
    }
}

#[test]
fn valid_url_recusa_todo_o_resto() {
    let longa = format!("https://x.com/{}", "a".repeat(3000));
    let exatamente_2048 = format!("https://x.com/{}", "a".repeat(2048 - 14));
    let passa_2048 = format!("https://x.com/{}", "a".repeat(2049 - 14));
    assert!(valid_url(&exatamente_2048));
    assert!(!valid_url(&passa_2048));

    for url in [
        "file:///C:/Windows",
        "javascript:alert(1)",
        "ftp://x.com",
        "mailto:a@b.com",
        "youtube.com",
        "C:\\Windows\\notepad.exe",
        "\\\\servidor\\pasta",
        "https://user:senha@x.com",
        "https://user@x.com",
        "https://x.com\\@mal.com",
        "https://x.com/a b",
        "https://x.com/\n",
        "https://",
        "http://[",
        "http://[127.0.0.1]/",
        "http://a[::1]/",
        "http://[::1]abc/",
        "https://\u{2100}.com",
        &longa,
        "",
    ] {
        assert!(!valid_url(url), "esperava recusar {url}");
    }
}
