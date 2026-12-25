#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Picture, Turn},
    prompt::SYSTEM_FAZER,
    quadro::base64,
    voz::build_wav,
};
use noclip_win::gemini::Gemini;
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
                "gemini_falso",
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
            .find(|v| v["target"]["name"] == "gemini_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into()
    })
}

fn pasta(caso: &str) -> PathBuf {
    exe().parent().unwrap().join("roteiros_gemini").join(caso)
}

fn abrir_com(caso: &str, cfg: &Config) -> Result<Gemini, ModelError> {
    Gemini::connect(exe(), cfg, &pasta(caso), |_| {}, &Cancelamento::novo())
}

fn abrir(caso: &str) -> Result<Gemini, ModelError> {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    abrir_com(caso, &cfg)
}

fn turn(prompt: &str) -> Turn<'_> {
    Turn {
        prompt,
        image: None,
        audio: None,
    }
}

fn ask(a: &mut Gemini, s: &str) -> Result<String, ModelError> {
    a.ask(turn(s), &Cancelamento::novo())
}

fn tarefa(a: &mut Gemini) {
    a.begin_task(&Cancelamento::novo()).unwrap();
}

fn esperar(mut ok: impl FnMut() -> bool) {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(5));
    }
}

// --- Equivalentes de SessionTest (test_cerebro.py) ----------------------------------------------

