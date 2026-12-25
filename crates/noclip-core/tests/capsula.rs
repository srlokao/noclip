#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use noclip_core::agente::{Agente, AvisoAgente};
use noclip_core::capsula::{
    AUDIO_STEER, AUDIO_TASK, AgenteVisto, Area, Controller, Field, HIGHLIGHT_DURATION, MAX_LEVELS,
    MAX_TASK_CHARS, MENU_DURATION, MENU_FORA_DURATION, Machine, Out, Preference, RESULT_DURATION,
    TEXT_FADE_MS, THINKING, appear_ms,
};
use noclip_core::config::Config;
use noclip_core::contrato::{
    Command, Connection, Decision, DoneKind, Event, Icon, Level, Mode, Phase, Provedor, View,
};
use noclip_core::estado::Estado;
use noclip_core::voz::Wav;

struct FakeClock {
    now: Duration,
}

impl FakeClock {
    fn new(secs: u64) -> Self {
        Self {
            now: Duration::from_secs(secs),
        }
    }

    fn now(&self) -> Duration {
        self.now
    }

    fn advance_ms(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
    }
}

fn make_controller() -> Controller {
    let mut cfg = Config::default();
    cfg.enable_audio = true;
    cfg.enable_overlay = true;
    Controller::new(&cfg, &Estado::default(), false, false, true)
}

fn connect(ctrl: &mut Controller, clock: &FakeClock, audio: bool) {
    let _ = ctrl.take_effects();
    ctrl.login();
    let effects = ctrl.take_effects();
    let attempt = match effects.as_slice() {
        [
            Out::Send(Command::Connect {
                attempt,
                download: false,
            }),
        ] => *attempt,
        outro => panic!("esperava Connect {{ download: false }}, veio {outro:?}"),
    };
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Connected {
                model: "Gemini Test".to_owned(),
                audio,
            },
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    assert!(ctrl.machine.connected);
}

fn confirm_decision(question: &str, detail: &str, ok_label: &str, icon: Icon) -> Decision {
    Decision {
        level: Level::Confirm,
        question: question.to_owned(),
        detail: detail.to_owned(),
        ok_label: ok_label.to_owned(),
        icon,
        effect: noclip_core::contrato::Effect::None,
    }
}

// --------------------------------------------------------------------------- MachineTests

#[test]
fn machine_transitions_and_serials() {
    let mut m = Machine::default();
    m.hint = "Ctrl+Alt+M".to_owned();
    m.audio = true;
    assert_eq!(m.mode, Mode::Fazer);
    assert_eq!(m.view, View::Desconectado);

    let s0 = m.view_serial;
    m.show(View::Entrada);
    assert_eq!(m.view_serial, s0 + 1);
    m.show(View::Entrada);
    assert_eq!(m.view_serial, s0 + 1);

    m.start_task();
    assert!(m.busy);
    assert_eq!(m.view, View::Trabalhando);
    let ts = m.text_serial;
    m.activity("Abrindo YouTube", Some(Icon::Globo), Some(Phase::Agindo));
    assert_eq!(m.text_serial, ts + 1);
    assert_eq!(m.prev_text, THINKING);
    assert_eq!(m.view_prev_text(), THINKING);
    m.activity("Abrindo YouTube", None, Some(Phase::Pausado));
    assert_eq!(m.text_serial, ts + 1);
    assert!(m.paused);
    assert_eq!(m.view_phase(), Phase::Pausado);

    m.finish(DoneKind::Done, "Concluído.");
    assert!(!m.busy);
    assert_eq!(m.view, View::Pronto);
    assert_eq!(m.result, "Concluído.");
    assert_eq!(m.view_text(), "Concluído.");
    assert_eq!(m.view_prev_text(), "");

    m.finish(DoneKind::Ask, "Qual conta?");
    assert_eq!(m.view, View::Pergunta);
    assert_eq!(m.question, "Qual conta?");

    m.finish(DoneKind::Error, "Falhou.");
    assert_eq!(m.view, View::Erro);
    let s_err = m.view_serial;
    m.finish(DoneKind::Error, "Falhou de novo.");
    assert_eq!(m.view_serial, s_err + 1);

    m.listen();
    assert_eq!(m.view, View::Ouvindo);
    m.stop_listening();
    assert_eq!(m.view, View::Erro);
}

#[test]
fn machine_derived_readers_for_every_view() {
    let mut m = Machine::default();
    m.hint = "Ctrl+Alt+M".to_owned();
    m.audio = true;
    m.connected = true;
    m.model = "Gemini".to_owned();
    m.text = "Trabalhando".to_owned();
    m.prev_text = "Anterior".to_owned();
    m.icon = Some(Icon::Globo);
    m.phase = Phase::Agindo;
    m.result = "Tudo certo".to_owned();
    m.question = "Qual arquivo?".to_owned();
    m.detail = "relatorio.docx".to_owned();
    m.card_icon = Icon::Email;
    m.card_text = "Digite sua senha.".to_owned();
    m.agente = Some(AgenteVisto {
        texto: "Claude: Lendo a.rs".to_owned(),
        icone: Icon::Olho,
    });

    for &view in View::TODOS {
        m.show(view);
        match view {
            View::Pronto | View::Erro => assert_eq!(m.view_text(), "Tudo certo"),
            View::Assumir => assert_eq!(m.view_text(), "Digite sua senha."),
            View::Agente => assert_eq!(m.view_text(), "Claude: Lendo a.rs"),
            _ => assert_eq!(m.view_text(), "Trabalhando"),
        }
        if view == View::Trabalhando {
            assert_eq!(m.view_prev_text(), "Anterior");
        } else {
            assert_eq!(m.view_prev_text(), "");
        }
        if view == View::Confirmar {
            assert_eq!(m.view_icon(), Some(Icon::Email));
        } else if view == View::Agente {
            assert_eq!(m.view_icon(), Some(Icon::Olho));
            assert_eq!(m.view_phase(), Phase::Pensando);
        } else {
            assert_eq!(m.view_icon(), Some(Icon::Globo));
        }
    }
}

// --------------------------------------------------------------------------- MotionTests

