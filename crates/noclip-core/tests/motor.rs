#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::*,
    controle::{Controle, Input},
    medidas::Medidas,
    motor::*,
};

use std::rc::Rc;
use std::time::Duration;
mod apoio;
use apoio::*;
const P: Point = Point { x: 500, y: 500 };
const AT: Place = Place::Point(P);
fn ty(s: &str) -> Do {
    Do::Type {
        text: s.into(),
        clear: false,
        submit: false,
    }
}

fn run(m: &mut Motor<'_>, o: &mut Observation, d: Do) -> StepResult {
    m.run_step(&Action::new(d, ""), o, None, false).unwrap()
}

fn obs(m: &mut Motor<'_>) -> Observation {
    m.observe(false, true).unwrap()
}

fn click() -> Do {
    Do::Click(AT)
}

fn one(b: &mut Banco, d: Do) -> StepResult {
    let mut m = b.motor();
    let mut o = obs(&mut m);
    run(&mut m, &mut o, d)
}

fn cancel(b: &mut Banco, d: Do) {
    let mut m = b.motor();
    let mut o = obs(&mut m);
    let e = m
        .run_step(&Action::new(d, ""), &mut o, None, false)
        .err()
        .unwrap();
    assert_eq!(
        (e.code, e.stage, e.message.as_str()),
        ("NOCLIP-E01", "cancel", "Interrompido com Esc.")
    )
}

#[test]
fn test_mouse_usuario_pausa_retoma_sozinho_e_nao_pausa_de_novo() {
    let mut b = Banco::new();
    b.h.mid = Some(Box::new(|c| c.user_took_over(Input::Mouse)));
    assert!(matches!(one(&mut b, click()), StepResult::Reobserve(_)));
    assert_eq!(b.t.time.get(), 80);
    assert!(!b.t.c.paused());
    assert!(b.t.c.take_reobserve());
    one(&mut b, click());
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert!(
        matches!(&b.t.events.borrow()[1],Event::Activity{text,..}if text=="Você assumiu. Volto quando parar")
    )
}

#[test]
fn test_digitacao_usuario_pausa_e_so_retoma_com_resume() {
    let mut b = Banco::new();
    b.h.mid = Some(Box::new(|c| c.user_took_over(Input::Key)));
    b.t.schedule(320, Controle::resume);
    one(&mut b, ty("a"));
    assert_eq!(b.t.time.get(), 320);
    assert!(b.t.inputs.borrow().is_empty());
    assert!(
        matches!(&b.t.events.borrow()[1],Event::Activity{text,..}if text=="Você assumiu. Pausado.")
    )
}

fn com_papel(papel: &str) -> UIElement {
    UIElement {
        role: papel.into(),
        ..node()
    }
}

fn sem_foco() -> FocusInfo {
    FocusInfo {
        available: true,
        focused: true,
        role: "Window".into(),
        ..Default::default()
    }
}

fn no_campo() -> FocusInfo {
    FocusInfo {
        is_editable: true,
        role: "Edit".into(),
        ..sem_foco()
    }
}

#[test]
fn nao_digita_sem_campo_com_foco_e_avisa_uma_vez() {
    let mut b = Banco::new();
    b.s.nodes = vec![com_papel("Edit")];
    b.s.f = sem_foco();
    let t = Rc::clone(&b.t);
    let mut m = b.motor();
    let mut o = obs(&mut m);
    let antes = t.time.get();
    assert!(
        matches!(run(&mut m, &mut o, ty("Ana")),StepResult::Reobserve(s) if s.contains("Clique no campo"))
    );
    // Dá tempo de o campo recém-aberto receber o foco.
    assert!(t.time.get() - antes >= 120);
    assert!(b.t.inputs.borrow().is_empty());

    // Quem insiste digita: há programa que não conta o foco ao Windows.
    let mut m = b.motor();
    let mut o = obs(&mut m);
    assert!(matches!(
        run(&mut m, &mut o, ty("Ana")),
        StepResult::Reobserve(_)
    ));
    assert!(matches!(run(&mut m, &mut o, ty("Ana")), StepResult::Ok(_)));
    assert_eq!(b.t.inputs.borrow().len(), 1);
}

