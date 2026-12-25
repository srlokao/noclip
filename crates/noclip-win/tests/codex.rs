#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Picture, Turn},
    quadro::base64,
};
use noclip_win::codex::Codex;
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
                "codex_falso",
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
            .find(|v| v["target"]["name"] == "codex_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into()
    })
}

fn pasta(caso: &str) -> PathBuf {
    exe().parent().unwrap().join("roteiros_codex").join(caso)
}

fn abrir(caso: &str) -> Result<Codex, ModelError> {
    let mut cfg = Config::default();
    cfg.agent_effort = "low".into();
    Codex::connect(exe(), &cfg, &pasta(caso), &Cancelamento::novo())
}

fn turn(prompt: &str) -> Turn<'_> {
    Turn {
        prompt,
        image: None,
        audio: None,
    }
}

fn ask(a: &mut Codex, s: &str) -> Result<String, ModelError> {
    a.ask(turn(s), &Cancelamento::novo())
}

fn tarefa(a: &mut Codex) {
    a.begin_task(&Cancelamento::novo()).unwrap()
}

fn esperar(mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn test_connect_plan_image_quota_approval_and_cancel() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(a.label(), "Codex  ·  gpt-6.3-astra  ·  low");
    assert!(!a.accepts_audio());
    assert!(a.alive());
    assert_eq!(a.turns(), 0);
    a.warm();

    let img = Picture {
        mime: "image/jpeg",
        bytes: vec![0, 1, 2],
    };
    let r = a
        .ask(
            Turn {
                image: Some(&img),
                ..turn("foto")
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let params: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(
        params["input"][1],
        json!({"type": "image", "url": format!("data:image/jpeg;base64,{}", base64(&img.bytes))})
    );
    assert_eq!(
        a.last_usage(),
        &[
            ("inputTokens", 10),
            ("outputTokens", 5),
            ("totalTokens", 15),
            ("cachedInputTokens", 3),
        ]
    );
    assert_eq!(a.turns(), 1);

    // Pedido de permissão do servidor recebe -32601 e descarta a proposta.
    assert_eq!(
        ask(&mut a, "permissao"),
        Err(ModelError::Retry(
            "O Codex tentou pedir uma permissão. A proposta foi descartada.".into()
        ))
    );
    assert_eq!(ask(&mut a, "ultimo_negado").unwrap(), "99:-32601");

    // Cota via status failed.
    assert_eq!(
        ask(&mut a, "fail You hit your usage limit"),
        Err(ModelError::Gone(
            "A cota do Codex acabou. Dá para trocar de IA no menu.".into()
        ))
    );

    // Cancelar durante turno envia turn/interrupt.
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cc.cancelar();
    });
    assert_eq!(a.ask(turn("lento"), &c), Err(ModelError::Cancelled));
    t.join().unwrap();
    assert!(a.alive());
    let intr = ask(&mut a, "ultimo_interrupt").unwrap();
    assert!(intr.starts_with("th-1:turn-"), "esperava interrupt: {intr}");
}

#[test]
fn quedas_e_recuperacao() {
    // Programa que não abre.
    assert!(matches!(
        Codex::connect(
            &pasta("ausente.exe"),
            &Config::default(),
            &pasta("normal"),
            &Cancelamento::novo()
        ),
        Err(ModelError::Gone(_))
    ));

    // Cai durante initialize.
    assert!(matches!(abrir("cai_init"), Err(ModelError::Gone(_))));

    // Cai antes do ask.
    let mut a = abrir("antes").unwrap();
    esperar(|| !a.alive());
    assert!(matches!(ask(&mut a, "x"), Err(ModelError::Gone(_))));

    // Cai durante o ask, volta no begin_task seguinte.
    let mut a = abrir("normal").unwrap();
    let pid1 = ask(&mut a, "id_sessao").unwrap();
    assert!(matches!(ask(&mut a, "durante"), Err(ModelError::Gone(_))));
    esperar(|| !a.alive());
    tarefa(&mut a);
    assert!(a.alive());
    let pid2 = ask(&mut a, "id_sessao").unwrap();
    assert_ne!(pid1.split(':').next(), pid2.split(':').next());

    // Cai depois da resposta, volta no begin_task seguinte.
    assert_eq!(ask(&mut a, "depois").unwrap(), "depois");
    esperar(|| !a.alive());
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "nova").unwrap(), "nova");
}