#[test]
fn appear_durations_by_view_and_text_fade() {
    assert_eq!(TEXT_FADE_MS, 200);
    assert_eq!(appear_ms(View::Erro), 450);
    assert_eq!(appear_ms(View::Pronto), 550);
    for &view in View::TODOS {
        if !matches!(view, View::Erro | View::Pronto) {
            assert_eq!(appear_ms(view), 220, "vista {view:?}");
        }
    }
}

// --------------------------------------------------------------------------- ControllerTests

#[test]
fn prints_option_is_saved_and_rebuilds_the_window() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    assert!(!ctrl.machine.visible);

    ctrl.click(Area::Capture, Field::default(), clock.now());
    assert!(ctrl.machine.visible);
    assert_eq!(
        ctrl.take_effects(),
        vec![
            Out::Remember(Preference::VisibleInCapture(true)),
            Out::Rebuild,
        ]
    );

    // Vale na próxima abertura quando vem no Estado.
    let mut estado = Estado::default();
    estado.visible_in_capture = true;
    let ctrl2 = Controller::new(&Config::default(), &estado, false, false, true);
    assert!(ctrl2.machine.visible);

    ctrl.click(Area::Capture, Field::default(), clock.now());
    assert!(!ctrl.machine.visible);
    assert_eq!(
        ctrl.take_effects(),
        vec![
            Out::Remember(Preference::VisibleInCapture(false)),
            Out::Rebuild,
        ]
    );
}

#[test]
fn login_button_names_the_chosen_provider() {
    let mut cfg_gemini = Config::default();
    cfg_gemini.agent_provider = "gemini".to_owned();
    let ctrl = Controller::new(&cfg_gemini, &Estado::default(), false, false, true);
    assert_eq!(ctrl.machine.login, None);

    let mut cfg_claude = Config::default();
    cfg_claude.agent_provider = "claude".to_owned();
    let ctrl_claude = Controller::new(&cfg_claude, &Estado::default(), false, false, true);
    assert_eq!(
        ctrl_claude.machine.login.as_deref(),
        Some("Conectar ao Claude")
    );

    let mut cfg_codex = Config::default();
    cfg_codex.agent_provider = "codex".to_owned();
    let ctrl_codex = Controller::new(&cfg_codex, &Estado::default(), false, false, true);
    assert_eq!(
        ctrl_codex.machine.login.as_deref(),
        Some("Conectar ao Codex")
    );
}

#[test]
fn idle_island_replays_its_entrance_when_the_pointer_comes_and_goes() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    assert_eq!(ctrl.machine.view, View::Parado);
    let serial = ctrl.machine.view_serial;

    ctrl.hover(Some(Area::Bar), clock.now());
    assert_eq!(ctrl.machine.view_serial, serial + 1);
    ctrl.hover(Some(Area::Bar), clock.now());
    assert_eq!(ctrl.machine.view_serial, serial + 1);
    ctrl.hover(None, clock.now());
    assert_eq!(ctrl.machine.view_serial, serial + 2);
}

#[test]
fn first_use_never_auto_connects_or_downloads() {
    let mut ctrl = make_controller();
    ctrl.auto_connect(false);
    assert_eq!(ctrl.machine.view, View::Desconectado);
    assert!(!ctrl.connecting());
    assert!(ctrl.take_effects().is_empty());
}

#[test]
fn auto_connect_only_when_logged_in_and_missing_returns_quietly() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.auto_connect(true);
    let effects = ctrl.take_effects();
    assert_eq!(
        effects,
        vec![Out::Send(Command::Connect {
            attempt: 1,
            download: false,
        })]
    );
    assert_eq!(ctrl.machine.view, View::Trabalhando);

    // Missing em auto_connect volta quieto para desconectado, sem cartão e sem erro.
    ctrl.on_event(
        Event::Connection {
            attempt: 1,
            state: Connection::Missing {
                text: "Faltando".to_owned(),
                can_download: true,
            },
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Desconectado);
    assert!(!ctrl.connecting());
    assert!(!ctrl.has_card());
    assert!(ctrl.take_effects().is_empty());

    // Segunda tentativa com sucesso conecta e lembra logged_in=true.
    ctrl.auto_connect(true);
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: 2,
            state: Connection::Connected {
                model: "Gemini Test".to_owned(),
                audio: true,
            },
        },
        clock.now(),
    );
    assert!(ctrl.machine.connected);
    assert_eq!(ctrl.machine.view, View::Parado);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Remember(Preference::LoggedIn(true))]
    );
}

#[test]
fn download_refused_never_downloads() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.login();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: 1,
            state: Connection::Missing {
                text: String::new(),
                can_download: true,
            },
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert_eq!(ctrl.machine.question, "Baixar o agente do Google?");
    assert_eq!(
        ctrl.machine.detail,
        "São 333 MB do Google. O login e a cota ficam com o Google."
    );
    assert_eq!(ctrl.machine.ok_label, "Baixar");
    assert_eq!(ctrl.machine.card_icon, Icon::Baixar);

    // Recusa via botão cancelar vale imediatamente (sem guard) e envia Disconnect.
    ctrl.click(Area::Cancel, Field::default(), clock.now());
    assert!(!ctrl.connecting());
    assert_eq!(ctrl.machine.view, View::Desconectado);
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Disconnect)]);

    // Recusa via Esc também cancela e envia Disconnect.
    ctrl.login();
    let attempt2 = ctrl.current_attempt();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: attempt2,
            state: Connection::Missing {
                text: String::new(),
                can_download: true,
            },
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Confirmar);
    ctrl.escape(Field::default(), clock.now());
    assert!(!ctrl.connecting());
    assert_eq!(ctrl.machine.view, View::Desconectado);
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Disconnect)]);
}