#[test]
fn test_ready_made_prompt_goes_as_is() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(a.label(), "Gemini Helium Medium  ·  Medium");
    assert!(a.accepts_audio());
    assert!(a.can_image());
    assert!(a.model_confirmed());
    assert!(a.thought_confirmed());
    assert_eq!(a.turns(), 0);

    let img = Picture {
        mime: "image/jpeg",
        bytes: vec![0, 1, 2],
    };
    let wav = build_wav(&[0, 1, 2, 3, 4, 5, 6, 7]);
    let r = a
        .ask(
            Turn {
                prompt: "foto",
                image: Some(&img),
                audio: Some(&wav),
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let params: Value = serde_json::from_str(&r).unwrap();
    assert_eq!(params["sessionId"], "s1");
    assert_eq!(
        params["prompt"][0],
        json!({"type": "text", "text": format!("{SYSTEM_FAZER}\n\nfoto")})
    );
    assert_eq!(
        params["prompt"][1],
        json!({"type": "image", "mimeType": "image/jpeg", "data": base64(&img.bytes)})
    );
    assert_eq!(
        params["prompt"][2],
        json!({"type": "audio", "mimeType": "audio/wav", "data": base64(wav.como_bytes())})
    );
    assert_eq!(a.turns(), 1);
    assert_eq!(
        a.last_usage(),
        &[
            ("inputTokens", 12),
            ("outputTokens", 6),
            ("totalTokens", 18),
            ("thoughtTokens", 2),
        ]
    );

    // No segundo turno da mesma conversa, SYSTEM_FAZER não é repetido.
    let r2 = ask(&mut a, "eco_cru").unwrap();
    let p2: Value = serde_json::from_str(&r2).unwrap();
    assert_eq!(p2["prompt"][0]["text"], "eco_cru");
    assert_eq!(a.turns(), 2);

    // Sem suporte a áudio, o bloco de áudio não é enviado.
    let mut sem_audio = abrir("sem_audio").unwrap();
    assert!(!sem_audio.accepts_audio());
    let r3 = sem_audio
        .ask(
            Turn {
                prompt: "foto",
                image: Some(&img),
                audio: Some(&wav),
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let p3: Value = serde_json::from_str(&r3).unwrap();
    assert_eq!(p3["prompt"].as_array().unwrap().len(), 2);
}

#[test]
fn test_failures_are_typed() {
    let casos: &[(&str, &str, bool, &str, u32)] = &[
        (
            "cota",
            "rpc -32603 RESOURCE_EXHAUSTED: quota",
            true,
            "A cota do Gemini acabou. Dá para trocar de IA no menu.",
            0,
        ),
        ("login", "rpc -32000 unauthenticated", true, "Google", 0),
        ("método", "rpc -32601 unsupported", true, "-32601", 0),
        ("parâmetros", "rpc -32602 bad params", true, "Parâmetros", 0),
        ("pedido inválido", "rpc -32600 busy", false, "-32600", 0),
        ("erro interno", "rpc -32603 boom", false, "-32603", 0),
        ("cortada", "cortada", false, "incompleta", 0),
        ("ferramenta", "ferramenta", false, "ferramenta", 1),
    ];
    for &(nome, comando, eh_gone, trecho, turnos) in casos {
        let mut a = abrir("normal").unwrap();
        let err = ask(&mut a, comando).unwrap_err();
        match &err {
            ModelError::Gone(m) if eh_gone => {
                assert!(m.contains(trecho), "{nome}: {m}");
                assert!(
                    !m.contains("dados-privados"),
                    "{nome}: vazou dado do servidor"
                );
            }
            ModelError::Retry(m) if !eh_gone => {
                assert!(m.contains(trecho), "{nome}: {m}");
                assert!(
                    !m.contains("dados-privados"),
                    "{nome}: vazou dado do servidor"
                );
            }
            outro => panic!("{nome}: erro inesperado {outro:?}"),
        }
        assert_eq!(a.turns(), turnos, "{nome}");
        // A sessão continua utilizável.
        assert_eq!(ask(&mut a, "ok").unwrap(), "ok", "{nome}");
    }
}

#[test]
fn test_broken_pipe_and_dead_process_end_the_task() {
    // Cai antes do ask.
    let mut a = abrir("antes").unwrap();
    esperar(|| !a.alive());
    assert!(matches!(
        ask(&mut a, "x"),
        Err(ModelError::Gone(m)) if m.contains("encerrado")
    ));

    // Cai durante o ask.
    let mut a = abrir("normal").unwrap();
    assert!(matches!(
        ask(&mut a, "durante"),
        Err(ModelError::Gone(m)) if m.contains("encerrado")
    ));
    esperar(|| !a.alive());
}

#[test]
fn test_cancel_and_new_revision_are_not_failures() {
    let mut a = abrir("normal").unwrap();
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cc.cancelar();
    });
    assert_eq!(a.ask(turn("lento"), &c), Err(ModelError::Cancelled));
    t.join().unwrap();
    assert!(a.alive());
    assert_eq!(ask(&mut a, "ultimo_cancel").unwrap(), "s1");
}

#[test]
fn test_fazer_needs_images() {
    let mut a = abrir("sem_imagem").unwrap();
    assert!(!a.can_image());
    let img = Picture {
        mime: "image/jpeg",
        bytes: vec![1, 2, 3],
    };
    let err = a
        .ask(
            Turn {
                prompt: "oi",
                image: Some(&img),
                audio: None,
            },
            &Cancelamento::novo(),
        )
        .unwrap_err();
    assert!(matches!(err, ModelError::Gone(m) if m.contains("imagens")));
}

#[test]
fn test_chunks_from_another_session_are_ignored() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(ask(&mut a, "outra_sessao").unwrap(), "ok");
}

#[test]
fn test_permission_from_another_session_does_not_spoil_the_turn() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(ask(&mut a, "permissao_outra").unwrap(), "ok");
    assert_eq!(ask(&mut a, "ultimo_negado").unwrap(), "99:cancelled");

    for cmd in ["permissao", "permissao_sem_sid"] {
        assert!(matches!(
            ask(&mut a, cmd),
            Err(ModelError::Retry(m)) if m.contains("ferramenta")
        ));
    }
}

#[test]
fn test_warm_up_during_a_turn_leaves_the_active_session_alone() {
    let mut a = abrir("com_close").unwrap();
    a.warm();
    // Sessão ativa continua sendo s1.
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    // Próxima tarefa troca para s2 aquecida e fecha s1.
    tarefa(&mut a);
    assert_eq!(a.turns(), 0);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s2"));
    assert_eq!(ask(&mut a, "fechadas").unwrap(), "s1");
}