#[test]
fn erros_protocolo_ruido_e_sem_id() {
    // Erros em connect: nunca vaza texto do servidor.
    assert_eq!(
        abrir("rpc_init_erro").unwrap_err(),
        ModelError::Gone("O agente Codex foi encerrado. Conecte de novo.".into())
    );
    assert_eq!(
        abrir("rpc_init_cota").unwrap_err(),
        ModelError::Gone("A cota do Codex acabou. Dá para trocar de IA no menu.".into())
    );
    assert_eq!(
        abrir("rpc_init_login").unwrap_err(),
        ModelError::Login("Entre na sua conta do Codex e tente de novo.".into())
    );
    assert_eq!(
        abrir("thread_sem_id").unwrap_err(),
        ModelError::Gone("Codex não devolveu o ID da sessão.".into())
    );

    // thread/start sem id no segundo thread (após limite).
    let mut cfg = Config::default();
    cfg.max_turns_per_session = 1;
    let mut a2 = Codex::connect(
        exe(),
        &cfg,
        &pasta("thread_sem_id_2"),
        &Cancelamento::novo(),
    )
    .unwrap();
    assert_eq!(ask(&mut a2, "ok").unwrap(), "ok");
    assert_eq!(
        a2.begin_task(&Cancelamento::novo()),
        Err(ModelError::Retry(
            "Codex não devolveu o ID da sessão.".into()
        ))
    );

    let mut a = abrir("normal").unwrap();

    // Ruído: linha inválida, evento desconhecido, id antigo, mensagens de outro turnId.
    assert_eq!(ask(&mut a, "ruido").unwrap(), "parte");
    assert_eq!(
        a.last_usage(),
        &[
            ("inputTokens", 10),
            ("outputTokens", 5),
            ("totalTokens", 15)
        ]
    );

    // O turno inteiro chega antes da resposta de `turn/start`; um pedido de permissão também.
    assert_eq!(ask(&mut a, "adiantada").unwrap(), "cedo");
    assert!(
        matches!(ask(&mut a, "adiantado"), Err(ModelError::Retry(m)) if m.contains("permissão"))
    );
    assert_eq!(ask(&mut a, "ultimo_negado").unwrap(), "98:-32601");

    // Cota e login por erro JSON-RPC e por failed.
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
        assert_eq!(
            ask(&mut a, &format!("rpc {s}")),
            Err(ModelError::Gone(
                "A cota do Codex acabou. Dá para trocar de IA no menu.".into()
            ))
        );
        assert_eq!(
            ask(&mut a, &format!("fail {s}")),
            Err(ModelError::Gone(
                "A cota do Codex acabou. Dá para trocar de IA no menu.".into()
            ))
        );
    }
    for s in [
        "401",
        "LOGIN",
        "unauthenticated",
        "unauthorized",
        "not logged in",
        "authentication",
    ] {
        assert_eq!(
            ask(&mut a, &format!("rpc {s}")),
            Err(ModelError::Login(
                "Entre na sua conta do Codex e tente de novo.".into()
            ))
        );
        assert_eq!(
            ask(&mut a, &format!("fail {s}")),
            Err(ModelError::Login(
                "Entre na sua conta do Codex e tente de novo.".into()
            ))
        );
    }

    // Erro comum JSON-RPC e failed nunca vazam texto do servidor.
    assert_eq!(
        ask(&mut a, "rpc segredo-do-servidor"),
        Err(ModelError::Retry("O Codex falhou neste turno.".into()))
    );
    assert_eq!(
        ask(&mut a, "fail outro-segredo"),
        Err(ModelError::Retry("O Codex falhou neste turno.".into()))
    );

    // Interrupted sem cancelamento.
    assert_eq!(
        ask(&mut a, "interrompido"),
        Err(ModelError::Retry("Turno interrompido pelo Codex.".into()))
    );

    // turn/start sem id: Retry e esquece a conversa, próximo ask funciona.
    assert_eq!(
        ask(&mut a, "turn_sem_id"),
        Err(ModelError::Retry("Codex não iniciou o turno.".into()))
    );
    assert_eq!(ask(&mut a, "recuperou").unwrap(), "recuperou");
}