#[test]
fn download_confirmed_after_guard_installs_and_connects() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.login();
    let attempt = ctrl.current_attempt();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Missing {
                text: String::new(),
                can_download: true,
            },
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Confirmar);

    // Antes de 0,40 s (0,39 s): ignorado.
    clock.advance_ms(390);
    ctrl.click(Area::Confirm, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert!(ctrl.take_effects().is_empty());

    // Aos 0,40 s exatos: aceita com a MESMA tentativa e download: true.
    clock.advance_ms(10);
    ctrl.click(Area::Confirm, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert_eq!(ctrl.machine.text, "Baixando o agente do Google…");
    assert_eq!(ctrl.machine.icon, Some(Icon::Baixar));
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Connect {
            attempt,
            download: true,
        })]
    );

    // Progresso muda text sem crossfade.
    let ts = ctrl.machine.text_serial;
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Progress {
                text: "Baixando o agente do Google · 333 / 333 MB".to_owned(),
            },
        },
        clock.now(),
    );
    assert_eq!(
        ctrl.machine.text,
        "Baixando o agente do Google · 333 / 333 MB"
    );
    assert_eq!(ctrl.machine.text_serial, ts);

    // Conecta.
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Connected {
                model: "Gemini Test".to_owned(),
                audio: true,
            },
        },
        clock.now(),
    );
    assert!(ctrl.machine.connected);
    assert_eq!(ctrl.machine.view, View::Parado);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Remember(Preference::LoggedIn(true))]
    );
}

#[test]
fn send_activity_done_auto_collapse_and_hover_pause() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("abre o youtube", clock.now()));
    let task = ctrl.current_task();
    let effects = ctrl.take_effects();
    assert!(effects.contains(&Out::ReleaseFocus));
    assert!(effects.contains(&Out::ClearEntry));
    assert!(effects.contains(&Out::Send(Command::Run {
        task,
        text: "abre o youtube".to_owned(),
        mode: Mode::Fazer,
        audio: None,
    })));

    ctrl.on_event(
        Event::Activity {
            task,
            text: "Abrindo YouTube".to_owned(),
            icon: Some(Icon::Globo),
            phase: Phase::Agindo,
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.text, "Abrindo YouTube");
    assert_eq!(ctrl.machine.icon, Some(Icon::Globo));

    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Done,
            text: "Abri o YouTube.".to_owned(),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Pronto);
    assert_eq!(ctrl.machine.result, "Abri o YouTube.");
    assert_eq!(ctrl.next_deadline(), Some(clock.now() + RESULT_DURATION));

    // Hover pausa o recolhimento; sair retoma o que faltava (4 s).
    clock.advance_ms(2000);
    ctrl.hover(Some(Area::Bar), clock.now());
    assert_eq!(ctrl.next_deadline(), None);
    clock.advance_ms(5000);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Pronto);

    ctrl.hover(None, clock.now());
    assert_eq!(
        ctrl.next_deadline(),
        Some(clock.now() + Duration::from_secs(4))
    );

    // Entra de novo depois de 3,5 s (faltavam 0,5 s -> piso de 1,5 s ao sair).
    clock.advance_ms(3500);
    ctrl.hover(Some(Area::Bar), clock.now());
    assert_eq!(ctrl.next_deadline(), None);
    ctrl.hover(None, clock.now());
    assert_eq!(
        ctrl.next_deadline(),
        Some(clock.now() + Duration::from_millis(1500))
    );

    clock.advance_ms(1499);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Pronto);
    clock.advance_ms(1);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Parado);
}

#[test]
fn ask_result_opens_pergunta_and_limit_error_counts_chars_not_bytes() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("manda oi pro joao", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Ask,
            text: "Qual dos dois contatos?".to_owned(),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Pergunta);
    assert_eq!(ctrl.machine.question, "Qual dos dois contatos?");
    assert_eq!(ctrl.next_deadline(), None);

    // 3000 caracteres multi-byte (6000 bytes) é aceito!
    let exato = "é".repeat(MAX_TASK_CHARS);
    assert!(exato.len() > MAX_TASK_CHARS);
    assert!(ctrl.send(&exato, clock.now()));
    let task2 = ctrl.current_task();
    ctrl.on_event(
        Event::Done {
            task: task2,
            kind: DoneKind::Done,
            text: "Ok".to_owned(),
        },
        clock.now(),
    );

    // 3001 caracteres vira erro.
    let longo = "é".repeat(MAX_TASK_CHARS + 1);
    assert!(!ctrl.send(&longo, clock.now()));
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(
        ctrl.machine.result,
        "Pedido muito longo: no máximo 3.000 caracteres."
    );
}

#[test]
fn steer_pause_resume_and_escape_suppression_window() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("pesquisa musica", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Trabalhando);

    // Clicar na barra abre o campo, envia Pause e mostra atividade de pausa com Mao.
    ctrl.click(Area::Bar, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);
    assert!(ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Ajustando o pedido…");
    assert_eq!(ctrl.machine.icon, Some(Icon::Mao));
    assert_eq!(ctrl.machine.phase, Phase::Pausado);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Pause), Out::WantFocus]
    );

    // Menu bloqueado durante tarefa.
    ctrl.click(Area::More, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);

    // Esc fecha o campo e retoma.
    ctrl.escape(
        Field {
            text: "",
            focused: true,
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Retomando…");
    assert_eq!(ctrl.machine.phase, Phase::Pensando);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::ReleaseFocus, Out::Send(Command::Resume)]
    );

    // Esc duplicado dentro de 150 ms (149 ms) NÃO cancela a tarefa.
    clock.advance_ms(149);
    ctrl.escape(Field::default(), clock.now());
    assert!(ctrl.machine.busy);
    assert!(ctrl.take_effects().is_empty());

    // Aos 150 ms exatos, Esc já volta a valer e cancela a tarefa.
    clock.advance_ms(1);
    ctrl.escape(Field::default(), clock.now());
    assert!(!ctrl.machine.busy);
    assert_eq!(ctrl.machine.view, View::Parado);
    assert!(ctrl.take_effects().contains(&Out::Send(Command::Cancel)));

    // Steer envia correção e volta para trabalhando.
    assert!(ctrl.send("tarefa 2", clock.now()));
    let task2 = ctrl.current_task();
    let _ = ctrl.take_effects();
    ctrl.click(Area::Bar, Field::default(), clock.now());
    let _ = ctrl.take_effects();
    assert!(ctrl.send("coloca jazz em vez de rock", clock.now()));
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Ajustando o pedido…");
    assert_eq!(ctrl.machine.phase, Phase::Pensando);
    assert_eq!(
        ctrl.take_effects(),
        vec![
            Out::ReleaseFocus,
            Out::ClearEntry,
            Out::Send(Command::Steer {
                text: "coloca jazz em vez de rock".to_owned(),
                audio: None,
            }),
        ]
    );

    // Botão pausar usa "Pausado", Mao, Pausado; clicar de novo retoma.
    ctrl.click(Area::Pause, Field::default(), clock.now());
    assert!(ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Pausado");
    assert_eq!(ctrl.machine.icon, Some(Icon::Mao));
    assert_eq!(ctrl.machine.phase, Phase::Pausado);
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Pause)]);

    ctrl.click(Area::Pause, Field::default(), clock.now());
    assert!(!ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Retomando…");
    assert_eq!(ctrl.machine.phase, Phase::Pensando);
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Resume)]);

    ctrl.on_event(
        Event::Done {
            task: task2,
            kind: DoneKind::Done,
            text: "Pronto.".to_owned(),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Pronto);
    assert_ne!(task, task2);
}