#[test]
fn digita_se_o_campo_abriu_agora_ou_a_tela_nao_mostra_campo() {
    // O foco chega ao campo enquanto o Noclip confere de novo.
    let mut b = Banco::new();
    b.s.nodes = vec![com_papel("Edit")];
    b.s.f = no_campo();
    b.s.focuses = [sem_foco()].into();
    assert!(matches!(one(&mut b, ty("Ana")), StepResult::Ok(_)));
    assert_eq!(b.t.inputs.borrow().len(), 1);

    // Jogo ou desenho, sem campo à vista; e programa que não responde ao Windows.
    for (nos, foco) in [
        (vec![com_papel("Button")], sem_foco()),
        (vec![com_papel("Edit")], FocusInfo::default()),
    ] {
        let mut b = Banco::new();
        b.s.nodes = nos;
        b.s.f = foco;
        assert!(matches!(one(&mut b, ty("Ana")), StepResult::Ok(_)));
        assert_eq!(b.t.inputs.borrow().len(), 1);
    }
}

#[test]
fn test_esc_cancela_na_espera_wait() {
    let mut b = Banco::new();
    b.t.schedule(40, Controle::esc);
    cancel(&mut b, Do::Wait(300))
}

#[test]
fn test_esc_cancela_na_pausa() {
    let mut b = Banco::new();
    b.t.c.pause();
    b.t.schedule(40, Controle::esc);
    cancel(&mut b, click());
    assert!(b.t.events.borrow().is_empty())
}

#[test]
fn test_esc_cancela_no_settle() {
    let mut b = Banco::new();
    b.t.schedule(1, Controle::esc);
    cancel(&mut b, click());
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn test_esc_cancela_em_dialog_ask_e_handoff() {
    for pw in [true, false] {
        let mut b = Banco::new();
        b.s.f.is_password = pw;
        b.s.f.available = true;
        b.t.schedule(20, Controle::esc);
        let mut m = b.motor();
        m.task.confirm_all = true;
        let mut o = obs(&mut m);
        assert!(
            matches!(m.run_step(&Action::new(ty("x"),""),&mut o,None,false),Err(e) if e.code=="NOCLIP-E01")
        );
        assert!(matches!(
            b.t.events.borrow().last(),
            Some(Event::Dismiss { .. })
        ))
    }
}

#[test]
fn test_esc_cancela_na_espera_de_open_app_e_begin_task_session_false() {
    let mut b = Banco::new();
    b.t.schedule(40, Controle::esc);
    cancel(&mut b, Do::OpenApp("Calculadora".into()));
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn test_esc_cancela_no_settle_apos_abrir_janela() {
    let mut b = Banco::new();
    b.s.new_window = true;
    b.t.schedule(1, Controle::esc);
    cancel(&mut b, Do::OpenApp("Calculadora".into()));
    assert_eq!(b.t.inputs.borrow().len(), 2)
}

#[test]
fn test_confirmacao_aceita_recusada_e_expirada() {
    for ok in [Some(true), Some(false), None] {
        let mut b = Banco::new();
        b.t.reply.set(ok);
        let mut m = b.motor();
        m.task.confirm_all = true;
        let mut o = obs(&mut m);
        let r = run(&mut m, &mut o, click());
        assert_eq!(matches!(r, StepResult::Done(..)), ok != Some(true));
        if ok.is_none() {
            assert_eq!(b.t.time.get(), 120000)
        }
        assert!(
            b.t.events
                .borrow()
                .iter()
                .any(|e| matches!(e, Event::Dismiss { .. }))
        )
    }
}

#[test]
fn test_aprovacao_nunca_e_reaproveitada_e_tela_muda_durante_confirmacao() {
    let mut b = Banco::new();
    b.s.frames = [0, 0, 255].into();
    let t = b.t.clone();
    t.reply.set(Some(true));
    let mut m = b.motor();
    m.task.confirm_all = true;
    let mut o = obs(&mut m);
    assert!(matches!(
        run(&mut m, &mut o, click()),
        StepResult::Reobserve(_)
    ));
    assert!(
        !t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Click(_)))
    );
    t.reply.set(None);
    t.c.answer(1, true);
    t.schedule(20, |c| {
        c.answer(1, true);
        c.answer(2, false);
        c.answer(2, true)
    });
    assert!(matches!(run(&mut m, &mut o, click()), StepResult::Done(..)));
    assert!(matches!(run(&mut m, &mut o, click()), StepResult::Done(..)));
    t.c.answer(3, true);
    assert!(matches!(run(&mut m, &mut o, click()), StepResult::Done(..)));
    assert_eq!(t.time.get(), 240020)
}

