#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use noclip_win::programas::{
    AbridorAlvo, LeitorCatalogo, Programas, alvo_permitido_do_disco, entradas_ou_atalhos,
};

/// Folgado: confirmar a gravação no disco pode levar segundos com o PC ocupado.
const PRAZO_DISCO: Duration = Duration::from_secs(30);

fn pasta_temp(nome: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join("noclip_janelas_31").join(format!(
        "test_programas_{nome}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn catalog_fixture() -> Vec<(String, String)> {
    vec![
        ("Google Chrome", "shell:AppsFolder\\Chrome"),
        ("Microsoft Edge", "shell:AppsFolder\\MSEdge"),
        (
            "Bloco de Notas",
            "shell:AppsFolder\\{1AC14E77}\\notepad.exe",
        ),
        (
            "Notepad++",
            "shell:AppsFolder\\{6D809377}\\Notepad++\\notepad++.exe",
        ),
        (
            "Calculadora",
            "shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        ),
        ("Spotify", "shell:AppsFolder\\Spotify"),
        (
            "Visual Studio Code",
            "shell:AppsFolder\\Microsoft.VisualStudioCode",
        ),
        (
            "Configurações",
            "shell:AppsFolder\\windows.immersivecontrolpanel",
        ),
        ("Uninstall Spotify", "shell:AppsFolder\\unins000.exe"),
        ("Desinstalar Jogo", "shell:AppsFolder\\jogo"),
        ("Desinstalação do Driver", "shell:AppsFolder\\driver"),
        ("Limpar Editor", "C:\\Programas\\Editor\\unins000.exe"),
        ("spotify", "shell:AppsFolder\\duplicado"),
    ]
    .into_iter()
    .map(|(n, t)| (n.to_owned(), t.to_owned()))
    .collect()
}

fn criar_programas(dir: PathBuf, leitor: LeitorCatalogo) -> (Programas, Arc<Mutex<Vec<String>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let opened_cl = Arc::clone(&opened);
    let opener: AbridorAlvo = Arc::new(move |target: &str| {
        opened_cl.lock().unwrap().push(target.to_owned());
        Ok(())
    });
    let prog = Programas::with_hooks(dir, vec![], leitor, opener);
    (prog, opened)
}

#[test]
fn apps_matching_and_names() {
    let dir = pasta_temp("matching");
    let (prog, _) = criar_programas(dir.clone(), Arc::new(catalog_fixture));

    let cases = [
        ("spotify", Some("Spotify")),
        ("SPOTIFY", Some("Spotify")),
        ("configuracoes", Some("Configurações")),
        ("bloco", Some("Bloco de Notas")),
        ("bloco de notas", Some("Bloco de Notas")),
        ("notepad", Some("Bloco de Notas")),
        ("notepad++", Some("Notepad++")),
        ("chrome", Some("Google Chrome")),
        ("edge", Some("Microsoft Edge")),
        ("calc", Some("Calculadora")),
        ("studio code", Some("Visual Studio Code")),
        ("spotfy", Some("Spotify")),
        ("uninstall spotify", None),
        ("jogo", None),
        ("driver", None),
        ("limpar editor", None),
        ("xyz", None),
        ("", None),
        ("C:\\Windows\\System32\\cmd.exe", None),
    ];

    for (query, expected) in cases {
        assert_eq!(prog.find_app(query).as_deref(), expected, "query={query}");
    }

    let names = prog.app_names(None);
    assert!(names.contains(&"Spotify".to_owned()));
    assert_eq!(names.len(), 8);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn apps_open_only_uses_catalog_targets() {
    let dir = pasta_temp("open_targets");
    let (prog, opened) = criar_programas(dir.clone(), Arc::new(catalog_fixture));

    assert_eq!(prog.open_app("calc").as_deref(), Some("Calculadora"));
    assert_eq!(prog.open_app("cmd /c del *"), None);
    assert_eq!(prog.open_app("shell:AppsFolder\\Spotify"), None);
    assert_eq!(
        *opened.lock().unwrap(),
        vec!["shell:AppsFolder\\Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".to_owned()]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn apps_open_failure() {
    let dir = pasta_temp("open_fail");
    let opener: AbridorAlvo = Arc::new(|_| Err(io::Error::other("sem app")));
    let prog = Programas::with_hooks(dir.clone(), vec![], Arc::new(catalog_fixture), opener);
    assert_eq!(prog.open_app("spotify"), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn apps_start_menu_fallback() {
    let dir = pasta_temp("fallback");
    let menu = dir.join("menu");
    fs::create_dir_all(menu.join("Sub")).unwrap();
    for nome in ["beta.lnk", "Alfa.LNK", "leia.txt", "Sub/Só atalho.lnk"] {
        fs::write(menu.join(nome), b"").unwrap();
    }
    let raizes = vec![menu.clone(), dir.join("nao_existe")];

    let nomes: Vec<String> = entradas_ou_atalhos(Vec::new(), &raizes)
        .into_iter()
        .map(|(nome, _)| nome)
        .collect();
    assert_eq!(nomes, ["Alfa", "beta", "Só atalho"]);

    let do_shell = vec![("App".to_owned(), "shell:AppsFolder\\App".to_owned())];
    assert_eq!(entradas_ou_atalhos(do_shell.clone(), &raizes), do_shell);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn apps_load_runs_in_its_own_thread() {
    let dir = pasta_temp("thread");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_cl = Arc::clone(&seen);
    let leitor: LeitorCatalogo = Arc::new(move || {
        seen_cl
            .lock()
            .unwrap()
            .push(std::thread::current().name().unwrap_or("").to_owned());
        std::thread::sleep(Duration::from_millis(180));
        vec![("Lento".to_owned(), "shell:AppsFolder\\x".to_owned())]
    });
    let (prog, _) = criar_programas(dir.clone(), leitor);

    let started = Instant::now();
    prog.load_apps();
    prog.load_apps();
    assert!(started.elapsed() < Duration::from_millis(100));
    assert!(prog.app_names(Some(Duration::from_millis(10))).is_empty());
    assert_eq!(prog.app_names(None), vec!["Lento".to_owned()]);
    assert_eq!(*seen.lock().unwrap(), vec!["NoclipApps".to_owned()]);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn open_url_accepts_web_and_refuses_rest() {
    let dir = pasta_temp("urls");
    let (prog, opened) = criar_programas(dir.clone(), Arc::new(Vec::new));

    for url in [
        "https://youtube.com/results?search_query=lo-fi",
        "HTTP://exemplo.com.br/a%20b#c",
    ] {
        assert!(prog.open_url(url), "url={url}");
    }
    assert_eq!(opened.lock().unwrap().len(), 2);

    let longa = format!("https://x.com/{}", "a".repeat(3000));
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
        &longa,
        "",
    ] {
        assert!(!prog.open_url(url), "url={url}");
    }
    assert_eq!(opened.lock().unwrap().len(), 2);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn programas_json_ausente_cortado_e_outra_versao() {
    let dir = pasta_temp("cache_invalidos");
    let arquivo = dir.join("programas.json");

    // 1) Ausente: ignora sem erro e carrega do leitor
    let (prog, _) = criar_programas(dir.clone(), Arc::new(catalog_fixture));
    assert_eq!(prog.find_app("spotify").as_deref(), Some("Spotify"));
    assert!(prog.wait_background(PRAZO_DISCO));
    assert!(arquivo.exists());

    // Lista igual à guardada: nada é gravado de novo.
    let antes = fs::metadata(&arquivo).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(30));
    let (igual, _) = criar_programas(dir.clone(), Arc::new(catalog_fixture));
    igual.load_apps();
    assert!(igual.wait_background(PRAZO_DISCO));
    assert_eq!(fs::metadata(&arquivo).unwrap().modified().unwrap(), antes);

    // 2) Cortado / JSON quebrado: ignora sem erro
    fs::write(
        &arquivo,
        r#"{"versao": 1, "itens": [["Spotify", "shell:Apps"#,
    )
    .unwrap();
    let (prog2, _) = criar_programas(
        dir.clone(),
        Arc::new(|| vec![("Novo".to_owned(), "shell:AppsFolder\\Novo".to_owned())]),
    );
    assert_eq!(prog2.app_names(None), vec!["Novo".to_owned()]);
    assert!(prog2.wait_background(PRAZO_DISCO));

    // 3) Outra versão: ignora sem erro
    fs::write(
        &arquivo,
        r#"{"versao": 99, "itens": [["Antigo", "shell:AppsFolder\\Antigo"]]}"#,
    )
    .unwrap();
    let (prog3, _) = criar_programas(
        dir.clone(),
        Arc::new(|| vec![("Atual".to_owned(), "shell:AppsFolder\\Atual".to_owned())]),
    );
    assert_eq!(prog3.app_names(None), vec!["Atual".to_owned()]);
    assert!(prog3.wait_background(PRAZO_DISCO));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn programas_json_vale_na_hora_e_preserva_se_leitura_falhar_ou_vier_vazia() {
    let dir = pasta_temp("cache_imediato");
    let arquivo = dir.join("programas.json");
    fs::write(
        &arquivo,
        r#"{"versao": 1, "itens": [["Guardado", "shell:AppsFolder\\Guardado"]]}"#,
    )
    .unwrap();

    // Leitura demora e vem vazia: lista guardada vale na hora e continua valendo depois.
    let (prog, _) = criar_programas(
        dir.clone(),
        Arc::new(|| {
            std::thread::sleep(Duration::from_millis(80));
            Vec::new()
        }),
    );
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["Guardado".to_owned()]
    );
    prog.load_apps();
    assert!(prog.wait_background(PRAZO_DISCO));
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["Guardado".to_owned()]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn programas_json_atualiza_em_segundo_plano() {
    let dir = pasta_temp("cache_atualiza");
    let arquivo = dir.join("programas.json");
    fs::write(
        &arquivo,
        r#"{"versao": 1, "itens": [["Guardado", "shell:AppsFolder\\Guardado"]]}"#,
    )
    .unwrap();

    let (prog, _) = criar_programas(
        dir.clone(),
        Arc::new(|| {
            vec![(
                "Atualizado".to_owned(),
                "shell:AppsFolder\\Atualizado".to_owned(),
            )]
        }),
    );
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["Guardado".to_owned()]
    );
    prog.load_apps();
    assert!(prog.wait_background(PRAZO_DISCO));
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["Atualizado".to_owned()]
    );
    let salvo = fs::read_to_string(&arquivo).unwrap();
    assert!(salvo.contains("Atualizado"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn programas_json_filtra_alvos_maliciosos() {
    let dir = pasta_temp("malicioso");
    let arquivo = dir.join("programas.json");
    let raizes = vec![
        PathBuf::from(r"C:\Users\Teste\AppData\Roaming\Microsoft\Windows\Start Menu\Programs"),
        PathBuf::from(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs"),
    ];

    assert!(alvo_permitido_do_disco("shell:AppsFolder\\Chrome", &raizes));
    assert!(alvo_permitido_do_disco(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Acessórios\Bloco.lnk",
        &raizes
    ));
    assert!(!alvo_permitido_do_disco("shell:AppsFolder\\", &raizes));
    assert!(!alvo_permitido_do_disco(
        r"C:\Windows\System32\cmd.exe",
        &raizes
    ));
    assert!(!alvo_permitido_do_disco(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\..\evil.lnk",
        &raizes
    ));
    assert!(!alvo_permitido_do_disco(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\ProgramsMal\evil.lnk",
        &raizes
    ));
    assert!(!alvo_permitido_do_disco(
        r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\evil.exe",
        &raizes
    ));
    assert!(!alvo_permitido_do_disco("shell:AppsFolder\\ok\n", &raizes));

    fs::write(
        &arquivo,
        r#"{
            "versao": 1,
            "itens": [
                ["BomApp", "shell:AppsFolder\\BomApp"],
                ["BomAtalho", "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\Sub\\Bom.lnk"],
                ["CmdMal", "C:\\Windows\\System32\\cmd.exe"],
                ["Traversal", "C:\\ProgramData\\Microsoft\\Windows\\Start Menu\\Programs\\..\\x.lnk"],
                ["Vazio", "shell:AppsFolder\\"],
                ["Fora", "C:\\Temp\\fora.lnk"]
            ]
        }"#,
    )
    .unwrap();

    let opener: AbridorAlvo = Arc::new(|_| Ok(()));
    let prog = Programas::with_hooks(dir.clone(), raizes, Arc::new(Vec::new), opener);
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["BomApp".to_owned(), "BomAtalho".to_owned()]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn programas_json_gravacao_que_falha_nao_estraga_arquivo_nem_deixa_tmp() {
    let dir = pasta_temp("gravacao_falha");
    let arquivo = dir.join("programas.json");
    let original = r#"{"versao": 1, "itens": [["Original", "shell:AppsFolder\\Original"]]}"#;
    fs::write(&arquivo, original).unwrap();

    let perms_orig = fs::metadata(&arquivo).unwrap().permissions();
    let mut perms = perms_orig.clone();
    perms.set_readonly(true);
    fs::set_permissions(&arquivo, perms).unwrap();

    let (prog, _) = criar_programas(
        dir.clone(),
        Arc::new(|| vec![("Novo".to_owned(), "shell:AppsFolder\\Novo".to_owned())]),
    );
    prog.load_apps();
    assert!(prog.wait_background(PRAZO_DISCO));
    // Em memória o novo catálogo vale mesmo se a gravação falhou.
    assert_eq!(
        prog.app_names(Some(Duration::ZERO)),
        vec!["Novo".to_owned()]
    );

    fs::set_permissions(&arquivo, perms_orig).unwrap();
    assert_eq!(fs::read_to_string(&arquivo).unwrap(), original);

    let sobras: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(sobras.is_empty());

    let _ = fs::remove_dir_all(&dir);
}