#[test]
fn cancel_task_escape_confirmation_and_card_guard_boundary() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("enviar", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    ctrl.on_event(
        Event::Confirm {
            task,
            id: 10,
            decision: confirm_decision("Enviar mensagem?", "Oi", "Enviar", Icon::Email),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert_eq!(ctrl.take_effects(), vec![Out::ReleaseFocus]);

    // Esc recusa imediatamente.
    ctrl.escape(Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Answer { id: 10, ok: false })]
    );

    // Segundo cartão: Confirm bloqueado em 0,39 s e aceito em 0,40 s.
    ctrl.on_event(
        Event::Confirm {
            task,
            id: 11,
            decision: confirm_decision("Enviar 2?", "", "Enviar", Icon::Email),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    clock.advance_ms(390);
    ctrl.click(Area::Confirm, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert!(ctrl.take_effects().is_empty());

    clock.advance_ms(10);
    ctrl.click(Area::Confirm, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Answer { id: 11, ok: true })]
    );

    // Handoff: Continue também respeita 0,39 s / 0,40 s.
    ctrl.on_event(
        Event::Handoff {
            task,
            id: 12,
            text: "Digite sua senha.".to_owned(),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Assumir);
    clock.advance_ms(390);
    ctrl.click(Area::Continue, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Assumir);
    clock.advance_ms(10);
    ctrl.click(Area::Continue, Field::default(), clock.now());
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Answer { id: 12, ok: true })]
    );

    // Cancelar com cartão aberto limpa o cartão e envia Cancel.
    ctrl.on_event(
        Event::Confirm {
            task,
            id: 13,
            decision: confirm_decision("Apagar?", "", "", Icon::Lixeira),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    ctrl.cancel_task();
    assert!(!ctrl.has_card());
    assert_eq!(ctrl.machine.view, View::Parado);
    assert!(ctrl.machine.connected);
    assert!(ctrl.take_effects().contains(&Out::Send(Command::Cancel)));
}

#[test]
fn dismiss_and_close_with_open_dialog() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("senha", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    ctrl.on_event(
        Event::Handoff {
            task,
            id: 42,
            text: "Digite sua senha.".to_owned(),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Assumir);

    // Dismiss de id errado é ignorado.
    ctrl.on_event(Event::Dismiss { id: 999 }, clock.now());
    assert_eq!(ctrl.machine.view, View::Assumir);
    assert!(ctrl.has_card());

    // Dismiss do id certo fecha o cartão.
    ctrl.on_event(Event::Dismiss { id: 42 }, clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.has_card());

    // Fechar com handoff aberto envia Quit e limpa estado.
    ctrl.on_event(
        Event::Handoff {
            task,
            id: 43,
            text: "Esperando usuário.".to_owned(),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    ctrl.close();
    assert!(!ctrl.has_card());
    assert!(!ctrl.machine.busy);
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Quit)]);
}

#[test]
fn item6_stale_task_attempt_and_card_events_ignored_without_reply() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("tarefa 1", clock.now()));
    let task1 = ctrl.current_task();
    let _ = ctrl.take_effects();
    ctrl.cancel_task();
    let _ = ctrl.take_effects();

    assert!(ctrl.send("tarefa 2", clock.now()));
    let _task2 = ctrl.current_task();
    let _ = ctrl.take_effects();

    // Confirm, Handoff, Activity e Done da tarefa antiga são ignorados sem responder.
    ctrl.on_event(
        Event::Confirm {
            task: task1,
            id: 77,
            decision: confirm_decision("Velho?", "", "Ok", Icon::Alerta),
        },
        clock.now(),
    );
    ctrl.on_event(
        Event::Handoff {
            task: task1,
            id: 78,
            text: "Velho".to_owned(),
        },
        clock.now(),
    );
    ctrl.on_event(
        Event::Activity {
            task: task1,
            text: "Velho".to_owned(),
            icon: None,
            phase: Phase::Agindo,
        },
        clock.now(),
    );
    ctrl.on_event(
        Event::Done {
            task: task1,
            kind: DoneKind::Done,
            text: "Velho".to_owned(),
        },
        clock.now(),
    );
    assert!(ctrl.take_effects().is_empty());
    assert!(ctrl.machine.busy);
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.has_card());

    // Tentativa antiga de conexão é ignorada.
    let old_attempt = ctrl.current_attempt();
    ctrl.disconnect();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: old_attempt,
            state: Connection::Connected {
                model: "Fantasma".to_owned(),
                audio: true,
            },
        },
        clock.now(),
    );
    assert!(!ctrl.machine.connected);
    assert_eq!(ctrl.machine.view, View::Desconectado);
}

