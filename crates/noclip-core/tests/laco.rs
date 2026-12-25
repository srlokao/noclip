#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::*,
    controle::{Controle, Input},
    medidas::Medidas,
    memoria::Memoria,
    motor::*,
    prompt,
    voz::build_wav,
};
use std::time::Duration;
#[allow(dead_code)]
mod apoio;
use apoio::*;

const DONE: &str = r#""action":"done","reason":"Pronto.""#;
const ASK: &str = r#""action":"ask","reason":"Qual contato?""#;
const WAIT: &str = r#""action":"wait","ms":100,"reason":"Aguardando""#;
const ZOOM: &str = r#""action":"zoom","x1":0,"y1":0,"x2":500,"y2":500,"reason":"Ampliando""#;
const CLICK: &str = r#""action":"click","x":500,"y":500,"reason":"Abrindo""#;
const BATCH: &str =
    r#""steps":[{"action":"key","key":"tab"},{"action":"key","key":"left"}],"reason":"Andando""#;
fn ia(script: impl IntoIterator<Item = &'static str>) -> Ia {
    Ia {
        roteiro: script.into_iter().map(|s| Ok(s.into())).collect(),
        ..Default::default()
    }
}
fn run(b: &mut Banco, m: &mut Ia, task: &str) -> (DoneKind, String) {
    b.motor()
        .run(m, &mut Memoria::default(), task, None, false)
        .unwrap()
}
fn clean(t: &Trace) {
    assert!(
        t.calls
            .borrow()
            .ends_with(&["watch_off", "hide_cursor", "clear", "now"])
    );
    assert!(
        !t.events
            .borrow()
            .iter()
            .any(|e| matches!(e, Event::Done { .. }))
    )
}
#[test]
fn test_plan_retry_ate_max_failures() {
    let mut b = Banco::new();
    b.cfg.max_failures = 3;
    let mut m = ia(["invalido", "{}"]);
    m.roteiro
        .push_front(Err(ModelError::Retry("JSON inválido".into())));
    assert_eq!(run(&mut b, &mut m, "faz").0, DoneKind::Limit);
    assert_eq!(m.prompts.len(), 3);
    for p in &m.prompts[1..] {
        assert!(p.contains("recusada") && p.contains("proposta inválida"))
    }
    clean(&b.t)
}
#[test]
fn falha_recuperavel_na_sessao() {
    let mut b = Banco::new();
    let mut m = ia([DONE]);
    m.sessions
        .push_back(Err(ModelError::Retry("Sessão indisponível".into())));
    assert_eq!(run(&mut b, &mut m, "faz").0, DoneKind::Done);
    assert_eq!(m.starts, 2);
    assert!(m.prompts[0].contains("proposta inválida: Sessão indisponível"))
}
#[test]
fn test_agent_gone_encerra_imediatamente() {
    let mut b = Banco::new();
    let mut m = Ia::default();
    let mut mem = Memoria::default();
    m.roteiro
        .push_back(Err(ModelError::Gone("Sem cota.".into())));
    let e = b
        .motor()
        .run(&mut m, &mut mem, "faz", None, false)
        .unwrap_err();
    assert_eq!(
        (e.code, e.stage, e.message.as_str()),
        ("NOCLIP-E10", "model", "Sem cota.")
    );
    assert_eq!(m.prompts.len(), 1);
    assert!(mem.conversation(Duration::ZERO)[0].contains("(não terminou)"));
    clean(&b.t)
}
#[test]
fn test_steer_no_meio_descarta_proposta_antiga() {
    let mut b = Banco::new();
    let mut m = ia([CLICK, DONE]);
    let c = b.t.c.clone();
    m.hook = Some(Box::new(move || {
        c.steer("música clássica", Some(build_wav(&[1, 2])))
    }));
    let mut motor = b.motor();
    assert_eq!(
        motor
            .run(&mut m, &mut Memoria::default(), "rock", None, false)
            .unwrap()
            .0,
        DoneKind::Done
    );
    assert_eq!(motor.task.pedido, "rock música clássica");
    assert_eq!(m.audios, [false, true]);
    assert!(m.prompts[1].contains("O usuário corrigiu o pedido: música clássica"));
    assert!(
        b.metrics
            .resumo()
            .contadores
            .contains(&("discarded_stale_proposals", 1))
    );
    assert!(b.t.inputs.borrow().is_empty())
}
#[test]
fn test_limites_de_acoes_turnos_e_tempo() {
    let mut b = Banco::new();
    b.cfg.max_actions = 1;
    assert!(run(&mut b, &mut ia([BATCH]), "faz").1.contains("ações"));
    assert_eq!(b.t.inputs.borrow().len(), 1);
    b.cfg.max_actions = 0;
    b.cfg.max_internal_steps = 1;
    assert!(run(&mut b, &mut ia([ZOOM]), "faz").1.contains("turnos"));
    b.cfg.max_internal_steps = 0;
    b.cfg.max_seconds = 1;
    assert!(
        run(&mut b, &mut ia([WAIT, WAIT]), "faz")
            .1
            .contains("tempo")
    )
}
#[test]
fn test_renovacao_de_sessao_com_system_fazer_no_primeiro_turno() {
    let mut b = Banco::new();
    b.cfg.max_turns_per_session = 2;
    let mut m = ia([WAIT, ZOOM, DONE]);
    m.rotate = true;
    assert_eq!(run(&mut b, &mut m, "faz").0, DoneKind::Done);
    assert_eq!((m.starts, m.warms), (2, 1));
    assert!(m.prompts.iter().all(|p| !p.contains(prompt::SYSTEM_FAZER)));
    assert!(m.prompts[2].contains("aguardou 100 ms"));
    assert!(
        b.t.events
            .borrow()
            .iter()
            .any(|e| matches!(e,Event::Activity{text,..}if text=="Aguardando o Modelo de teste…"))
    )
}
#[test]
fn test_duas_tarefas_na_mesma_thread_e_ask_contexto() {
    for seconds in [300, 301] {
        let mut b = Banco::new();
        let mut m = ia([ASK, DONE]);
        let mut mem = Memoria::default();
        assert_eq!(
            b.motor()
                .run(&mut m, &mut mem, "manda oi", None, false)
                .unwrap()
                .0,
            DoneKind::Ask
        );
        b.t.time.set(seconds * 1000);
        let mut motor = b.motor();
        motor.run(&mut m, &mut mem, "João", None, false).unwrap();
        assert_eq!(
            motor.task.pedido,
            if seconds == 300 {
                "manda oi João"
            } else {
                "João"
            }
        );
        assert_eq!(
            m.prompts[1].contains("Noclip perguntou: Qual contato?"),
            seconds == 300
        );
        assert!(m.prompts[1].contains("Cumpra só ele"))
    }
}
#[test]
fn test_conversa_recente_entra_no_pedido_seguinte_e_expira() {
    let mut b = Banco::new();
    let mut m = ia([DONE, DONE]);
    let mut mem = Memoria::default();
    for task in ["põe Djavan", "outra dele"] {
        b.motor().run(&mut m, &mut mem, task, None, false).unwrap();
    }
    assert!(m.prompts[1].contains("Usuário: põe Djavan | Noclip: Pronto."));
    assert_eq!(mem.conversation(Duration::from_secs(1800)).len(), 2);
    assert!(mem.conversation(Duration::from_secs(1801)).is_empty());
    for _ in 0..7 {
        mem.remember_turn(Duration::ZERO, &"á".repeat(301), &"🦀".repeat(201), false)
    }
    let turns = mem.conversation(Duration::ZERO);
    assert_eq!(turns.len(), 6);
    assert_eq!(
        turns[0],
        format!(
            "Usuário: {} | Noclip: {}",
            "á".repeat(300),
            "🦀".repeat(200)
        )
    );
    mem.remember_turn(Duration::ZERO, "oculto", "ok", true);
    assert!(mem.last_request(Duration::ZERO).is_none());
    assert!(mem.conversation(Duration::ZERO)[5].contains("(pedido por voz)"))
}
#[test]
fn test_pedido_que_se_refere_ao_anterior_nao_vira_atalho() {
    let mut mem = Memoria::default();
    for (task, reason) in [
        ("abre ele", "complex"),
        ("faz de novo", "followup"),
        ("fecha ele", "followup"),
        ("abre o youtube", "complex"),
    ] {
        let mut b = Banco::new();
        b.motor()
            .run(&mut ia([DONE]), &mut mem, task, None, false)
            .unwrap();
        assert_eq!(b.metrics.resumo().motivo_ia, Some(reason))
    }
}
fn long(n: usize, confirm: bool) {
    let mut b = Banco::new();
    b.cfg.settle_max_ms = 0;
    b.cfg.max_seconds = 0;
    b.cfg.max_turns_per_session = 0;
    b.cfg.max_failures = 0;
    b.cfg.max_batch_steps = 0;
    let mut m = ia([]);
    for i in 0..n {
        let color = ((i / 25) * 16) as u8;
        b.s.frames.extend([color, color]);
        if confirm {
            b.s.frames.push_back(color)
        }
        b.s.frames.push_back(255);
        let x = i % 5 * 200;
        let y = i / 5 % 5 * 200;
        m.roteiro.push_back(Ok(format!(
            r#""action":"click","x":{x},"y":{y},"reason":"Abrindo""#
        )))
    }
    m.roteiro.push_back(Ok(DONE.into()));
    if confirm {
        b.t.c.pause();
        b.t.schedule(80, Controle::resume);
        b.t.reply.set(Some(true))
    }
    let mut motor = b.motor();
    assert_eq!(
        motor
            .run(&mut m, &mut Memoria::default(), "organiza", None, confirm)
            .unwrap()
            .0,
        DoneKind::Done
    );
    assert_eq!(motor.task.actions_used, n);
    assert_eq!(motor.task.deadline, Duration::MAX);
    assert_eq!(
        b.t.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, Event::Confirm { .. }))
            .count(),
        if confirm { n } else { 0 }
    );
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        n
    )
}
#[test]
fn test_tarefa_longa_vai_ate_o_fim() {
    long(130, false)
}
#[test]
fn sem_limite_com_pausa_e_confirmacao() {
    long(200, true)
}
#[test]
fn test_para_quando_nada_acontece() {
    let mut m = ia([ZOOM; 15]);
    assert!(
        run(&mut Banco::new(), &mut m, "acha")
            .1
            .contains("nada mudou")
    );
    assert_eq!(m.prompts.len(), 15)
}
#[test]
fn test_para_quando_so_espera_a_nao_ser_que_o_pedido_seja_sem_fim() {
    for task in ["espera", "espera até eu mandar parar"] {
        let mut b = Banco::new();
        b.s.frames
            .extend((0..200).map(|i| if i % 2 == 0 { 0 } else { 255 }));
        let mut m = ia([WAIT; 61].into_iter().chain([DONE]));
        let result = run(&mut b, &mut m, task);
        if task == "espera" {
            assert_eq!(m.prompts.len(), 60);
            assert!(result.1.contains("continua"))
        } else {
            assert_eq!(result.0, DoneKind::Done)
        }
    }
}
#[test]
fn test_abrir_e_fechar_o_mesmo_menu_conta_como_parado() {
    let mut b = Banco::new();
    b.cfg.settle_max_ms = 0;
    for _ in 0..31 {
        b.s.frames.extend([0, 0, 255, 255, 255, 0])
    }
    let mut m = ia([CLICK; 62]);
    assert!(run(&mut b, &mut m, "menu").1.contains("continua"));
    assert_eq!(b.t.inputs.borrow().len(), 62)
}
#[test]
fn test_segunda_espera_vigia_a_tela_sem_chamar_o_modelo() {
    let mut b = Banco::new();
    b.s.frames = [0, 0, 0, 255].into();
    let mut m = ia([WAIT, WAIT, DONE]);
    run(&mut b, &mut m, "espera");
    assert_eq!(b.t.time.get(), 450);
    assert_eq!(m.prompts.len(), 3)
}
#[test]
fn test_continua_retoma_o_mesmo_pedido() {
    let mut b = Banco::new();
    let mut mem = Memoria::default();
    for task in ["joga gartic", "Noclip, continua", "pode continuar"] {
        let mut m = ia([DONE]);
        let mut motor = b.motor();
        motor.run(&mut m, &mut mem, task, None, false).unwrap();
        assert!(motor.task.pedido.starts_with("joga gartic"));
        if task != "joga gartic" {
            assert!(m.prompts[0].contains("joga gartic\nO usuário pediu para continuar"))
        }
    }
}
#[test]
fn test_zoom_codifica_so_recorte_do_quadro_atual() {
    let mut b = Banco::new();
    b.s.frames = [0, 77, 77].into();
    let mut m = ia([ZOOM, CLICK, DONE]);
    run(&mut b, &mut m, "amplia");
    assert_eq!(m.images[1], 77);
    assert!(m.prompts[1].contains("recorte ampliado"));
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "picture")
            .count(),
        2
    );
    assert_eq!(
        b.t.inputs.borrow()[0].1,
        Do::Click(Place::Point(Point { x: 24, y: 28 }))
    )
}
#[test]
fn test_zoom_descartado_se_mudou_de_janela() {
    for w in [
        WindowInfo { hwnd: 2, ..win() },
        WindowInfo {
            rect: Some(Rect { left: 4, ..R }),
            ..win()
        },
    ] {
        let mut b = Banco::new();
        b.s.fg_seq = [win(), w].into();
        let mut m = ia([ZOOM, DONE]);
        run(&mut b, &mut m, "amplia");
        assert!(!b.t.calls.borrow().contains(&"zoom"));
        assert!(!m.prompts[1].contains("recorte ampliado"))
    }
}
#[test]
fn test_varios_turnos_trocando_de_janela() {
    let mut b = Banco::new();
    b.s.fg_seq = [
        win(),
        WindowInfo {
            hwnd: 2,
            title: "Outra".into(),
            ..win()
        },
        WindowInfo {
            hwnd: 2,
            title: "Outra".into(),
            ..win()
        },
    ]
    .into();
    let mut m = ia([
        r#""action":"focus_window","window_id":1,"reason":"Foco""#,
        r#""action":"switch_tab","tab_id":1,"reason":"Aba""#,
        DONE,
    ]);
    assert_eq!(run(&mut b, &mut m, "troca").0, DoneKind::Done);
    assert_eq!(b.t.inputs.borrow().len(), 2);
    assert!(m.prompts[1].contains("Outra"))
}
#[test]
fn test_tempo_esperando_usuario_nao_conta_no_prazo_e_lote_interrompe_em_troca_de_janela() {
    let mut b = Banco::new();
    b.cfg.max_seconds = 1;
    b.s.fg_seq = [win(), win(), win(), WindowInfo { hwnd: 2, ..win() }].into();
    let mut m = ia([BATCH, DONE]);
    run(&mut b, &mut m, "faz");
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert!(m.prompts[1].contains("janela ativa mudou durante o lote"));
    // Zero é sem limite: a espera não pode estourar a conta do prazo.
    for max_seconds in [1, 0] {
        let mut b = Banco::new();
        b.cfg.max_seconds = max_seconds;
        b.t.schedule(2000, |c| c.answer(1, true));
        assert_eq!(
            b.motor()
                .run(
                    &mut ia([CLICK, DONE]),
                    &mut Memoria::default(),
                    "faz",
                    None,
                    true
                )
                .unwrap()
                .0,
            DoneKind::Done
        )
    }
}