#[test]
fn test_preparing_a_session_does_not_touch_the_active_one() {
    let mut a = abrir("warm_opcoes_alteradas").unwrap();
    assert_eq!(a.label(), "Gemini Helium Medium  ·  Medium");
    a.warm();
    // Ainda está em s1 com label intocado.
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    assert_eq!(a.label(), "Gemini Helium Medium  ·  Medium");
    // Ao trocar (quando atinge limite), aplica as opções da nova sessão em begin_task.
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut b = abrir_com("warm_opcoes_alteradas", &cfg).unwrap();
    b.warm();
    assert!(ask(&mut b, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut b);
    assert!(ask(&mut b, "id_sessao").unwrap().ends_with(":s2"));
    assert!(b.thought_confirmed());
}

#[test]
fn test_when_a_task_reuses_or_renews_the_session() {
    // close=false, 1 turno -> reutiliza s1
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 12;
    cfg.new_session_per_task = true;
    let mut a = abrir_com("normal", &cfg).unwrap();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));

    // close=false, atingiu limite -> abre s2 sem fechar s1
    cfg.max_turns_per_session = 1;
    let mut b = abrir_com("normal", &cfg).unwrap();
    assert!(ask(&mut b, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut b);
    assert!(ask(&mut b, "id_sessao").unwrap().ends_with(":s2"));
    assert_eq!(ask(&mut b, "fechadas").unwrap(), "");

    // close=true, new_session_per_task=true, 1 turno -> abre s2 e fecha s1
    cfg.max_turns_per_session = 12;
    cfg.new_session_per_task = true;
    let mut c = abrir_com("com_close", &cfg).unwrap();
    assert!(ask(&mut c, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut c);
    assert!(ask(&mut c, "id_sessao").unwrap().ends_with(":s2"));
    assert_eq!(ask(&mut c, "fechadas").unwrap(), "s1");

    // close=true, new_session_per_task=false, 1 turno -> reutiliza s1
    cfg.new_session_per_task = false;
    let mut d = abrir_com("com_close", &cfg).unwrap();
    assert!(ask(&mut d, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut d);
    assert!(ask(&mut d, "id_sessao").unwrap().ends_with(":s1"));
    assert_eq!(ask(&mut d, "fechadas").unwrap(), "");
}

#[test]
fn test_warm_session_is_used_without_another_request() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("normal", &cfg).unwrap();
    a.warm();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s2"));
    assert_eq!(ask(&mut a, "contagem_new").unwrap(), "2");
}

#[test]
fn test_only_one_warm_up_at_a_time_and_it_never_raises() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("warm_falha", &cfg).unwrap();
    // Vários warm() seguidos enviam apenas um session/new; a falha dele nunca aparece.
    a.warm();
    a.warm();
    a.warm();
    assert_eq!(ask(&mut a, "ok").unwrap(), "ok");
    // No begin_task seguinte, como o aquecimento falhou, abre a 3ª sessão normalmente.
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s3"));
}

#[test]
fn test_failing_to_open_a_session_keeps_the_current_one() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("warm_sempre_falha", &cfg).unwrap();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    assert!(a.begin_task(&Cancelamento::novo()).is_err());
    // Sessão s1 continua ativa e utilizável.
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
}

#[test]
fn test_cancel_does_not_kill_the_warm_up() {
    let mut a = abrir("normal").unwrap();
    a.warm();
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cc.cancelar();
    });
    assert_eq!(a.ask(turn("lento"), &c), Err(ModelError::Cancelled));
    t.join().unwrap();
    // A sessão aquecida (s2) foi preservada e vira a ativa na próxima tarefa sem outro session/new.
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s2"));
    assert_eq!(ask(&mut a, "contagem_new").unwrap(), "2");
}

#[test]
fn test_cancel_interrupts_the_wait_for_a_session() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("warm_lento", &cfg).unwrap();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        let quando = Instant::now();
        cc.cancelar();
        quando
    });
    let res = a.begin_task(&c);
    let fim = Instant::now();
    let quando = t.join().unwrap();
    assert_eq!(res, Err(ModelError::Cancelled));
    assert!(fim.saturating_duration_since(quando) <= Duration::from_millis(50));
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
}

#[test]
fn cancelar_a_espera_pelo_aquecimento_nao_perde_a_conversa() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("warm_lento", &cfg).unwrap();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    a.warm();
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        cc.cancelar();
    });
    assert_eq!(a.begin_task(&c), Err(ModelError::Cancelled));
    t.join().unwrap();
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s2"));
}