#[test]
fn item7_missing_without_download_audio_capability_and_cancel_connect() {
    let clock = FakeClock::new(100);
    let mut cfg = Config::default();
    cfg.enable_audio = true;
    let mut ctrl = Controller::new(&cfg, &Estado::default(), false, false, true);

    // Missing com can_download=false vira erro com o texto recebido.
    ctrl.login();
    let attempt1 = ctrl.current_attempt();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: attempt1,
            state: Connection::Missing {
                text: "CLI do Claude não encontrado.".to_owned(),
                can_download: false,
            },
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(ctrl.machine.result, "CLI do Claude não encontrado.");
    assert!(!ctrl.connecting());

    // cancel_connect envia Disconnect e invalida tentativa.
    ctrl.login();
    let attempt2 = ctrl.current_attempt();
    let _ = ctrl.take_effects();
    ctrl.cancel_connect();
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Disconnect)]);
    assert_eq!(ctrl.machine.view, View::Desconectado);
    ctrl.on_event(
        Event::Connection {
            attempt: attempt2,
            state: Connection::Connected {
                model: "Tarde demais".to_owned(),
                audio: true,
            },
        },
        clock.now(),
    );
    assert!(!ctrl.machine.connected);

    // Connected com modelo sem áudio desliga machine.audio mesmo com config=true.
    ctrl.login();
    let attempt3 = ctrl.current_attempt();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt: attempt3,
            state: Connection::Connected {
                model: "Sem Audio".to_owned(),
                audio: false,
            },
        },
        clock.now(),
    );
    assert!(ctrl.machine.connected);
    assert!(!ctrl.machine.audio);
}

#[test]
fn item8_disconnected_with_and_without_task() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();

    // 1. Disconnected durante tarefa + Done::Done -> mostra resultado e fica desconectado.
    connect(&mut ctrl, &clock, true);
    let attempt = ctrl.current_attempt();
    assert!(ctrl.send("faz algo", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Disconnected,
        },
        clock.now(),
    );
    assert!(!ctrl.machine.connected);
    assert!(ctrl.machine.busy);
    assert_eq!(ctrl.machine.view, View::Trabalhando);

    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Done,
            text: "Terminou antes de cair.".to_owned(),
        },
        clock.now(),
    );
    assert!(!ctrl.machine.busy);
    assert!(!ctrl.machine.connected);
    assert_eq!(ctrl.machine.view, View::Pronto);
    assert_eq!(ctrl.machine.result, "Terminou antes de cair.");

    // 2. Disconnected durante tarefa + Done::Ask -> vira erro de conexão encerrada.
    connect(&mut ctrl, &clock, true);
    let attempt = ctrl.current_attempt();
    assert!(ctrl.send("pergunta", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Disconnected,
        },
        clock.now(),
    );
    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Ask,
            text: "Qual?".to_owned(),
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(ctrl.machine.result, "A conexão com o agente foi encerrada.");

    // 3. Sem tarefa em Pergunta -> vira erro de conexão encerrada.
    connect(&mut ctrl, &clock, true);
    let attempt = ctrl.current_attempt();
    assert!(ctrl.send("oi", clock.now()));
    let task = ctrl.current_task();
    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Ask,
            text: "Qual?".to_owned(),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Pergunta);
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Disconnected,
        },
        clock.now(),
    );
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(ctrl.machine.result, "A conexão com o agente foi encerrada.");

    // 4. Sem tarefa em Ouvindo -> cancela gravação, solta foco e vai para Desconectado.
    connect(&mut ctrl, &clock, true);
    let attempt = ctrl.current_attempt();
    ctrl.mic_down(clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Ouvindo);
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Disconnected,
        },
        clock.now(),
    );
    assert!(!ctrl.recording());
    assert_eq!(ctrl.machine.view, View::Desconectado);
    let effects = ctrl.take_effects();
    assert!(effects.contains(&Out::CancelRecording));
    assert!(effects.contains(&Out::ReleaseFocus));

    // 5. Sem tarefa em Pronto -> o cartão fica.
    connect(&mut ctrl, &clock, true);
    let attempt = ctrl.current_attempt();
    assert!(ctrl.send("oi", clock.now()));
    let task = ctrl.current_task();
    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Done,
            text: "Feito.".to_owned(),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Pronto);
    ctrl.on_event(
        Event::Connection {
            attempt,
            state: Connection::Disconnected,
        },
        clock.now(),
    );
    assert!(!ctrl.machine.connected);
    assert_eq!(ctrl.machine.view, View::Pronto);
    assert_eq!(ctrl.machine.result, "Feito.");
}