#[test]
fn imagem_grande_e_texto_acentuado_inteiros() {
    let mut a = abrir("normal").unwrap();
    let foto = Picture {
        mime: "image/png",
        bytes: (0..3 * 1024 * 1024).map(|i| i as u8).collect(),
    };
    let texto = format!("foto{}", "áçõ".repeat(10_000));
    let r = a
        .ask(
            Turn {
                image: Some(&foto),
                ..turn(&texto)
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let params: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(params["input"][0]["text"], texto);
    assert_eq!(
        params["input"][1]["url"],
        format!("data:image/png;base64,{}", base64(&foto.bytes))
    );
    // Debug nunca inclui texto do pedido nem dados da imagem.
    let dbg = format!("{a:?}");
    assert!(!dbg.contains("áçõ"));
    assert!(!dbg.contains("foto"));
}

#[test]
fn troca_de_conversa_no_limite_no_mesmo_processo() {
    let mut cfg = Config::default();
    cfg.max_turns_per_session = 2;
    let mut a = Codex::connect(exe(), &cfg, &pasta("normal"), &Cancelamento::novo()).unwrap();

    let s1 = ask(&mut a, "id_sessao").unwrap();
    assert_eq!(a.turns(), 1);
    tarefa(&mut a);
    let s2 = ask(&mut a, "id_sessao").unwrap();
    assert_eq!(s1, s2);
    assert_eq!(a.turns(), 2);

    // Atingiu limite: begin_task abre nova thread no mesmo processo.
    tarefa(&mut a);
    assert_eq!(a.turns(), 0);
    let s3 = ask(&mut a, "id_sessao").unwrap();
    let (pid1, th1) = s1.split_once(':').unwrap();
    let (pid3, th3) = s3.split_once(':').unwrap();
    assert_eq!(pid1, pid3, "deveria continuar no mesmo processo");
    assert_ne!(th1, th3, "deveria ter trocado de conversa");
}

#[test]
fn cancelar_200_vezes_em_qualquer_etapa_sem_vazamento() {
    let mut a = abrir("normal").unwrap();
    let foto_grande = Picture {
        mime: "image/png",
        bytes: vec![0xAB; 3 * 1024 * 1024],
    };
    for i in 0..200 {
        let c = Cancelamento::novo();
        let cc = c.clone();
        let inicio = Instant::now();
        let modo = i % 4;
        let t = match modo {
            // 0: antes
            0 => {
                c.cancelar();
                None
            }
            // 1: durante envio de imagem grande
            1 => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(2));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
            // 2: durante resposta
            2 => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
            // 3: corrida no instante da resposta
            _ => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
        };
        let req = match modo {
            1 => Turn {
                prompt: "lento",
                image: Some(&foto_grande),
                audio: None,
            },
            3 => turn("corrida"),
            _ => turn("lento"),
        };
        let r = a.ask(req, &c);
        let fim = Instant::now();
        let quando = t.map(|t| t.join().unwrap()).unwrap_or(inicio);
        assert!(
            fim.saturating_duration_since(quando) <= Duration::from_millis(50),
            "iter {i} modo {modo} demorou {:?}",
            fim.saturating_duration_since(quando)
        );
        assert!(a.alive(), "iter {i}: processo deveria continuar vivo");
        if r != Err(ModelError::Cancelled) {
            assert_eq!(modo, 3);
            assert!(r.is_ok() && fim <= quando + Duration::from_millis(2));
        }
        tarefa(&mut a);
        let esperado = format!("ok-{i}");
        assert_eq!(ask(&mut a, &esperado).unwrap(), esperado);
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
                && String::from_utf16_lossy(&e.szExeFile).starts_with("codex_falso.exe")
            {
                ids.push(e.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut e);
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
fn ciclos_50_sem_sobra_nem_handles() {
    if std::env::var_os("NOCLIP_TESTE_CICLOS_CODEX").is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "ciclos_50_sem_sobra_nem_handles"])
                .env("NOCLIP_TESTE_CICLOS_CODEX", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    // Aquece um ciclo para estabilizar handles iniciais do runtime.
    let mut a = abrir("normal").unwrap();
    assert_eq!(ask(&mut a, "ok").unwrap(), "ok");
    drop(a);
    esperar(|| filhos().is_empty());

    let n = handles();
    for _ in 0..50 {
        let mut a = abrir("normal").unwrap();
        assert_eq!(ask(&mut a, "ok").unwrap(), "ok");
        drop(a);
        esperar(|| filhos().is_empty());
    }
    esperar(|| handles() <= n);
}
