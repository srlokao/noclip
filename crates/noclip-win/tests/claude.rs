#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Picture, Turn},
    quadro::base64,
};
use noclip_win::claude::Claude;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::CloseHandle,
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{GetCurrentProcess, GetProcessHandleCount},
    },
};

fn exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let out = Command::new("cargo")
            .args([
                "build",
                "-p",
                "noclip-win",
                "--example",
                "claude_falso",
                "--locked",
                "--message-format=json",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v["target"]["name"] == "claude_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into()
    })
}

fn pasta(caso: &str) -> PathBuf {
    exe().parent().unwrap().join("roteiros").join(caso)
}

fn abrir(caso: &str) -> Result<Claude, ModelError> {
    let mut cfg = Config::default();
    if caso.starts_with("haiku") {
        cfg.agent_model = "haiku".into();
    }
    if caso == "haiku_medium" {
        cfg.agent_effort = "medium".into();
    }
    cfg.max_turns_per_session = 1;
    Claude::connect(exe(), &cfg, &pasta(caso), &Cancelamento::novo())
}

fn turn(prompt: &str) -> Turn<'_> {
    Turn {
        prompt,
        image: None,
        audio: None,
    }
}

fn ask(a: &mut Claude, s: &str) -> Result<String, ModelError> {
    a.ask(turn(s), &Cancelamento::novo())
}

fn tarefa(a: &mut Claude) {
    a.begin_task(&Cancelamento::novo()).unwrap()
}

fn esperar(mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(5))
    }
}

#[test]
fn test_connect_auth_and_prewarm() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(a.label(), "Claude Sonnet 5.6  ·  low");
    assert!(!a.accepts_audio());
    assert!(a.alive());
    assert!(ask(&mut a, "args").unwrap().ends_with("low"));
}

#[test]
fn test_haiku_omits_effort_flag() {
    let mut a = abrir("haiku").unwrap();
    assert_eq!(a.label(), "Claude Haiku");
    assert!(!ask(&mut a, "args").unwrap().contains("--effort"));

    let mut a = abrir("haiku_medium").unwrap();
    assert!(ask(&mut a, "args").unwrap().ends_with("medium"));
}

#[test]
fn test_connect_rejects_logged_out() {
    for caso in ["fora", "invalido"] {
        assert!(
            matches!(abrir(caso),Err(ModelError::Login(s)) if s == "Entre na sua conta do Claude e tente de novo.")
        )
    }
    assert!(matches!(
        Claude::connect(
            &pasta("ausente.exe"),
            &Config::default(),
            &pasta("normal"),
            &Cancelamento::novo()
        ),
        Err(ModelError::Gone(_))
    ));
}

#[test]
fn quedas() {
    let mut a = abrir("antes").unwrap();
    esperar(|| !a.alive());
    assert!(matches!(ask(&mut a, "x"), Err(ModelError::Gone(_))));
    let mut a = abrir("normal").unwrap();
    assert!(matches!(ask(&mut a, "durante"), Err(ModelError::Gone(_))));
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "depois").unwrap(), "depois");
    esperar(|| !a.alive());
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "nova").unwrap(), "nova");
}