#[test]
fn item10a_card_while_steering_resumes_on_answer_and_on_dismiss() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("tarefa", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    // Abre campo de correção -> pausa o motor.
    ctrl.open_entry();
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Send(Command::Pause), Out::WantFocus]
    );

    // Cartão chega com campo aberto; responder envia Answer E Resume!
    ctrl.on_event(
        Event::Confirm {
            task,
            id: 1,
            decision: confirm_decision("Confirmar?", "", "Sim", Icon::Alerta),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    clock.advance_ms(500);
    ctrl.click(Area::Confirm, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Retomando…");
    assert_eq!(
        ctrl.take_effects(),
        vec![
            Out::Send(Command::Answer { id: 1, ok: true }),
            Out::Send(Command::Resume),
        ]
    );

    // De novo: abre campo, chega Handoff, e o motor dá Dismiss -> envia Resume!
    ctrl.open_entry();
    let _ = ctrl.take_effects();
    ctrl.on_event(
        Event::Handoff {
            task,
            id: 2,
            text: "Sua vez.".to_owned(),
        },
        clock.now(),
    );
    let _ = ctrl.take_effects();
    ctrl.on_event(Event::Dismiss { id: 2 }, clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.machine.paused);
    assert_eq!(ctrl.machine.text, "Retomando…");
    assert_eq!(ctrl.take_effects(), vec![Out::Send(Command::Resume)]);
}

#[test]
fn item10b_card_while_recording_cancels_recording_first() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    assert!(ctrl.send("tarefa", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    ctrl.open_entry();
    ctrl.mic_down(clock.now());
    let _ = ctrl.take_effects();
    assert!(ctrl.recording());
    assert_eq!(ctrl.machine.view, View::Ouvindo);

    // Cartão chega durante a gravação -> cancela gravação antes de abrir o cartão.
    ctrl.on_event(
        Event::Confirm {
            task,
            id: 5,
            decision: confirm_decision("Prosseguir?", "", "Sim", Icon::Alerta),
        },
        clock.now(),
    );
    assert!(!ctrl.recording());
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::CancelRecording, Out::ReleaseFocus]
    );

    // Áudio ou falha atrasada não escondem o cartão.
    ctrl.recorded(
        Some(Wav::de_bytes(b"RIFFwav".to_vec())),
        Field::default(),
        clock.now(),
    );
    ctrl.recording_failed(clock.now());
    assert_eq!(ctrl.machine.view, View::Confirmar);
    assert!(ctrl.take_effects().is_empty());
}

#[test]
fn item11_voice_hold_tap_timeout_levels_short_and_failed() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    // Segurar >= 0,35 s envia ao soltar.
    ctrl.open_entry();
    let _ = ctrl.take_effects();
    ctrl.mic_down(clock.now());
    assert!(ctrl.recording());
    assert_eq!(ctrl.machine.view, View::Ouvindo);
    assert_eq!(ctrl.take_effects(), vec![Out::StartRecording]);

    // level() alimenta levels (no máximo 28) e elapsed.
    for i in 0..35 {
        clock.advance_ms(10);
        ctrl.level(i as f32 * 0.01, clock.now());
    }
    assert_eq!(ctrl.machine.levels.len(), MAX_LEVELS);
    assert!((ctrl.machine.elapsed - 0.35).abs() < 0.01);

    ctrl.mic_up(clock.now());
    assert!(!ctrl.recording());
    assert_eq!(ctrl.take_effects(), vec![Out::StopRecording]);

    ctrl.recorded(
        Some(Wav::de_bytes(b"RIFFfakewav".to_vec())),
        Field::default(),
        clock.now(),
    );
    let effects = ctrl.take_effects();
    assert!(effects.contains(&Out::Send(Command::Run {
        task: 1,
        text: AUDIO_TASK.to_owned(),
        mode: Mode::Fazer,
        audio: Some(Wav::de_bytes(b"RIFFfakewav".to_vec())),
    })));

    // Áudio curto durante steer retoma o worker pausado!
    ctrl.open_entry();
    let _ = ctrl.take_effects();
    ctrl.mic_down(clock.now());
    let _ = ctrl.take_effects();
    ctrl.finish_voice();
    let _ = ctrl.take_effects();
    ctrl.recorded(None, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Trabalhando);
    assert!(!ctrl.machine.paused);
    assert_eq!(
        ctrl.machine.text,
        "Áudio curto demais. Segure o microfone para falar."
    );
    assert!(ctrl.take_effects().contains(&Out::Send(Command::Resume)));

    // Steer com áudio válido usa AUDIO_STEER quando campo vazio.
    ctrl.open_entry();
    ctrl.mic_down(clock.now());
    ctrl.finish_voice();
    let _ = ctrl.take_effects();
    ctrl.recorded(
        Some(Wav::de_bytes(b"WAV2".to_vec())),
        Field::default(),
        clock.now(),
    );
    assert!(ctrl.take_effects().contains(&Out::Send(Command::Steer {
        text: AUDIO_STEER.to_owned(),
        audio: Some(Wav::de_bytes(b"WAV2".to_vec())),
    })));

    // Finaliza tarefa.
    ctrl.on_event(
        Event::Done {
            task: 1,
            kind: DoneKind::Done,
            text: "Ok".to_owned(),
        },
        clock.now(),
    );
    ctrl.collapse();
    let _ = ctrl.take_effects();

    // Toque curto (< 0,35 s) fica gravando; limite de 15 s no tick(now) dispara StopRecording.
    ctrl.open_entry();
    let _ = ctrl.take_effects();
    ctrl.mic_down(clock.now());
    clock.advance_ms(50);
    ctrl.mic_up(clock.now());
    assert!(ctrl.recording());
    let _ = ctrl.take_effects();

    clock.advance_ms(14_950);
    ctrl.tick(clock.now());
    assert!(!ctrl.recording());
    assert_eq!(ctrl.take_effects(), vec![Out::StopRecording]);
    ctrl.recorded(Some(Wav::de_bytes(vec![])), Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(
        ctrl.machine.result,
        "Áudio curto demais. Segure o microfone para falar."
    );

    // recording_failed após cancel_voice é ignorado; sem cancelar mostra erro.
    ctrl.collapse();
    ctrl.open_entry();
    ctrl.mic_down(clock.now());
    ctrl.cancel_voice();
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Entrada);
    ctrl.recording_failed(clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);

    ctrl.mic_down(clock.now());
    let _ = ctrl.take_effects();
    ctrl.recording_failed(clock.now());
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(ctrl.machine.result, "Não foi possível abrir o microfone.");
}

#[test]
fn mostrar_mode_keeps_highlights_for_30_seconds() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);

    ctrl.click(Area::Mode(Mode::Mostrar), Field::default(), clock.now());
    assert_eq!(
        ctrl.take_effects(),
        vec![Out::Remember(Preference::Mode(Mode::Mostrar))]
    );

    assert!(ctrl.send("mostra onde clicar", clock.now()));
    let task = ctrl.current_task();
    let _ = ctrl.take_effects();

    ctrl.on_event(
        Event::Done {
            task,
            kind: DoneKind::Done,
            text: "Ali.".to_owned(),
        },
        clock.now(),
    );
    let effects = ctrl.take_effects();
    assert!(effects.contains(&Out::HideCursor));
    assert!(!effects.contains(&Out::ClearHighlights));
    assert_eq!(ctrl.highlight_due(), Some(clock.now() + HIGHLIGHT_DURATION));

    // Recolher aos 6 s não limpa os destaques do modo Mostrar.
    clock.advance_ms(6000);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Parado);
    assert!(!ctrl.take_effects().contains(&Out::ClearHighlights));

    // Aos 30 s limpa os destaques.
    clock.advance_ms(24_000);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.take_effects(), vec![Out::ClearHighlights]);
    assert_eq!(ctrl.next_deadline(), None);
}

/// Clica em conectar e devolve o número da tentativa.
fn tentar(ctrl: &mut Controller) -> u64 {
    ctrl.login();
    let _ = ctrl.take_effects();
    ctrl.current_attempt()
}

fn chega(ctrl: &mut Controller, attempt: u64, state: Connection, clock: &FakeClock) {
    ctrl.on_event(Event::Connection { attempt, state }, clock.now());
}