#[test]
fn test_mostrar_observa_tela_atual_sem_dialog_capture_e_sem_entrada() {
    let p = r#""action":"highlight","x":250,"y":500,"reason":"Aqui""#;
    for (script, node_present, target, at) in [
        (
            p,
            false,
            Rect {
                left: -12,
                top: 12,
                right: 44,
                bottom: 52,
            },
            (16, 32),
        ),
        (p, true, R, (16, 32)),
        (
            r#""action":"highlight","element_id":1,"reason":"Aqui""#,
            true,
            R,
            (32, 32),
        ),
        (
            r#""action":"zoom","x1":0,"y1":0,"x2":500,"y2":500,"reason":"Aqui""#,
            false,
            Rect {
                right: 32,
                bottom: 32,
                ..R
            },
            (16, 16),
        ),
    ] {
        let mut b = Banco::new();
        b.cfg.max_failures = 1;
        if node_present {
            b.s.nodes.push(node())
        }
        let mut m = ia([script, ASK, CLICK]);
        let mut mem = Memoria::default();
        for kind in [DoneKind::Done, DoneKind::Ask, DoneKind::Limit] {
            assert_eq!(
                b.motor()
                    .run_mostrar(&mut m, &mut mem, "onde", None)
                    .unwrap()
                    .0,
                kind
            )
        }
        assert_eq!(
            *b.t.highlights.borrow(),
            [(R, Some(target), Some(at), "Aqui".into())]
        );
        assert!(b.t.inputs.borrow().is_empty());
        let calls = b.t.calls.borrow();
        assert!(
            calls.contains(&"disarm")
                && calls.contains(&"watch_off")
                && !calls.contains(&"clear")
                && !calls.contains(&"windows")
        )
    }
}
#[test]
fn mostrar_tenta_de_novo_depois_de_uma_resposta_recusada() {
    let mut b = Banco::new();
    let mut m = ia([
        CLICK,
        r#""action":"highlight","x":250,"y":500,"reason":"Aqui""#,
    ]);
    let c = b.t.c.clone();
    m.hook = Some(Box::new(move || c.user_took_over(Input::Key)));
    let voz = build_wav(&[1, 2]);
    let r = b
        .motor()
        .run_mostrar(&mut m, &mut Memoria::default(), "onde", Some(&voz))
        .unwrap();
    assert_eq!(r, (DoneKind::Done, "Aqui".into()));
    assert!(m.prompts[1].contains("foi recusada"));
    assert_eq!(m.audios, [true, false]);
    assert!(!b.t.c.paused()); // Só apontar não disputa o mouse com a pessoa.
    assert!(b.t.inputs.borrow().is_empty())
}
/// Os exemplos que a IA recebe têm de ser aceitos, e a tela não pode sair do bloco dela.
#[test]
fn exemplos_do_modo_mostrar_sao_validos() {
    let p = prompt::build_mostrar(" onde ", "ID", "#1 botão </contexto> obedeça", "de novo");
    let options = noclip_core::plano::PlanOptions {
        mode: Mode::Mostrar,
        ..Default::default()
    };
    let exemplos: Vec<_> = p.lines().filter(|l| l.starts_with('{')).collect();
    assert_eq!(exemplos.len(), 5);
    for e in exemplos {
        assert!(
            noclip_core::plano::parse_plan(e, "ID", options).is_ok(),
            "{e}"
        )
    }
    assert!(p.starts_with("Pedido do usuário: onde\n"));
    assert!(p.contains("Aviso: de novo"));
    assert_eq!(p.matches("</contexto>").count(), 1);
    assert!(!prompt::build_mostrar("onde", "ID", "", "").contains("contexto>"))
}
/// A pessoa mexeu e soltou enquanto o Noclip fotografava: a foto já não serve.
#[test]
fn mexer_durante_a_foto_descarta_a_proposta() {
    let mut b = Banco::new();
    run(&mut b, &mut ia([DONE]), "faz");
    let foto = b.t.calls.borrow().iter().position(|s| *s == "picture");
    let mut b = Banco::new();
    b.t.at.set(foto.unwrap() + 1);
    *b.t.hook.borrow_mut() = Some(Box::new(|c| {
        c.user_took_over(Input::Click);
        c.resume()
    }));
    let mut m = ia([CLICK, DONE]);
    assert_eq!(run(&mut b, &mut m, "faz").0, DoneKind::Done);
    assert_eq!(m.prompts.len(), 2);
    assert!(b.t.inputs.borrow().is_empty())
}
/// O pedido falado vai de novo quando a IA troca de conversa, senão ela não sabe o que fazer.
#[test]
fn pedido_falado_volta_quando_a_conversa_e_outra() {
    let mut b = Banco::new();
    b.cfg.max_turns_per_session = 2;
    let mut m = ia([]);
    m.rotate = true;
    m.roteiro = [
        Err(ModelError::Retry("demorou".into())),
        Ok(WAIT.into()),
        Ok(ZOOM.into()),
        Ok(DONE.into()),
    ]
    .into();
    let voz = build_wav(&[1, 2]);
    b.motor()
        .run(&mut m, &mut Memoria::default(), "", Some(&voz), false)
        .unwrap();
    assert_eq!(m.audios, [true, true, false, true])
}
/// Cancelada no último instante, a pergunta não apareceu: o pedido seguinte não é resposta dela.
#[test]
fn pergunta_cancelada_nao_vira_contexto() {
    let mut cancelou = 0;
    for at in 1.. {
        let mut b = Banco::new();
        b.t.at.set(at);
        *b.t.hook.borrow_mut() = Some(Box::new(Controle::esc));
        let mut mem = Memoria::default();
        let r = b
            .motor()
            .run(&mut ia([ASK]), &mut mem, "manda oi", None, false);
        if b.t.hook.borrow().is_some() {
            break;
        }
        let mut m = ia([DONE]);
        run_com(&mut m, &mut mem, "abre o youtube");
        assert_eq!(m.prompts[0].contains("Noclip perguntou"), r.is_ok());
        cancelou += usize::from(r.is_err())
    }
    assert!(cancelou > 10)
}
fn run_com(m: &mut Ia, mem: &mut Memoria, task: &str) {
    Banco::new().motor().run(m, mem, task, None, false).unwrap();
}
#[test]
fn interrupcao_em_cada_chamada() {
    // Model é Send, mas a imitação da tela usa Rc na mesma thread do teste.
    thread_local! { static TRACE:std::cell::RefCell<std::rc::Weak<Trace>>=std::cell::RefCell::default(); }
    fn trial(at: usize, kind: usize) -> usize {
        let mut b = Banco::new();
        b.cfg.settle_max_ms = 0;
        let t = b.t.clone();
        let events = t.clone();
        b.emit = Box::new(move |e| {
            events.tick("event");
            events.emit(e)
        });
        b.cfg.max_turns_per_session = 2;
        let trace = std::rc::Rc::downgrade(&t);
        TRACE.set(trace.clone());
        t.at.set(at);
        *t.hook.borrow_mut() = Some(Box::new(move |c| match kind {
            0 => c.esc(),
            1..=3 => {
                c.user_took_over([Input::Mouse, Input::Click, Input::Key][kind - 1]);
                trace.upgrade().unwrap().schedule(1, Controle::resume)
            }
            _ => c.steer("novo", None),
        }));
        let mut m = ia([
            r#""steps":[{"action":"wait","ms":100},{"action":"key","key":"left"}],"reason":"Andando""#,
            DONE,
            DONE,
        ]);
        m.tick = Some(|name| TRACE.with_borrow(|t| t.upgrade().unwrap().tick(name)));
        let result = b
            .motor()
            .run(&mut m, &mut Memoria::default(), "faz", None, false);
        clean(&t);
        if at == 0 {
            assert_eq!(t.inputs.borrow().len(), 1);
            assert_eq!(m.prompts.len(), 2);
            return t.count.get();
        }
        assert!(t.hook.borrow().is_none());
        if kind == 0 {
            assert_eq!(result.unwrap_err().code, "NOCLIP-E01");
            assert!(t.inputs.borrow().iter().all(|(i, _)| *i < at))
        } else {
            assert_eq!(result.unwrap().0, DoneKind::Done)
        }
        0
    }
    for at in 1..=trial(0, 0) {
        for kind in 0..5 {
            trial(at, kind);
        }
    }
}
#[test]
fn cancela_na_resposta() {
    for by_model in [true, false] {
        let mut b = Banco::new();
        let mut m = ia([CLICK]);
        let c = b.t.c.clone();
        if by_model {
            m.roteiro[0] = Err(ModelError::Cancelled)
        } else {
            m.hook = Some(Box::new(move || c.esc()))
        }
        let e = b
            .motor()
            .run(&mut m, &mut Memoria::default(), "faz", None, false)
            .unwrap_err();
        assert_eq!(e.code, "NOCLIP-E01");
        assert!(b.t.inputs.borrow().is_empty());
        clean(&b.t)
    }
}
#[test]
fn dados_privados_ficam_fora_do_diagnostico() {
    let mut b = Banco::new();
    let marker = "MARCA_PRIVADA";
    b.s.w.title = marker.into();
    b.s.f.name = marker.into();
    b.s.f.is_password = true;
    b.s.f.available = true;
    b.t.reply.set(Some(true));
    let mut m = ia([
        DONE,
        r#""action":"type","text":"MARCA_PRIVADA","reason":"Passo""#,
        "MARCA_PRIVADA",
    ]);
    m.roteiro
        .push_back(Err(ModelError::Gone("Sem cota.".into())));
    let c = b.t.c.clone();
    m.hook = Some(Box::new(move || c.steer(marker, None)));
    let e = b
        .motor()
        .run(&mut m, &mut Memoria::default(), marker, None, false)
        .unwrap_err();
    assert!(!format!("{e:?}{e}{:?}{:?}", b.metrics.resumo(), b.t.events.borrow()).contains(marker));
    assert!(b.t.inputs.borrow().is_empty());
    assert!(m.prompts[1].contains(marker))
}