#[test]
fn test_plan_image_dedup_usage_and_errors() {
    let mut a = abrir("normal").unwrap();
    let foto = Picture {
        mime: "image/png",
        bytes: (0..3 * 1024 * 1024).map(|i| i as u8).collect(),
    };
    let texto = format!("foto{}", "áçõ".repeat(10000));
    let r = a
        .ask(
            Turn {
                image: Some(&foto),
                ..turn(&texto)
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let msg: Value = serde_json::from_str(&r).unwrap();
    assert!(
        msg == json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":texto},{"type":"image","source":{"type":"base64","media_type":"image/png","data":base64(&foto.bytes)}}]}})
    );
    assert_eq!(a.turns(), 1);
    assert_eq!(
        a.last_usage(),
        &[("input_tokens", 2), ("cache_read_input_tokens", 100)]
    );
    assert_eq!(ask(&mut a, "texto").unwrap(), "ab");
    assert_eq!(a.label(), "Claude Sonnet 5.6  ·  low");
    assert!(a.last_usage().is_empty());
    for s in ["tool", "erro comum", "erro 14291", "erro logins"] {
        assert!(matches!(ask(&mut a, s), Err(ModelError::Retry(_))))
    }
    for s in [
        "429",
        "RATE_LIMIT",
        "out of extra credits",
        "quota",
        "usage limit",
        "overloaded",
        "hit your limit",
        "limit reached",
        "out of usage",
    ] {
        assert!(
            matches!(ask(&mut a,&format!("erro {s}")),Err(ModelError::Gone(m)) if m.starts_with("A cota"))
        )
    }
    for s in [
        "401",
        "LOGIN",
        "unauthenticated",
        "unauthorized",
        "not logged in",
        "authentication",
    ] {
        assert!(
            matches!(ask(&mut a,&format!("erro {s}")),Err(ModelError::Login(m)) if m == "Entre na sua conta do Claude e tente de novo.")
        )
    }
    assert_eq!(a.turns(), 2);
}

#[test]
fn test_rate_limit_event_raises_agent_gone_with_reset_time() {
    let mut a = abrir("normal").unwrap();
    // A hora certa é comparada com o Python em `referencia_python`.
    let Err(ModelError::Gone(m)) = ask(&mut a, "hora") else {
        panic!("esperava a cota esgotada");
    };
    let resto = m
        .strip_prefix("A cota do Claude acabou e volta às ")
        .unwrap();
    let (h, min) = resto
        .strip_suffix(". Dá para trocar de IA no menu.")
        .unwrap()
        .split_once(':')
        .unwrap();
    assert!(h.len() == 2 && h.parse::<u8>().unwrap() < 24);
    assert!(min.len() == 2 && min.parse::<u8>().unwrap() < 60);
    assert!(
        matches!(ask(&mut a,"cota"),Err(ModelError::Gone(m)) if m=="A cota do Claude acabou. Dá para trocar de IA no menu.")
    );
}

#[test]
fn test_rotation_uses_warm_and_cancel_recovers() {
    let mut a = abrir("normal").unwrap();
    for warm in [false, true] {
        let id = ask(&mut a, "pid").unwrap();
        if warm {
            for _ in 0..10 {
                a.warm()
            }
        }
        tarefa(&mut a);
        assert_eq!(a.turns(), 0);
        assert_ne!(ask(&mut a, "pid").unwrap(), id);
    }
    let mut a = Claude::connect(
        exe(),
        &Config::default(),
        &pasta("normal"),
        &Cancelamento::novo(),
    )
    .unwrap();
    let pid = ask(&mut a, "pid").unwrap();
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "pid").unwrap(), pid);
    for i in 0..200 {
        let c = Cancelamento::novo();
        let cc = c.clone();
        let inicio = Instant::now();
        let t = match i % 3 {
            0 => {
                c.cancelar();
                None
            }
            n => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(if n == 1 { 5 } else { 12 }));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
        };
        let r = a.ask(turn(if i % 3 == 2 { "corrida" } else { "lento" }), &c);
        let fim = Instant::now();
        let quando = t.map(|t| t.join().unwrap()).unwrap_or(inicio);
        assert!(fim.saturating_duration_since(quando) <= Duration::from_millis(50));
        if r == Err(ModelError::Cancelled) {
            assert!(!a.alive())
        } else {
            assert_eq!(i % 3, 2);
            assert!(r.is_ok() && fim <= quando + Duration::from_millis(1))
        }
        tarefa(&mut a);
        let s = i.to_string();
        assert!(ask(&mut a, &s).unwrap() == s);
    }
}

fn filhos() -> Vec<u32> {
    let mut ids = vec![];
    // SAFETY: a estrutura tem o tamanho exigido, snapshot válido fechado uma vez.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).unwrap();
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e);
        while ok.is_ok() {
            if e.th32ParentProcessID == std::process::id()
                && String::from_utf16_lossy(&e.szExeFile).starts_with("claude_falso.exe")
            {
                ids.push(e.th32ProcessID)
            }
            ok = Process32NextW(snap, &mut e)
        }
        CloseHandle(snap).unwrap();
    }
    ids
}

fn handles() -> u32 {
    let mut n = 0;
    // SAFETY: pseudo-handle do processo atual e saída válida.
    unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() }
    n
}

#[test]
fn ciclos() {
    if std::env::var_os("NOCLIP_TESTE_CICLOS_CLAUDE").is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "ciclos"])
                .env("NOCLIP_TESTE_CICLOS_CLAUDE", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let mut a = abrir("normal").unwrap();
    let id = ask(&mut a, "pid").unwrap().parse::<u32>().unwrap();
    a.warm();
    esperar(|| filhos().len() == 2);
    let pronta = filhos().into_iter().find(|p| *p != id).unwrap();
    for _ in 0..20 {
        a.warm()
    }
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "pid").unwrap(), pronta.to_string());
    drop(a);
    esperar(|| filhos().is_empty());
    let n = handles();
    for _ in 0..50 {
        let mut a = abrir("normal").unwrap();
        assert!(ask(&mut a, "ok").unwrap() == "ok");
        drop(a);
        esperar(|| filhos().is_empty())
    }
    esperar(|| handles() <= n)
}