#[test]
fn ia_que_falta_ou_sem_conta_vira_cartao_que_leva_ao_lugar_certo() {
    for (estado, efeito, titulo, botao) in [
        (
            Connection::PrecisaInstalar,
            Out::OpenInstallPage(Provedor::Claude),
            "O Claude não está neste PC",
            "Abrir página",
        ),
        (
            Connection::PrecisaEntrar,
            Out::OpenLogin(Provedor::Claude),
            "Entre na sua conta do Claude",
            "Entrar",
        ),
    ] {
        let mut clock = FakeClock::new(100);
        let mut ctrl = make_controller();
        let n = tentar(&mut ctrl);
        chega(&mut ctrl, n, estado.clone(), &clock);
        assert_eq!(ctrl.machine.view, View::Confirmar);
        assert_eq!(ctrl.machine.question, titulo);
        assert_eq!(ctrl.machine.ok_label, botao);
        assert!(!ctrl.connecting());

        // Clique que já vinha a caminho não abre nada.
        ctrl.click(Area::Confirm, Field::default(), clock.now());
        assert!(ctrl.take_effects().is_empty());
        clock.advance_ms(1000);
        ctrl.click(Area::Confirm, Field::default(), clock.now());
        assert_eq!(ctrl.take_effects(), [efeito]);
        assert_eq!(ctrl.machine.view, View::Desconectado);

        // Recusar só volta ao botão, e dá para tentar de novo.
        let n = tentar(&mut ctrl);
        chega(&mut ctrl, n, estado, &clock);
        ctrl.click(Area::Cancel, Field::default(), clock.now());
        assert!(ctrl.take_effects().is_empty());
        assert_eq!(ctrl.machine.view, View::Desconectado);
        assert_eq!(tentar(&mut ctrl), ctrl.current_attempt());
        assert!(ctrl.connecting());
    }
}

#[test]
fn ao_abrir_sozinho_so_o_login_vencido_aparece() {
    let clock = FakeClock::new(100);
    for (estado, vista) in [
        (Connection::PrecisaInstalar, View::Desconectado),
        (Connection::PrecisaEntrar, View::Confirmar),
    ] {
        let mut ctrl = make_controller();
        ctrl.auto_connect(true);
        let n = ctrl.current_attempt();
        chega(&mut ctrl, n, estado, &clock);
        assert_eq!(ctrl.machine.view, vista);
    }
}

#[test]
fn menu_troca_de_ia_e_liga_o_inicio_com_o_windows() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    ctrl.toggle_menu();
    let _ = ctrl.take_effects();
    let mut clicar = |area| {
        ctrl.click(area, Field::default(), clock.now());
        (ctrl.machine.view, ctrl.take_effects())
    };
    assert_eq!(
        clicar(Area::Startup),
        (View::Menu, vec![Out::Remember(Preference::Startup(true))])
    );
    assert_eq!(
        clicar(Area::Startup).1,
        [Out::Remember(Preference::Startup(false))]
    );
    assert_eq!(clicar(Area::Escolher), (View::Escolher, vec![]));
    // A que já está em uso só volta para o menu.
    assert_eq!(clicar(Area::Ia(Provedor::Claude)), (View::Menu, vec![]));
    clicar(Area::Escolher);
    assert_eq!(
        clicar(Area::Ia(Provedor::Codex)),
        (
            View::Trabalhando,
            vec![Out::Remember(Preference::Ia(Provedor::Codex))]
        )
    );
}

#[test]
fn menu_fecha_quando_o_ponteiro_sai_e_nao_quando_ele_nem_entrou() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    // Aberto por quem não usa ponteiro: fica.
    ctrl.toggle_menu();
    assert_eq!(ctrl.next_deadline(), None);
    ctrl.hover(Some(Area::Bar), clock.now());
    ctrl.hover(None, clock.now());
    assert_eq!(ctrl.next_deadline(), Some(clock.now() + MENU_DURATION));
    // Voltou a tempo.
    ctrl.hover(Some(Area::Dados), clock.now());
    assert_eq!(ctrl.next_deadline(), None);
    // A página nova é menor e o ponteiro ficou de fora sem ter entrado nela.
    ctrl.click(Area::Dados, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Dados);
    ctrl.hover(None, clock.now());
    assert_eq!(ctrl.next_deadline(), Some(clock.now() + MENU_FORA_DURATION));
    ctrl.hover(Some(Area::Voltar), clock.now());
    ctrl.click(Area::Voltar, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Menu);
    ctrl.hover(Some(Area::Bar), clock.now());
    ctrl.hover(None, clock.now());
    ctrl.tick(clock.now() + MENU_DURATION);
    assert_eq!(ctrl.machine.view, View::Parado);
    assert_eq!(ctrl.next_deadline(), None);
}

#[test]
fn botao_direito_e_atalho_saem_do_menu() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    ctrl.right_click();
    assert_eq!(ctrl.machine.view, View::Menu);
    ctrl.right_click();
    assert_eq!(ctrl.machine.view, View::Parado);
    ctrl.right_click();
    ctrl.click(Area::Dados, Field::default(), clock.now());
    let _ = ctrl.take_effects();
    ctrl.hotkey(Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);
    assert_eq!(ctrl.take_effects(), [Out::WantFocus]);
    // Do campo para o menu, o teclado volta para o programa da pessoa.
    ctrl.click(Area::More, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Menu);
    assert_eq!(ctrl.take_effects(), [Out::ReleaseFocus]);
}

#[test]
fn primeira_abertura_pergunta_a_ia_e_grava_ate_a_que_ja_era_padrao() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.perguntar_ia();
    assert_eq!(ctrl.machine.view, View::Escolher);
    // Não some sozinha.
    ctrl.hover(Some(Area::Bar), clock.now());
    ctrl.hover(None, clock.now());
    assert_eq!(ctrl.next_deadline(), None);
    // Fechou sem escolher: o botão pergunta de novo.
    ctrl.right_click();
    assert_eq!(ctrl.machine.view, View::Desconectado);
    ctrl.click(Area::Login, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Escolher);
    let _ = ctrl.take_effects();
    ctrl.click(Area::Ia(Provedor::Claude), Field::default(), clock.now());
    assert_eq!(
        ctrl.take_effects(),
        [Out::Remember(Preference::Ia(Provedor::Claude))]
    );
    assert!(!ctrl.machine.primeira_vez);
}