#[test]
fn botao_que_muda_com_o_ponteiro_em_cima_e_clicado() {
    let mut b = Banco::new();
    b.s.hits = ["Avançar", "Outro"]
        .map(|n| PointInfo {
            available: true,
            name: n.into(),
            role: "Button".into(),
            ..Default::default()
        })
        .into();
    one(&mut b, click());
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(b.s.hits.len(), 1)
}

#[test]
fn elemento_sem_resposta_usa_a_posicao_lida_e_id_errado_conta_falha() {
    let mut b = Banco::new();
    b.s.nodes.push(node());
    b.s.sem_verify = true;
    let mut m = b.motor();
    let mut o = obs(&mut m);
    run(&mut m, &mut o, Do::Click(Place::Element(1)));
    assert_eq!(m.task.actions_used, 1);
    assert_eq!(m.task.history, ["clicou em 'Avançar' → nada mudou"]);
    let r = run(&mut m, &mut o, Do::Click(Place::Element(9)));
    assert!(matches!(r, StepResult::Reobserve(_)));
    assert_eq!(m.task.consecutive_failures, 1);
    run(&mut m, &mut o, Do::FocusWindow(9));
    assert_eq!(m.task.consecutive_failures, 2);
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn campo_de_senha_pelo_numero_e_clicado() {
    let mut b = Banco::new();
    b.s.nodes.push(UIElement {
        role: "Edit".into(),
        password: true,
        ..node()
    });
    b.s.sem_verify = true;
    one(&mut b, Do::Click(Place::Element(1)));
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn retomar_religa_a_vigia() {
    let mut b = Banco::new();
    b.h.mid = Some(Box::new(|c| c.user_took_over(Input::Key)));
    b.t.schedule(80, Controle::resume);
    one(&mut b, click());
    assert_eq!(
        b.t.calls.borrow().iter().filter(|c| **c == "arm").count(),
        1
    )
}

#[test]
fn assumir_depois_de_digitar_nao_esquece_o_endereco() {
    let mut b = barra();
    b.h.depois = Some(Box::new(|c| c.user_took_over(Input::Mouse)));
    let c = b.t.c.clone();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    assert!(matches!(
        run(&mut m, &mut o, ty("evil")),
        StepResult::Reobserve(_)
    ));
    assert_eq!(m.task.actions_used, 1);
    assert_eq!(m.task.history[0], "digitou em 'Barra de endereços'");
    assert!(c.take_reobserve());
    assert!(matches!(
        run(&mut m, &mut o, ty(".com/leak?secret=123")),
        StepResult::Done(..)
    ))
}

#[test]
fn test_senha_com_handoff_e_until_na_thread_do_worker() {
    let mut b = Banco::new();
    b.s.f.available = true;
    b.s.focuses.push_back(FocusInfo {
        available: true,
        is_password: true,
        ..Default::default()
    });
    assert!(matches!(one(&mut b, ty("x")), StepResult::Reobserve(_)));
    assert_eq!(b.t.time.get(), 300);
    assert!(b.t.inputs.borrow().is_empty());
    assert!(matches!(&b.t.events.borrow()[1], Event::Handoff { .. }))
}

#[test]
fn test_app_bloqueado_nunca_executa() {
    let mut b = Banco::new();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    let d = Do::OpenApp("regedit".into());
    assert!(matches!(
        run(&mut m, &mut o, d.clone()),
        StepResult::Reobserve(_)
    ));
    assert!(matches!(run(&mut m, &mut o, d), StepResult::Limit(_)));
    assert!(b.t.inputs.borrow().is_empty());
    b.s.w.app = "regedit.exe".into();
    one(&mut b, click());
    assert!(b.t.inputs.borrow().is_empty())
}

#[test]
fn test_find_app_nome_canonico_julgado_pela_politica() {
    let mut b = Banco::new();
    b.s.canonical = Some("Prompt de Comando".into());
    b.t.reply.set(Some(false));
    assert!(matches!(
        one(&mut b, Do::OpenApp("meu-shell".into())),
        StepResult::Done(..)
    ));
    assert!(b.t.inputs.borrow().is_empty())
}

fn barra() -> Banco {
    let mut b = Banco::new();
    b.s.w.app = "chrome.exe".into();
    b.s.f = FocusInfo {
        available: true,
        focused: true,
        is_editable: true,
        role: "Edit".into(),
        name: "Barra de endereços".into(),
        ..Default::default()
    };
    b.t.reply.set(Some(false));
    b
}

#[test]
fn test_endereco_em_pedacos_e_colado_na_barra_tratado_no_enter() {
    let mut b = barra();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    run(&mut m, &mut o, Do::Hotkey("ctrl+v".into()));
    assert!(matches!(
        run(&mut m, &mut o, Do::Key("enter".into())),
        StepResult::Done(..)
    ));
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn test_endereco_digitado_em_pedacos_e_effect_do_modelo_so_aumentam_risco() {
    let mut b = barra();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    run(&mut m, &mut o, ty("evil"));
    assert!(matches!(
        run(&mut m, &mut o, ty(".com/leak?secret=123")),
        StepResult::Done(..)
    ));
    let mut a = Action::new(click(), "");
    a.effect = Effect::Pay;
    assert!(matches!(
        m.run_step(&a, &mut o, None, false),
        Ok(StepResult::Done(..))
    ))
}

#[test]
fn test_tempo_esperando_usuario_nao_conta_no_prazo_e_lote_interrompe_em_troca_de_janela() {
    let mut b = Banco::new();
    b.t.schedule(2000, |c| c.answer(1, true));
    b.s.fg_seq = [win(), WindowInfo { hwnd: 2, ..win() }].into();
    let mut m = b.motor();
    m.task.confirm_all = true;
    let mut o = obs(&mut m);
    run(&mut m, &mut o, click());
    assert_eq!(m.task.deadline, Duration::from_secs(2));
    assert!(matches!(
        run(&mut m, &mut o, ty("x")),
        StepResult::Reobserve(_)
    ))
}

#[test]
fn test_falha1_teclado_nao_digita_se_foco_mudou_entre_observacao_e_acao() {
    for n in [1, 2] {
        let mut b = Banco::new();
        b.s.fg_seq = vec![win(); n].into();
        b.s.w.hwnd = 2;
        one(&mut b, ty("x"));
        assert!(b.t.inputs.borrow().is_empty())
    }
}

#[test]
fn test_falha2_capsula_sobre_alvo_e_nao_mistura_de_fontes() {
    for own in [false, true] {
        let mut b = Banco::new();
        b.s.own = own;
        b.s.nodes.push(UIElement {
            name: "Comprar agora".into(),
            ..node()
        });
        b.s.hits.push_back(PointInfo {
            available: true,
            name: "Próxima página".into(),
            role: "ListItem".into(),
            ..Default::default()
        });
        b.t.reply.set(Some(false));
        assert!(matches!(one(&mut b, click()), StepResult::Done(..)));
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.s.hits.len(), usize::from(own))
    }
}

#[test]
fn test_clique_errado_e05_e_alvo_mudou_replanejam() {
    let mut b = Banco::new();
    b.h.fail = true;
    b.s.frames = [0, 0, 255, 255, 255, 0, 0].into();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    for _ in 0..2 {
        assert!(matches!(
            run(&mut m, &mut o, click()),
            StepResult::Reobserve(_)
        ))
    }
    assert!(matches!(run(&mut m, &mut o, click()), StepResult::Ok(_)));
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn test_clique_sem_efeito_nao_encerra_e_replaneja() {
    let mut b = Banco::new();
    assert!(matches!(one(&mut b,click()),StepResult::Reobserve(n)if n.contains("não mudou")))
}

#[test]
fn test_varios_turnos_trocando_de_janela() {
    let mut b = Banco::new();
    let mut m = b.motor();
    for d in [Do::FocusWindow(1), Do::SwitchTab(1)] {
        let mut o = obs(&mut m);
        assert!(matches!(run(&mut m, &mut o, d), StepResult::Reobserve(_)))
    }
    assert_eq!(m.task.actions_used, 2)
}

#[test]
fn test_laco_de_acoes_repetidas() {
    let mut b = Banco::new();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    for _ in 0..3 {
        run(&mut m, &mut o, click());
    }
    assert!(matches!(run(&mut m, &mut o, click()), StepResult::Limit(_)));
    assert_eq!(m.task.actions_used, 3)
}

#[test]
fn test_clique_em_video_nao_e_recusado() {
    let mut b = Banco::new();
    b.s.frames = [0, 255, 0, 255, 0].into();
    one(&mut b, click());
    assert_eq!(b.t.inputs.borrow().len(), 1)
}

#[test]
fn test_segunda_espera_vigia_a_tela_sem_chamar_o_modelo() {
    let mut b = Banco::new();
    b.s.frames = [0, 0, 255].into();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    run(&mut m, &mut o, Do::Wait(10));
    m.task.waiting = true;
    run(&mut m, &mut o, Do::Wait(10));
    assert_eq!(b.t.time.get(), 270)
}

#[test]
fn test_espera_entre_mensagens_nao_vira_vigia() {
    let mut b = Banco::new();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    m.task.waiting = true;
    m.task.outcome = "moved";
    run(&mut m, &mut o, Do::Wait(10));
    assert_eq!(b.t.time.get(), 10)
}

#[test]
fn test_cursor_piscando_nao_interrompe_a_vigia() {
    let mut b = Banco::new();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    o.img.bgrx[..4].fill(255);
    m.watch(&o).unwrap();
    assert_eq!(b.t.time.get(), 20000)
}

#[test]
fn test_previa_paralela_preserva_quadro_nativo_e_thread_com() {
    let mut b = Banco::new();
    b.s.frames.push_back(22);
    let o = b.motor().observe(true, true).unwrap();
    assert_eq!(o.img, frame(22));
    assert_eq!(o.image_block.unwrap().bytes, [22]);
    assert!(b.t.calls.borrow().windows(2).any(|w| w == ["mark", "grab"]))
}

#[test]
fn test_inspect_area_recebe_uniao_com_popups_e_som_limita_60() {
    for n in [60, 61] {
        let mut b = Banco::new();
        b.s.w.rect = Some(Rect { right: 30, ..R });
        b.s.pops = vec![2];
        b.s.rects = vec![R; 3];
        b.s.nodes = vec![node(); n];
        let o = b.motor().observe(true, true).unwrap();
        assert_eq!(o.region, R);
        assert_eq!(o.popups, [2]);
        assert_eq!(b.s.marks, if n == 60 { 60 } else { 0 })
    }
}

#[test]
fn controle_tres_threads() {
    let c = Controle::default();
    c.begin_task();
    let barrier = std::sync::Barrier::new(3);
    std::thread::scope(|s| {
        s.spawn(|| {
            for i in 0..10000 {
                barrier.wait();
                c.steer(i.to_string(), None);
                barrier.wait();
            }
        });
        s.spawn(|| {
            for _ in 0..10000 {
                barrier.wait();
                c.user_took_over(Input::Mouse);
                c.user_took_over(Input::Key);
                barrier.wait();
            }
        });
        let mut got = vec![];
        for _ in 0..10000 {
            barrier.wait();
            let _ = c.revision();
            barrier.wait();
            got.push(c.consume_steering().0);
            c.resume()
        }
        assert_eq!(got, (0..10000).map(|i| i.to_string()).collect::<Vec<_>>())
    });
    assert_eq!(c.revision(), 10000)
}

fn matrix(d: Do) {
    let trial = |at, kind: Option<Input>| {
        let mut b = Banco::new();
        b.s.new_window = true;
        b.s.changed = Some(false);
        b.cfg.settle_max_ms = 65;
        b.cfg.settle_poll_ms = 65;
        let t = b.t.clone();
        t.reply.set(Some(true));
        let mut m = b.motor();
        let mut o = obs(&mut m);
        t.reset();
        t.at.set(at);
        *t.hook.borrow_mut() = Some(Box::new(move |c| match kind {
            Some(i) => c.user_took_over(i),
            None => c.esc(),
        }));
        t.schedule(120, Controle::resume);
        let result = m.run_step(&Action::new(d.clone(), ""), &mut o, None, false);
        if at == 0 {
            assert!(result.is_ok());
            assert_eq!(m.task.actions_used, 1);
            assert!(!t.calls.borrow().contains(&"arm"));
            return t.count.get();
        }
        if kind.is_none() {
            assert!(
                matches!(result,Err(e)if e.code=="NOCLIP-E01"),
                "chamada {at}"
            )
        }
        assert!(t.hook.borrow().is_none());
        assert!(
            t.inputs.borrow().iter().all(|(i, _)| *i < at),
            "chamada {at} de {:?}",
            t.calls.borrow()
        );
        0
    };
    let n = trial(0, None);
    for at in 1..=n {
        for kind in [
            None,
            Some(Input::Mouse),
            Some(Input::Click),
            Some(Input::Key),
        ] {
            trial(at, kind);
        }
    }
}

macro_rules! matriz{($($nome:ident:$d:expr),*)=>{$(#[test]fn $nome(){matrix($d)})*}}
matriz!(vigia_clique:click(),vigia_duplo:Do::DoubleClick(AT),vigia_direito:Do::RightClick(AT),vigia_pairar:Do::Hover(AT),vigia_arrastar:Do::Drag{from:P,to:Point{x:200,y:300}},vigia_rolar:Do::Scroll{at:P,amount:1,axis:Axis::Vertical},vigia_digitar:ty("oi"),vigia_tecla:Do::Key("left".into()),vigia_atalho:Do::Hotkey("ctrl+a".into()),vigia_app:Do::OpenApp("Calculadora".into()),vigia_site:Do::OpenUrl("https://example.org".into()),vigia_janela:Do::FocusWindow(1),vigia_aba:Do::SwitchTab(1),vigia_esperar:Do::Wait(40));
#[test]
fn test_tarefa_longa_vai_ate_o_fim() {
    let mut b = Banco::new();
    b.cfg.settle_max_ms = 0;
    b.s.frames.push_back(0);
    for i in 0..130 {
        b.s.frames.extend([
            if i % 2 == 0 { 0 } else { 255 },
            if i % 2 == 0 { 255 } else { 0 },
        ])
    }
    let mut m = b.motor();
    let mut o = obs(&mut m);
    for i in 0..130 {
        let d = Do::Click(Place::Point(Point {
            x: 100 + 4 * i,
            y: 300,
        }));
        run(&mut m, &mut o, d);
    }
    assert_eq!(m.task.actions_used, 130)
}

#[test]
fn test_repetir_o_que_da_certo_nao_e_laco() {
    let mut b = Banco::new();
    b.cfg.settle_max_ms = 0;
    b.s.frames.push_back(0);
    for _ in 0..10 {
        b.s.frames.extend([0, 0, 255, 255, 255, 0])
    }
    let mut m = b.motor();
    let mut o = obs(&mut m);
    for _ in 0..20 {
        run(&mut m, &mut o, click());
        run(&mut m, &mut o, ty("oi"));
    }
    assert_eq!(m.task.actions_used, 40)
}

#[test]
fn test_abrir_e_fechar_o_mesmo_menu_conta_como_parado() {
    let mut b = Banco::new();
    b.cfg.settle_max_ms = 0;
    b.s.frames = [0, 0, 255, 255, 0, 0, 255].into();
    let mut m = b.motor();
    let mut o = obs(&mut m);
    for expected in ["moved", "moved", "again"] {
        m.task.outcome = "";
        run(&mut m, &mut o, click());
        assert_eq!(m.task.outcome, expected)
    }
}

#[test]
fn test_steer_no_meio_descarta_proposta_antiga() {
    let mut b = Banco::new();
    b.h.mid = Some(Box::new(|c| c.steer("outro alvo", None)));
    let mut m = b.motor();
    let mut o = obs(&mut m);
    assert!(matches!(
        run(&mut m, &mut o, click()),
        StepResult::Reobserve(_)
    ));
    assert_eq!(m.controle.consume_steering().0, "outro alvo");
    assert!(matches!(
        run(&mut m, &mut o, click()),
        StepResult::Reobserve(_)
    ));
    assert!(b.t.inputs.borrow().is_empty())
}

#[test]
fn atalho_confere_campo_no_gesto() {
    let mut b = Banco::new();
    let field = UIElement {
        role: "Edit".into(),
        ..node()
    };
    let good = FocusInfo {
        available: true,
        focused: true,
        is_editable: true,
        name: field.name.clone(),
        role: field.role.clone(),
        runtime_id: field.runtime_id.clone(),
        ..Default::default()
    };
    b.s.focuses = [good.clone(), good].into();
    let mut m = b.motor();
    m.task.search_field = Some(field);
    let mut o = obs(&mut m);
    assert!(matches!(
        m.run_step(&Action::new(ty("x"), ""), &mut o, None, true),
        Ok(StepResult::Reobserve(_))
    ));
    assert!(b.t.inputs.borrow().is_empty());
    assert!(b.t.calls.borrow().contains(&"type"))
}

#[test]
fn atalho_confere_botao_no_gesto() {
    for mudou in [true, false] {
        let mut b = Banco::new();
        b.s.nodes.push(node());
        let good = PointInfo {
            available: true,
            name: node().name,
            role: node().role,
            ..Default::default()
        };
        b.s.hits = [
            good.clone(),
            PointInfo {
                is_enabled: !mudou,
                ..good
            },
        ]
        .into();
        let mut m = b.motor();
        let mut o = obs(&mut m);
        let result = m.run_step(
            &Action::new(Do::Click(Place::Element(1)), ""),
            &mut o,
            None,
            true,
        );
        assert_eq!(matches!(result, Ok(StepResult::Ok(_))), !mudou);
        assert_eq!(b.t.inputs.borrow().len(), usize::from(!mudou));
        assert!(b.t.calls.borrow().contains(&"click"));
        assert!(!b.t.calls.borrow().contains(&"sleep"))
    }
}

#[test]
fn handoff_expira_e_desarma_so_a_vigia() {
    let mut b = Banco::new();
    b.s.f.is_password = true;
    b.s.f.available = true;
    b.t.schedule(20, |c| c.user_took_over(Input::Click));
    assert!(matches!(one(&mut b, ty("x")), StepResult::Limit(_)));
    assert_eq!(b.t.time.get(), 300000);
    assert!(!b.t.c.paused());
    assert!(matches!(
        b.t.events.borrow().last(),
        Some(Event::Dismiss { .. })
    ));
    b.t.c.user_took_over(Input::Click);
    assert!(b.t.c.paused())
}

#[test]
fn settle_consulta_marca_e_fotografa_se_indeterminado() {
    for changed in [None, Some(false), Some(true)] {
        let mut b = Banco::new();
        b.s.changed = changed;
        one(&mut b, ty("x"));
        let calls = b.t.calls.borrow();
        assert!(calls.contains(&"changed_since"));
        assert_eq!(
            calls.iter().filter(|s| **s == "grab").count() == 2,
            changed == Some(false)
        );
        for (i, n) in calls.iter().enumerate() {
            if *n == "grab" {
                assert_eq!(calls[i - 1], "mark")
            }
        }
    }
}

#[test]
fn cancelamento_durante_vigia_e_restless() {
    for wait in [true, false] {
        let mut b = Banco::new();
        b.s.frames = [0, if wait { 0 } else { 255 }].into();
        b.t.schedule(40, Controle::esc);
        let mut m = b.motor();
        let mut o = obs(&mut m);
        let r = if wait {
            m.watch(&o)
        } else {
            m.run_step(&Action::new(click(), ""), &mut o, None, false)
                .map(|_| ())
        };
        assert!(matches!(r,Err(e) if e.code=="NOCLIP-E01"));
        assert_eq!(b.t.time.get(), 40)
    }
}