#[test]
fn conversa_aquecida_que_venceu_nao_aparece_para_a_pessoa() {
    let mut cfg = Config::default();
    cfg.agent_effort = "medium".into();
    cfg.max_turns_per_session = 1;
    let mut a = abrir_com("warm_vencida", &cfg).unwrap();
    a.warm();
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s1"));
    tarefa(&mut a);
    assert!(ask(&mut a, "id_sessao").unwrap().ends_with(":s3"));
}

#[test]
fn test_disconnect_during_warm_up_leaves_nothing_behind() {
    let mut a = abrir("warm_lento").unwrap();
    let pid: u32 = ask(&mut a, "id_sessao")
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    a.warm();
    drop(a);
    esperar(|| !filhos().contains(&pid));
}

#[test]
fn test_session_prepared_by_an_old_process_is_discarded() {
    let mut a = abrir("normal").unwrap();
    let pid1 = ask(&mut a, "id_sessao").unwrap();
    a.warm();
    assert!(matches!(ask(&mut a, "durante"), Err(ModelError::Gone(_))));
    esperar(|| !a.alive());
    tarefa(&mut a);
    let pid2 = ask(&mut a, "id_sessao").unwrap();
    assert_ne!(pid1.split(':').next(), pid2.split(':').next());
    assert!(pid2.ends_with(":s1"));
}

// --- Equivalentes de TestP02 e TestP03 (test_v2.py) ---------------------------------------------

#[test]
fn test_cancel_task_preserves_acp_process() {
    let mut a = abrir("normal").unwrap();
    let pid1 = ask(&mut a, "id_sessao").unwrap();
    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cc.cancelar();
    });
    assert_eq!(a.ask(turn("lento"), &c), Err(ModelError::Cancelled));
    t.join().unwrap();
    assert!(a.alive());
    let pid2 = ask(&mut a, "id_sessao").unwrap();
    assert_eq!(pid1.split(':').next(), pid2.split(':').next());
    assert_ne!(pid1, pid2);
}

#[test]
fn test_disconnect_closes_process() {
    let mut a = abrir("normal").unwrap();
    assert!(a.alive());
    let pid: u32 = ask(&mut a, "id_sessao")
        .unwrap()
        .split(':')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    drop(a);
    esperar(|| !filhos().contains(&pid));
}

#[test]
fn test_rejects_empty_stop_reason_response() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(
        ask(&mut a, "sem_stop"),
        Err(ModelError::Retry(
            "Resposta incompleta ou encerrada antes do fim.".into()
        ))
    );
}

#[test]
fn test_ignores_chunks_from_other_session() {
    let mut a = abrir("normal").unwrap();
    assert_eq!(ask(&mut a, "outra_sessao").unwrap(), "ok");
}

#[test]
fn test_unconfirmed_model_does_not_claim_helium() {
    let a = abrir("modelo_nao_confirmado").unwrap();
    assert!(!a.model_confirmed());
    assert!(a.label().to_lowercase().contains("não confirmado"));
}

// --- Provas extras do pedido 4.7 ----------------------------------------------------------------