#[test]
fn tentar_de_novo_repete_o_pedido_ou_a_conexao() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.login();
    let n = ctrl.current_attempt();
    let falhou = Connection::Failed {
        text: "Sem internet.".to_owned(),
    };
    chega(&mut ctrl, n, falhou, &clock);
    assert!(ctrl.machine.retry);
    let _ = ctrl.take_effects();
    ctrl.click(Area::Retry, Field::default(), clock.now());
    assert!(ctrl.connecting());

    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, true);
    assert!(ctrl.send("abre o site", clock.now()));
    let task = ctrl.current_task();
    let erro = |task| Event::Done {
        task,
        kind: DoneKind::Error,
        text: "Não consegui abrir o site.".to_owned(),
    };
    ctrl.on_event(erro(task), clock.now());
    assert_eq!(ctrl.machine.view, View::Erro);
    assert!(ctrl.machine.retry);
    let _ = ctrl.take_effects();
    ctrl.click(Area::Retry, Field::default(), clock.now());
    assert!(ctrl.take_effects().contains(&Out::Send(Command::Run {
        task: task + 1,
        text: "abre o site".to_owned(),
        mode: Mode::Fazer,
        audio: None,
    })));

    // Um aviso não é algo a repetir.
    ctrl.on_event(erro(task + 1), clock.now());
    ctrl.preference_failed("Não consegui gravar.", clock.now());
    assert_eq!(ctrl.machine.view, View::Erro);
    assert!(!ctrl.machine.retry);
    ctrl.click(Area::Retry, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Erro);
}

#[test]
fn apagar_dados_pede_dois_cliques_separados_e_esquece_se_a_pessoa_muda_de_ideia() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.toggle_menu();
    let _ = ctrl.take_effects();
    let clicar = |ctrl: &mut Controller, area, clock: &FakeClock| {
        ctrl.click(area, Field::default(), clock.now());
        ctrl.take_effects().contains(&Out::Erase)
    };
    assert!(!clicar(&mut ctrl, Area::Erase, &clock));
    assert!(ctrl.machine.erase_armed);
    // Clique duplo.
    clock.advance_ms(100);
    assert!(!clicar(&mut ctrl, Area::Erase, &clock));

    // Outro botão, ou sair do menu, desarma.
    clock.advance_ms(1000);
    clicar(&mut ctrl, Area::Capture, &clock);
    assert!(!ctrl.machine.erase_armed);
    assert!(!clicar(&mut ctrl, Area::Erase, &clock));
    ctrl.toggle_menu();
    ctrl.toggle_menu();
    clock.advance_ms(1000);
    assert!(!clicar(&mut ctrl, Area::Erase, &clock));

    clock.advance_ms(1000);
    assert!(clicar(&mut ctrl, Area::Erase, &clock));
}

// --------------------------------------------------------------------------- agentes

fn andando(texto: &str) -> Event {
    Event::Agente(AvisoAgente::Andando {
        quem: Agente::Claude,
        texto: texto.to_owned(),
        icone: Icon::Teclado,
    })
}

fn terminou(ok: bool, texto: &str) -> Event {
    Event::Agente(AvisoAgente::Terminou {
        ok,
        texto: texto.to_owned(),
    })
}

#[test]
fn agente_aparece_no_descanso_e_o_fim_fica_ate_a_pessoa_ver() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, false);
    ctrl.on_event(andando("Começando"), clock.now());
    assert_eq!(ctrl.machine.view, View::Agente);
    let serie = ctrl.machine.text_serial;
    ctrl.on_event(andando("Rodando npm test"), clock.now());
    assert_eq!(ctrl.machine.view_text(), "Claude: Rodando npm test");
    assert_eq!(ctrl.machine.text_serial, serie + 1);

    // Esc não para o agente; o botão para.
    ctrl.escape(Field::default(), clock.now());
    assert!(!ctrl.take_effects().contains(&Out::StopAgent));
    ctrl.click(Area::StopAgent, Field::default(), clock.now());
    assert_eq!(ctrl.take_effects(), vec![Out::StopAgent]);

    ctrl.on_event(terminou(true, "Claude, em loja: feito."), clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Pronto);
    assert_eq!(ctrl.machine.result, "Claude, em loja: feito.");
    clock.advance_ms(60 * 60 * 1000);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Pronto);
    // Depois de vista, recolhe sozinha.
    ctrl.hover(Some(Area::Bar), clock.now());
    ctrl.hover(None, clock.now());
    clock.advance_ms(RESULT_DURATION.as_millis() as u64);
    ctrl.tick(clock.now());
    assert_eq!(ctrl.machine.view, View::Parado);
}

#[test]
fn agente_nao_atrapalha_o_pedido_da_pessoa() {
    let mut clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    connect(&mut ctrl, &clock, false);
    ctrl.on_event(andando("Começando"), clock.now());
    ctrl.click(Area::Bar, Field::default(), clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);
    ctrl.on_event(andando("Lendo a.rs"), clock.now());
    assert_eq!(ctrl.machine.view, View::Entrada);
    assert!(ctrl.send("abre o youtube", clock.now()));
    ctrl.on_event(terminou(false, "O Claude parou."), clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Trabalhando);

    let task = ctrl.current_task();
    let kind = DoneKind::Done;
    let text = "Aberto.".to_owned();
    ctrl.on_event(Event::Done { task, kind, text }, clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.result, "Aberto.");
    clock.advance_ms(RESULT_DURATION.as_millis() as u64);
    ctrl.tick(clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Erro);
    assert_eq!(ctrl.machine.result, "O Claude parou.");
}

#[test]
fn agente_parado_pela_pessoa_so_some() {
    let clock = FakeClock::new(100);
    let mut ctrl = make_controller();
    ctrl.on_event(andando("Começando"), clock.now());
    assert_eq!(ctrl.machine.view, View::Agente);
    // Sem conexão, clicar na barra conecta.
    ctrl.click(Area::Bar, Field::default(), clock.now());
    assert!(ctrl.connecting());
    ctrl.cancel_connect();
    assert_eq!(ctrl.machine.view, View::Agente);
    ctrl.on_event(Event::Agente(AvisoAgente::Parou), clock.now());
    let _ = ctrl.take_effects();
    assert_eq!(ctrl.machine.view, View::Desconectado);
}