#[test]
fn conexao_login_modelos_limites_e_ruido() {
    // Login via oauth-personal
    let mut avisos = Vec::new();
    let mut a = Gemini::connect(
        exe(),
        &Config::default(),
        &pasta("login"),
        |m| avisos.push(m.to_owned()),
        &Cancelamento::novo(),
    )
    .unwrap();
    assert_eq!(avisos, vec!["Conclua o login do Google no navegador…"]);
    assert_eq!(ask(&mut a, "ok").unwrap(), "ok");

    // Sem oauth-personal anunciado: não tenta authenticate e falha com Gone.
    let mut avisos2 = Vec::new();
    let err = Gemini::connect(
        exe(),
        &Config::default(),
        &pasta("login_sem_oauth"),
        |m| avisos2.push(m.to_owned()),
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(avisos2.is_empty());
    assert!(matches!(err, ModelError::Gone(m) if m.contains("-32000")));

    // Escolha por availableModels
    let a_avail = abrir("avail_models").unwrap();
    assert!(a_avail.model_confirmed());
    assert!(a_avail.label().contains("Gemini Helium"));

    // Sem Helium anunciado
    assert!(matches!(
        abrir("sem_helium"),
        Err(ModelError::Gone(m)) if m.contains("Helium")
    ));

    // Modelo recusado pelo servidor
    assert!(matches!(
        abrir("modelo_recusado"),
        Err(ModelError::Gone(m)) if m.contains("não confirmou o Helium")
    ));

    // Nível indisponível
    let a_niv = abrir("nivel_indisponivel").unwrap();
    assert!(a_niv.label().contains("Medium indisponível"));

    // Erros em initialize / session/new sem ID
    assert!(matches!(
        abrir("rpc_init_erro"),
        Err(ModelError::Gone(m)) if !m.contains("segredo-conta-xyz")
    ));
    assert!(matches!(
        abrir("rpc_init_cota"),
        Err(ModelError::Gone(m)) if m.contains("cota")
    ));
    assert!(matches!(
        abrir("rpc_init_login"),
        Err(ModelError::Gone(m)) if m.contains("Google")
    ));
    assert!(matches!(abrir("sessao_sem_id"), Err(ModelError::Gone(_))));
    assert!(matches!(abrir("cai_init"), Err(ModelError::Gone(_))));

    // Ruído, pedido desconhecido do servidor e limites de 65.536 bytes / 2.000 pedaços
    let mut a = abrir("normal").unwrap();
    assert_eq!(ask(&mut a, "ruido").unwrap(), "parte");
    assert_eq!(
        a.last_usage(),
        &[
            ("inputTokens", 10),
            ("outputTokens", 5),
            ("totalTokens", 15),
        ]
    );
    assert_eq!(ask(&mut a, "pedido_desconhecido").unwrap(), "ok");
    assert_eq!(ask(&mut a, "ultimo_negado").unwrap(), "98:-32601");
    assert!(matches!(
        ask(&mut a, "estoura_bytes"),
        Err(ModelError::Retry(_))
    ));
    assert!(matches!(
        ask(&mut a, "estoura_pedacos"),
        Err(ModelError::Retry(_))
    ));

    // Cai depois da resposta e volta no begin_task seguinte sem pedir login.
    assert_eq!(ask(&mut a, "depois").unwrap(), "depois");
    esperar(|| !a.alive());
    tarefa(&mut a);
    assert_eq!(ask(&mut a, "nova").unwrap(), "nova");
}

#[test]
fn imagem_grande_e_texto_acentuado_inteiros() {
    fn fnv1a64(bytes: &[u8]) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
    let mut a = abrir("normal").unwrap();
    let foto = Picture {
        mime: "image/png",
        bytes: (0..3 * 1024 * 1024).map(|i| i as u8).collect(),
    };
    let texto = format!("grande{}", "áçõ".repeat(10_000));
    let r = a
        .ask(
            Turn {
                prompt: &texto,
                image: Some(&foto),
                audio: None,
            },
            &Cancelamento::novo(),
        )
        .unwrap();
    let resumo: Value = serde_json::from_str(&r).unwrap();
    let texto_esperado = format!("{SYSTEM_FAZER}\n\n{texto}");
    let b64_esperado = base64(&foto.bytes);
    assert_eq!(resumo["text_len"], texto_esperado.len());
    assert_eq!(resumo["text_hash"], fnv1a64(texto_esperado.as_bytes()));
    assert_eq!(resumo["img_mime"], "image/png");
    assert_eq!(resumo["img_b64_len"], b64_esperado.len());
    assert_eq!(resumo["img_b64_hash"], fnv1a64(b64_esperado.as_bytes()));
    let dbg = format!("{a:?}");
    assert!(!dbg.contains("áçõ"));
    assert!(!dbg.contains("grande"));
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
            0 => {
                c.cancelar();
                None
            }
            1 => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(2));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
            2 => Some(thread::spawn(move || {
                thread::sleep(Duration::from_millis(10));
                let now = Instant::now();
                cc.cancelar();
                now
            })),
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
                && String::from_utf16_lossy(&e.szExeFile).starts_with("gemini_falso.exe")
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
    if std::env::var_os("NOCLIP_TESTE_CICLOS_GEMINI").is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "ciclos_50_sem_sobra_nem_handles"])
                .env("NOCLIP_TESTE_CICLOS_GEMINI", "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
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
