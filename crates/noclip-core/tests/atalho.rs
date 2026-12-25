#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashSet;
use std::time::Duration;

use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::*,
    controle::{Controle, Input},
    medidas::Medidas,
    memoria::Memoria,
    motor::*,
    visao_decider::{self as vd, Intent},
};

#[allow(dead_code)]
mod apoio;
use apoio::*;

const DONE_GEMINI: &str = r#""action":"done","reason":"Gemini""#;

fn ia(script: impl IntoIterator<Item = &'static str>) -> Ia {
    Ia {
        roteiro: script.into_iter().map(|s| Ok(s.into())).collect(),
        ..Default::default()
    }
}

fn banco_atalho() -> Banco {
    assert!(Config::default().enable_local_shortcuts);
    let mut b = Banco::new();
    b.cfg.enable_local_shortcuts = true;
    b.cfg.settle_max_ms = 0;
    b.s.w.app = "chrome.exe".into();
    b.s.w.title = "Página Inicial - Google Chrome".into();
    b.s.verify_by_id = true;
    b
}

fn banco_visual() -> (Banco, DeciderFalso) {
    let mut b = banco_atalho();
    b.cfg.enable_decisions = true;
    b.cfg.enable_decisions_vision = true;
    b.cfg.decisions_provider = "openrouter".into();
    let d = DeciderFalso::new(b.t.clone());
    (b, d)
}

fn jazz_link() -> UIElement {
    UIElement {
        element_id: 7,
        role: "Hyperlink".into(),
        name: "Jazz ao vivo".into(),
        rect: Rect {
            left: 10,
            top: 10,
            right: 50,
            bottom: 30,
        },
        rel_rect: Rect {
            left: 10,
            top: 10,
            right: 50,
            bottom: 30,
        },
        clickable: Some((30, 20)),
        patterns: vec![],
        password: false,
        runtime_id: vec![70],
    }
}

fn menu_button() -> UIElement {
    UIElement {
        element_id: 3,
        role: "Button".into(),
        name: "Menu".into(),
        rect: Rect {
            left: 2,
            top: 2,
            right: 20,
            bottom: 20,
        },
        rel_rect: Rect {
            left: 2,
            top: 2,
            right: 20,
            bottom: 20,
        },
        clickable: Some((10, 10)),
        patterns: vec![],
        password: false,
        runtime_id: vec![30],
    }
}

fn search_field() -> UIElement {
    UIElement {
        element_id: 1,
        role: "Edit".into(),
        name: "Busca".into(),
        rect: Rect {
            left: 4,
            top: 4,
            right: 30,
            bottom: 20,
        },
        rel_rect: Rect {
            left: 4,
            top: 4,
            right: 30,
            bottom: 20,
        },
        clickable: Some((16, 12)),
        patterns: vec![],
        password: false,
        runtime_id: vec![7],
    }
}

fn search_button() -> UIElement {
    UIElement {
        element_id: 2,
        role: "Button".into(),
        name: "Pesquisar".into(),
        rect: Rect {
            left: 34,
            top: 4,
            right: 60,
            bottom: 20,
        },
        rel_rect: Rect {
            left: 34,
            top: 4,
            right: 60,
            bottom: 20,
        },
        clickable: Some((46, 12)),
        patterns: vec![],
        password: false,
        runtime_id: vec![8],
    }
}

fn point_for(el: &UIElement) -> PointInfo {
    PointInfo {
        available: true,
        is_password: el.password,
        is_enabled: true,
        role: el.role.clone(),
        name: el.name.clone(),
    }
}

fn setup_jazz(b: &mut Banco) {
    let link = jazz_link();
    b.s.nodes = vec![link.clone()];
    b.s.on_at_point = Some(Box::new(move |_, _| point_for(&link)));
}

fn setup_search_form(b: &mut Banco) {
    let field = search_field();
    let button = search_button();
    b.s.nodes = vec![field.clone(), button.clone()];
    b.s.f = FocusInfo {
        available: true,
        focused: true,
        is_password: false,
        is_editable: true,
        is_enabled: true,
        role: "Edit".into(),
        name: "Busca".into(),
        hwnd: 1,
        runtime_id: vec![7],
    };
    b.s.on_at_point = Some(Box::new(move |x, _| {
        if x == 16 {
            point_for(&field)
        } else {
            point_for(&button)
        }
    }));
}

fn run_visual(
    b: &mut Banco,
    d: &mut DeciderFalso,
    m: &mut Ia,
    task: &str,
    confirm_all: bool,
) -> (DoneKind, String) {
    b.motor_com_decider(d)
        .run(m, &mut Memoria::default(), task, None, confirm_all)
        .unwrap()
}

fn run_local(b: &mut Banco, m: &mut Ia, task: &str, confirm_all: bool) -> (DoneKind, String) {
    b.motor()
        .run(m, &mut Memoria::default(), task, None, confirm_all)
        .unwrap()
}

// =========================================================================
// 1. Casos de test_visao_decider.py
// =========================================================================

#[test]
fn test_visual_choice() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "clique no jazz", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(m.starts, 0);
    assert!(m.prompts.is_empty());
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(b.s.small_marks, [1]);
    assert_eq!(d.seen_chooses.len(), 1);
    assert!(d.seen_chooses[0].has_picture);
    let keys: HashSet<_> = d.seen_chooses[0]
        .choices
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys, HashSet::from(["alvo_7"]));
    assert!(
        b.t.events
            .borrow()
            .iter()
            .any(|e| matches!(e, Event::Activity { text, .. } if text == "Conferindo a tela…"))
    );
    assert!(
        !b.t.events
            .borrow()
            .iter()
            .any(|e| matches!(e, Event::Activity { text, .. } if text.contains("Decider")))
    );
}

#[test]
fn test_manual_refusal() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    d.push_choose("alvo_7");
    b.t.reply.set(Some(false));
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "clique no jazz", true);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, Event::Confirm { .. }))
            .count(),
        1
    );
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(m.starts, 0);
}

#[test]
fn test_wrong_id_and_uncertain() {
    for reply in [Some("alvo_8".to_owned()), None, Some("other".to_owned())] {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        d.chooses.push_back(Some(DeciderReply::Ready(reply)));
        let mut m = ia([DONE_GEMINI]);

        let (_, text) = run_visual(&mut b, &mut d, &mut m, "abra o primeiro resultado", false);

        assert_eq!(text, "Gemini");
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("uncertain"));
    }
}

#[test]
fn test_moved_tab() {
    let (mut b, mut d) = banco_visual();
    d.push_choose("destino_1");
    b.s.tabs_seq = [
        vec![TabInfo {
            id: 7,
            window_id: 1,
            title: "Meu correio".into(),
            active: false,
        }],
        vec![TabInfo {
            id: 7,
            window_id: 1,
            title: "Outra página".into(),
            active: false,
        }],
        vec![],
    ]
    .into();
    let mut m = ia([DONE_GEMINI]);

    let (_, text) = run_visual(&mut b, &mut d, &mut m, "vai pra aba de email", false);

    assert_eq!(text, "Gemini");
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(b.metrics.resumo().motivo_ia, Some("changed"));
}

#[test]
fn test_tab_no_picture() {
    let (mut b, mut d) = banco_visual();
    d.push_choose("destino_1");
    b.s.tabs_list = vec![TabInfo {
        id: 7,
        window_id: 1,
        title: "Meu correio".into(),
        active: false,
    }];
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "vai pra aba de email", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(b.t.inputs.borrow()[0].1, Do::SwitchTab(7));
    assert!(m.prompts.is_empty());
    assert_eq!(d.seen_chooses.len(), 1);
    assert!(!d.seen_chooses[0].has_picture);
    assert!(b.s.small_marks.is_empty());
    assert!(
        b.t.events
            .borrow()
            .iter()
            .any(|e| matches!(e, Event::Activity { text, .. } if text == "Escolhendo o destino…"))
    );
}

#[test]
fn test_search_play_check() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    b.s.on_open_url = Some(Box::new(|w, _| {
        w.title = "lo-fi - YouTube".into();
        true
    }));
    d.push_choose("alvo_7");
    d.push_choose("yes");
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_visual(
        &mut b,
        &mut d,
        &mut m,
        "abre o YouTube, pesquisa lo-fi e coloca o primeiro vídeo",
        false,
    );

    assert_eq!(kind, DoneKind::Done);
    assert!(text.contains("está tocando"), "{text}");
    assert_eq!(
        b.t.inputs.borrow()[0].1,
        Do::OpenUrl("https://www.youtube.com/results?search_query=lo-fi".into())
    );
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        1
    );
    assert_eq!(m.starts, 0);
}

#[test]
fn test_uncertain_playback_no_retry() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    d.push_choose("alvo_7");
    d.push_choose_none();
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_visual(&mut b, &mut d, &mut m, "toque o primeiro vídeo", false);

    assert_eq!(kind, DoneKind::Done);
    assert!(text.contains("não consegui confirmar"), "{text}");
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(m.starts, 0);
}

#[test]
fn test_loaded() {
    let (mut b, mut d) = banco_visual();
    d.push_choose("yes");
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_visual(&mut b, &mut d, &mut m, "já carregou?", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(text, "A página carregou.");
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(m.starts, 0);
}

#[test]
fn test_private_and_disabled() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    b.s.password_seen_flag = true;
    assert_eq!(
        run_visual(
            &mut b,
            &mut d,
            &mut ia([DONE_GEMINI]),
            "clique no jazz",
            false
        )
        .1,
        "Gemini"
    );
    b.s.password_seen_flag = false;
    b.cfg.capture_scope = "monitor".into();
    assert_eq!(
        run_visual(
            &mut b,
            &mut d,
            &mut ia([DONE_GEMINI]),
            "clique no jazz",
            false
        )
        .1,
        "Gemini"
    );
    b.cfg.capture_scope = "window".into();
    b.cfg.enable_decisions_vision = false;
    assert_eq!(
        run_visual(
            &mut b,
            &mut d,
            &mut ia([DONE_GEMINI]),
            "clique no jazz",
            false
        )
        .1,
        "Gemini"
    );
    assert!(d.seen_chooses.is_empty());
    assert!(b.s.small_marks.is_empty());
}

#[test]
fn test_control_changed() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    b.s.on_at_point = Some(Box::new(|_, _| PointInfo {
        available: true,
        is_password: false,
        is_enabled: true,
        role: "Hyperlink".into(),
        name: "Pagar".into(),
    }));
    d.push_choose("alvo_7");

    let (kind, _) = run_visual(
        &mut b,
        &mut d,
        &mut ia([DONE_GEMINI]),
        "clique no jazz",
        false,
    );

    assert_eq!(kind, DoneKind::Limit);
    assert!(b.t.inputs.borrow().is_empty());
}

#[test]
fn test_late() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    b.cfg.decisions_vision_timeout_ms = 40;
    d.chooses.push_back(Some(DeciderReply::AfterMs {
        delay_ms: 100,
        value: Some("alvo_7".into()),
    }));
    let mut m = ia([DONE_GEMINI]);

    let (_, text) = run_visual(&mut b, &mut d, &mut m, "clique no jazz", false);

    assert_eq!(text, "Gemini");
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(b.metrics.resumo().motivo_ia, Some("timeout"));
    assert_eq!(d.dropped.get(), 1);
}

#[test]
fn test_complex() {
    for phrase in [
        "clique em pagar",
        "abra o Pix",
        "não abra o primeiro vídeo",
        "abra o menu e envie",
    ] {
        assert_eq!(vd::intent(phrase), None, "{phrase}");
    }
    let (mut b, mut d) = banco_visual();
    let mut m = ia([DONE_GEMINI]);
    assert_eq!(
        run_visual(&mut b, &mut d, &mut m, "resuma esta página", false).1,
        "Gemini"
    );
    assert!(d.seen_chooses.is_empty());
    assert!(b.metrics.resumo().contadores.contains(&("gemini_calls", 1)));
}

#[test]
fn test_show_without_click() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = b
        .motor_com_decider(&mut d)
        .run_mostrar(&mut m, &mut Memoria::default(), "onde fica o jazz?", None)
        .unwrap();

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(text, "Veja o destaque na tela.");
    assert_eq!(m.starts, 0);
    assert!(m.prompts.is_empty());
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(b.t.highlights.borrow().len(), 1);
    assert_eq!(b.t.highlights.borrow()[0].1, Some(jazz_link().rect));
}

#[test]
fn test_known_button_stays_local() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "clique no link Jazz ao vivo", false);

    assert_eq!(kind, DoneKind::Done);
    assert!(d.seen_chooses.is_empty());
    assert_eq!(m.starts, 0);
    assert_eq!(b.t.inputs.borrow().len(), 1);
}

#[test]
fn test_menu_pair_observes_again() {
    let (mut b, mut d) = banco_visual();
    let menu = menu_button();
    let link = jazz_link();
    b.s.nodes_seq = [vec![menu.clone()], vec![link.clone()]].into();
    b.s.frames = [0, 0, 50, 50].into();
    b.s.on_at_point = Some(Box::new(move |x, _| {
        if x == 10 {
            point_for(&menu)
        } else {
            point_for(&link)
        }
    }));
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(
        &mut b,
        &mut d,
        &mut m,
        "clique no menu e depois clique no jazz",
        false,
    );

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        2
    );
    assert_eq!(m.starts, 0);
}

#[test]
fn test_menu_does_not_repeat() {
    let (mut b, mut d) = banco_visual();
    let mut link = jazz_link();
    link.name = "Menu".into();
    b.s.nodes = vec![link.clone()];
    b.s.on_at_point = Some(Box::new(move |_, _| point_for(&link)));
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_visual(
        &mut b,
        &mut d,
        &mut m,
        "clique no menu e depois clique no jazz",
        false,
    );

    assert_eq!(kind, DoneKind::Limit);
    assert!(text.contains("não confirmei a mudança"), "{text}");
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(m.starts, 0);
}

#[test]
fn test_open_falls_through_to_visual_when_tab_uncertain() {
    let (mut b, mut d) = banco_visual();
    setup_jazz(&mut b);
    b.s.tabs_list = vec![TabInfo {
        id: 9,
        window_id: 1,
        title: "Video antigo".into(),
        active: false,
    }];
    d.push_choose_none();
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "abre o video de jazz", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(m.starts, 0);
}

#[test]
fn test_search_prefix_accepts_click_verb_and_delayed_controls() {
    let (mut b, mut d) = banco_visual();
    let link = jazz_link();
    b.s.on_open_url = Some(Box::new(|w, _| {
        w.title = "lo-fi - YouTube".into();
        true
    }));
    b.s.nodes_seq = [vec![], vec![link.clone()], vec![link.clone()]].into();
    b.s.on_at_point = Some(Box::new(move |_, _| point_for(&link)));
    d.push_choose("alvo_7");
    d.push_choose("yes");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(
        &mut b,
        &mut d,
        &mut m,
        "abre o YouTube, pesquisa lo-fi e clica no primeiro vídeo",
        false,
    );

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.inputs.borrow()[0].1,
        Do::OpenUrl("https://www.youtube.com/results?search_query=lo-fi".into())
    );
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        1
    );
    assert_eq!(m.starts, 0);
}

#[test]
fn test_menu_pair_accepts_open_menu_and_skips_destination() {
    let (mut b, mut d) = banco_visual();
    let menu = menu_button();
    let link = jazz_link();
    b.s.nodes_seq = [vec![menu.clone()], vec![link.clone()]].into();
    b.s.frames = [0, 0, 50, 50].into();
    b.s.on_at_point = Some(Box::new(move |x, _| {
        if x == 10 {
            point_for(&menu)
        } else {
            point_for(&link)
        }
    }));
    d.push_choose("alvo_3");
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "abre o menu e clica no jazz", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        2
    );
    assert!(!b.t.calls.borrow().contains(&"tabs"));
    assert_eq!(m.starts, 0);
    assert_eq!(vd::menu_pair("abre configurações e clica no jazz"), None);
}

// =========================================================================
// 2. Casos da classe Speed de test_rapidez.py
// =========================================================================

#[test]
fn test_read_title_without_capture() {
    let mut b = banco_atalho();
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_local(&mut b, &mut m, "qual a janela ativa?", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(text, b.s.w.title);
    assert_eq!(m.starts, 0);
    assert!(!b.t.calls.borrow().contains(&"grab"));
}

#[test]
fn test_tab_and_position() {
    let mut b = banco_atalho();
    b.s.tabs_list = vec![TabInfo {
        id: 7,
        window_id: 1,
        title: "Gmail - Entrada".into(),
        active: false,
    }];
    let mut m = ia([DONE_GEMINI]);

    run_local(&mut b, &mut m, "vai pra aba do Gmail", false);
    assert_eq!(b.t.inputs.borrow()[0].1, Do::SwitchTab(7));
    assert_eq!(b.s.tabs_refreshes, [true]);

    run_local(&mut b, &mut m, "vai pra aba Gmail - Entrada", false);
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::SwitchTab(7)))
            .count(),
        2
    );

    run_local(&mut b, &mut m, "vai pra aba 3", false);
    assert!(
        b.t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Hotkey(k) if k == "ctrl+3"))
    );
    assert_eq!(m.starts, 0);
    assert!(!b.t.calls.borrow().contains(&"app_names"));
}

#[test]
fn test_ambiguous_target() {
    let mut b = banco_atalho();
    let btn = search_button();
    b.s.nodes = vec![btn.clone(), btn];
    let mut m = ia([DONE_GEMINI]);

    let (_, text) = run_local(&mut b, &mut m, "clique em Pesquisar", false);

    assert_eq!(text, "Gemini");
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "elements")
            .count(),
        1
    );
    assert!(b.t.inputs.borrow().is_empty());

    let mut b2 = banco_atalho();
    b2.s.tabs_list = vec![
        TabInfo {
            id: 1,
            window_id: 1,
            title: "Gmail".into(),
            active: false,
        },
        TabInfo {
            id: 2,
            window_id: 1,
            title: "Gmail".into(),
            active: false,
        },
    ];
    let mut m2 = ia([DONE_GEMINI]);
    assert_eq!(
        run_local(&mut b2, &mut m2, "vai pra aba do Gmail", false).1,
        "Gemini"
    );
    assert!(b2.t.inputs.borrow().is_empty());
}

#[test]
fn test_changed_screen_invalidates_shortcut_controls() {
    let mut b = banco_atalho();
    let btn = search_button();
    b.s.nodes = vec![btn.clone(), btn];
    b.s.frames = [0, 99].into();
    let mut m = ia([DONE_GEMINI]);

    let (_, text) = run_local(&mut b, &mut m, "clique em Pesquisar", false);

    assert_eq!(text, "Gemini");
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "elements")
            .count(),
        2
    );
    assert!(b.t.inputs.borrow().is_empty());
}

#[test]
fn test_local_search_and_latency() {
    let mut b = banco_atalho();
    setup_search_form(&mut b);
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(
        &mut b,
        &mut m,
        r#"digite "João" no campo de busca e clique em Pesquisar"#,
        false,
    );

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.inputs
            .borrow()
            .iter()
            .filter(|(_, a)| matches!(a, Do::Click(_)))
            .count(),
        2
    );
    assert!(
        b.t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Type { text, .. } if text == "João"))
    );
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "elements")
            .count(),
        1
    );
    assert_eq!(m.starts, 0);
    let stages = b.metrics.resumo().etapas;
    assert!(
        stages
            .iter()
            .any(|(n, r)| *n == "first_action" && r.contagem == 1)
    );
    assert!(stages.iter().any(|(n, r)| *n == "task" && r.contagem == 1));
}

#[test]
fn test_other_field_same_name() {
    let mut b = banco_atalho();
    setup_search_form(&mut b);
    b.s.f.runtime_id = vec![8];
    let mut m = ia([DONE_GEMINI]);

    let (kind, text) = run_local(
        &mut b,
        &mut m,
        r#"digite "João" no campo de busca e clique em Pesquisar"#,
        false,
    );

    assert_eq!(kind, DoneKind::Limit);
    assert_eq!(
        text,
        "Não consegui confirmar o campo de busca. Parei antes de digitar."
    );
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert!(
        !b.t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Type { .. }))
    );
    assert_eq!(m.starts, 0);
}

#[test]
fn test_hover_changed_button() {
    let mut b = banco_atalho();
    setup_search_form(&mut b);
    b.s.on_at_point = None;
    b.s.hits = [
        PointInfo {
            available: true,
            is_password: false,
            is_enabled: true,
            role: "Button".into(),
            name: "Pesquisar".into(),
        },
        PointInfo {
            available: true,
            is_password: false,
            is_enabled: true,
            role: "Button".into(),
            name: "Pagar".into(),
        },
    ]
    .into();
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "clique em Pesquisar", false);

    assert_eq!(kind, DoneKind::Limit);
    assert!(b.t.inputs.borrow().is_empty());
}

#[test]
fn test_policy_and_manual() {
    let mut b = banco_atalho();
    setup_search_form(&mut b);
    b.t.reply.set(Some(false));
    let mut m = ia([DONE_GEMINI]);

    run_local(&mut b, &mut m, "clique em Pesquisar", true);
    let mut buy = search_button();
    buy.name = "Comprar agora".into();
    b.s.nodes = vec![buy.clone()];
    b.s.on_at_point = Some(Box::new(move |_, _| point_for(&buy)));
    run_local(&mut b, &mut m, "clique no botão Comprar agora", false);

    assert_eq!(
        b.t.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, Event::Confirm { .. }))
            .count(),
        2
    );
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(m.starts, 0);
}

#[test]
fn test_search_first_then_model() {
    let mut b = banco_atalho();
    b.s.on_open_url = Some(Box::new(|w, _| {
        w.title = "Resultados".into();
        true
    }));
    let mut m = ia([DONE_GEMINI]);
    let mut motor = b.motor();

    let (_, text) = motor
        .run(
            &mut m,
            &mut Memoria::default(),
            "abre o YouTube e pesquisa lo-fi e toca o primeiro",
            None,
            false,
        )
        .unwrap();

    assert_eq!(text, "Gemini");
    assert_eq!(motor.task.actions_used, 1);
    assert_eq!(
        b.t.inputs.borrow()[0].1,
        Do::OpenUrl("https://www.youtube.com/results?search_query=lo-fi".into())
    );
    assert!(m.prompts[0].contains("Busca já solicitada"));
}

#[test]
fn test_decisions_disabled_and_timeout() {
    let mut b = banco_atalho();
    let mut d = DeciderFalso::new(b.t.clone());
    let task = "passe pra guia seguinte";
    let mut m = ia([DONE_GEMINI, DONE_GEMINI, DONE_GEMINI]);

    run_visual(&mut b, &mut d, &mut m, task, false);
    assert!(d.seen_submits.is_empty());

    b.cfg.enable_decisions = true;
    b.cfg.decisions_timeout_ms = 50;
    d.submits.push_back(Some(DeciderReply::AfterMs {
        delay_ms: 200,
        value: Some(Action::new(
            Do::Hotkey("ctrl+tab".into()),
            "Indo para a próxima aba",
        )),
    }));
    assert_eq!(run_visual(&mut b, &mut d, &mut m, task, false).1, "Gemini");
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(d.dropped.get(), 1);

    d.push_submit(Action::new(
        Do::Hotkey("ctrl+tab".into()),
        "Indo para a próxima aba",
    ));
    assert_eq!(
        run_visual(&mut b, &mut d, &mut m, task, false).0,
        DoneKind::Done
    );
    assert_eq!(b.t.inputs.borrow().len(), 1);
    assert_eq!(m.prompts.len(), 2);
}

#[test]
fn test_api_response_after_focus_change() {
    let mut b = banco_atalho();
    b.cfg.enable_decisions = true;
    let mut d = DeciderFalso::new(b.t.clone());
    d.push_submit(Action::new(
        Do::Hotkey("ctrl+tab".into()),
        "Indo para a próxima aba",
    ));
    let other = WindowInfo {
        id: 2,
        hwnd: 202,
        title: "Outra".into(),
        ..b.s.w.clone()
    };
    b.s.fg_seq = [b.s.w.clone(), other.clone(), other.clone(), other].into();
    let mut m = ia([DONE_GEMINI]);

    run_visual(&mut b, &mut d, &mut m, "passe pra guia seguinte", false);

    assert!(b.t.inputs.borrow().is_empty());
}

#[test]
fn test_chained_focus_and_multi_tabs_refreshes_obs() {
    let mut b = banco_atalho();
    b.cfg.max_actions = 40;
    let code_win = WindowInfo {
        id: 1,
        hwnd: 101,
        pid: 10,
        title: "app.py".into(),
        app: "code.exe".into(),
        minimized: false,
        active: true,
        rect: Some(R),
        elevated: false,
    };
    let brave_win = WindowInfo {
        id: 3,
        hwnd: 303,
        pid: 30,
        title: "Página - Brave".into(),
        app: "brave.exe".into(),
        minimized: false,
        active: false,
        rect: Some(R),
        elevated: false,
    };
    b.s.w = code_win.clone();
    b.s.apps = vec!["Brave".into()];
    b.s.wins = vec![code_win, brave_win.clone()];
    b.s.on_focus = Some(Box::new(move |w, h| {
        if h == 303 {
            *w = brave_win.clone();
            true
        } else {
            false
        }
    }));
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "abre o brava e abre 10 abas", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(b.t.inputs.borrow()[0].1, Do::FocusWindow(303));
    let hotkeys: Vec<_> =
        b.t.inputs
            .borrow()
            .iter()
            .filter_map(|(_, a)| match a {
                Do::Hotkey(k) => Some(k.clone()),
                _ => None,
            })
            .collect();
    assert_eq!(hotkeys, vec!["ctrl+t"; 10]);
    assert_eq!(m.starts, 0);
}

#[test]
fn test_multi_tabs_refuses_non_browser_window() {
    let mut b = banco_atalho();
    b.cfg.max_actions = 40;
    let code_win = WindowInfo {
        id: 1,
        hwnd: 101,
        pid: 10,
        title: "app.py".into(),
        app: "code.exe".into(),
        minimized: false,
        active: true,
        rect: Some(R),
        elevated: false,
    };
    let calc_win = WindowInfo {
        id: 2,
        hwnd: 202,
        pid: 20,
        title: "Calculadora".into(),
        app: "calculatorapp.exe".into(),
        minimized: false,
        active: true,
        rect: Some(R),
        elevated: false,
    };
    b.s.w = code_win.clone();
    b.s.apps = vec!["Calculadora".into()];
    b.s.wins = vec![code_win.clone()];
    b.s.canonical = Some("Calculadora".into());
    let mut m = ia([DONE_GEMINI]);

    assert_eq!(run_local(&mut b, &mut m, "abre 10 abas", false).1, "Gemini");
    assert!(b.t.inputs.borrow().is_empty());

    b.s.on_open_app = Some(Box::new(move |w, wins, name| {
        *w = calc_win.clone();
        *wins = vec![calc_win.clone(), code_win.clone()];
        Some(name.into())
    }));
    let (kind, _) = run_local(
        &mut b,
        &mut ia([DONE_GEMINI]),
        "abre a calculadora e abre 10 abas",
        false,
    );
    assert_eq!(kind, DoneKind::Limit);
    assert!(
        !b.t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Hotkey(_)))
    );
}

// =========================================================================
// 3. Casos de atalhos de test_motor.py (linhas 306-360 e 1293)
// =========================================================================

#[test]
fn test_atalho_abre_url_sem_ia() {
    let mut b = banco_atalho();
    b.s.on_open_url = Some(Box::new(|w, _| {
        w.title = "YouTube - Google Chrome".into();
        true
    }));
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "abre o YouTube", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(m.starts, 0);
    assert!(m.prompts.is_empty());
    assert_eq!(
        b.t.inputs.borrow()[0].1,
        Do::OpenUrl("https://www.youtube.com".into())
    );
    assert!(!b.t.calls.borrow().contains(&"elements"));
    assert!(!b.t.calls.borrow().contains(&"tabs"));
    assert!(
        !b.metrics
            .resumo()
            .etapas
            .iter()
            .any(|(n, _)| *n == "settle")
    );
}

#[test]
fn test_atalho_teclado_confere_campo_sem_varrer_janela() {
    let mut b = banco_atalho();
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "próxima aba", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(m.starts, 0);
    assert!(!b.t.calls.borrow().contains(&"elements"));
    assert!(b.t.calls.borrow().contains(&"focused"));
    assert_eq!(b.t.inputs.borrow().len(), 1);
}

#[test]
fn test_atalho_de_rolagem_ainda_inspeciona_o_alvo() {
    let mut b = banco_atalho();
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "rola para baixo", false);

    assert_eq!(kind, DoneKind::Done);
    assert_eq!(m.starts, 0);
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "elements")
            .count(),
        1
    );
    assert_eq!(
        b.t.calls
            .borrow()
            .iter()
            .filter(|s| **s == "at_point")
            .count(),
        1
    );
    assert!(
        b.t.inputs
            .borrow()
            .iter()
            .any(|(_, a)| matches!(a, Do::Scroll { .. }))
    );
}

#[test]
fn test_atalho_passa_pela_politica_terminal_e_manual() {
    let mut b = banco_atalho();
    b.s.apps = vec!["Prompt de Comando".into()];
    b.s.canonical = Some("Prompt de Comando".into());
    b.t.reply.set(Some(false));
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_local(&mut b, &mut m, "abre o Prompt de Comando", false);
    assert_eq!(kind, DoneKind::Done);
    assert_eq!(
        b.t.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, Event::Confirm { .. }))
            .count(),
        1
    );
    assert!(b.t.inputs.borrow().is_empty());
    assert_eq!(m.starts, 0);

    let mut b2 = banco_atalho();
    b2.t.reply.set(Some(false));
    let mut m2 = ia([DONE_GEMINI]);
    let (kind2, _) = run_local(&mut b2, &mut m2, "abre o YouTube", true);
    assert_eq!(kind2, DoneKind::Done);
    assert_eq!(
        b2.t.events
            .borrow()
            .iter()
            .filter(|e| matches!(e, Event::Confirm { .. }))
            .count(),
        1
    );
    assert!(b2.t.inputs.borrow().is_empty());
    assert_eq!(m2.starts, 0);
}

#[test]
fn test_pedido_que_se_refere_ao_anterior_nao_vira_atalho() {
    let mut mem = Memoria::default();
    let mut b1 = banco_atalho();
    let mut m1 = ia([DONE_GEMINI]);
    b1.motor()
        .run(&mut m1, &mut mem, "abre ele", None, false)
        .unwrap();
    assert_eq!(m1.prompts.len(), 1);
    assert_eq!(b1.metrics.resumo().motivo_ia, Some("complex"));

    let mut b2 = banco_atalho();
    let mut m2 = ia([DONE_GEMINI]);
    b2.motor()
        .run(&mut m2, &mut mem, "faz de novo", None, false)
        .unwrap();
    assert_eq!(m2.prompts.len(), 1);
    assert_eq!(b2.metrics.resumo().motivo_ia, Some("followup"));

    let mut b3 = banco_atalho();
    let mut m3 = ia([DONE_GEMINI]);
    b3.motor()
        .run(&mut m3, &mut mem, "abre o youtube", None, false)
        .unwrap();
    assert!(m3.prompts.is_empty());
    assert_eq!(m3.starts, 0);
}

// =========================================================================
// 4. Interrupção em cada chamada (cancelar, assumir e corrigir)
// =========================================================================

fn testar_interrupcao_cenario(
    montar: impl Fn() -> (Banco, DeciderFalso, &'static str),
    esperado_inputs: usize,
) {
    let rodar = |at: usize, kind: usize| -> usize {
        let (mut b, mut d, task) = montar();
        let t = b.t.clone();
        let trace = std::rc::Rc::downgrade(&t);
        t.at.set(at);
        if at > 0 {
            *t.hook.borrow_mut() = Some(Box::new(move |c| match kind {
                0 => c.esc(),
                1..=3 => {
                    c.user_took_over([Input::Mouse, Input::Click, Input::Key][kind - 1]);
                    trace.upgrade().unwrap().schedule(1, Controle::resume);
                }
                _ => c.steer("muda o plano", None),
            }));
        }
        let mut m = ia([DONE_GEMINI, DONE_GEMINI, DONE_GEMINI]);
        let res =
            b.motor_com_decider(&mut d)
                .run(&mut m, &mut Memoria::default(), task, None, false);

        if at == 0 {
            assert_eq!(res.unwrap().0, DoneKind::Done);
            assert_eq!(t.inputs.borrow().len(), esperado_inputs);
            assert_eq!(m.starts, 0);
            // Última chamada antes de watch_off/hide_cursor/clear/finish.
            let calls = t.calls.borrow();
            return calls
                .iter()
                .rposition(|s| *s == "watch_off")
                .unwrap_or(calls.len());
        }

        assert!(t.hook.borrow().is_none(), "gancho não disparou em at={at}");
        if kind == 0 {
            let err = res.unwrap_err();
            assert_eq!(err.code, "NOCLIP-E01");
            assert!(
                t.inputs.borrow().iter().all(|(i, _)| *i < at),
                "enviou entrada depois de cancelar em at={at}"
            );
        } else if kind == 4 {
            // Correção (steer) nunca se perde: sempre chega à IA.
            assert_eq!(res.unwrap().0, DoneKind::Done);
            assert!(
                !m.prompts.is_empty(),
                "correção perdida em at={at} (task={task})"
            );
            assert!(
                m.prompts
                    .iter()
                    .any(|p| p.contains("O usuário corrigiu o pedido: muda o plano")),
                "correção ausente do prompt em at={at}"
            );
        } else {
            let ok = res.unwrap();
            assert!(matches!(ok.0, DoneKind::Done | DoneKind::Limit));
            // Nunca repete mais entradas que o cenário completo.
            assert!(
                t.inputs.borrow().len() <= esperado_inputs,
                "repetiu passo em at={at}, kind={kind}: {:?}",
                t.inputs.borrow()
            );
        }
        0
    };

    let limite = rodar(0, 0);
    assert!(limite > 0);
    for at in 1..=limite {
        for kind in 0..5 {
            rodar(at, kind);
        }
    }
}

#[test]
fn interrupcao_sequencia_dois_passos() {
    testar_interrupcao_cenario(
        || {
            let (b, d) = banco_visual();
            (b, d, "abre 2 abas")
        },
        2,
    );
}

#[test]
fn interrupcao_busca_em_campo() {
    testar_interrupcao_cenario(
        || {
            let (mut b, d) = banco_visual();
            setup_search_form(&mut b);
            (
                b,
                d,
                r#"digite "João" no campo de busca e clique em Pesquisar"#,
            )
        },
        3,
    );
}

#[test]
fn interrupcao_pesquisa_que_continua() {
    testar_interrupcao_cenario(
        || {
            let (mut b, mut d) = banco_visual();
            setup_jazz(&mut b);
            b.s.on_open_url = Some(Box::new(|w, _| {
                w.title = "lo-fi - YouTube".into();
                true
            }));
            d.push_choose("alvo_7");
            d.push_choose("yes");
            (
                b,
                d,
                "abre o YouTube, pesquisa lo-fi e coloca o primeiro vídeo",
            )
        },
        3,
    );
}

#[test]
fn interrupcao_menu_dois_cliques() {
    testar_interrupcao_cenario(
        || {
            let (mut b, mut d) = banco_visual();
            let menu = menu_button();
            let link = jazz_link();
            b.s.nodes_seq = [vec![menu.clone()], vec![link.clone()]].into();
            b.s.frames = [0, 0, 50, 50].into();
            b.s.on_at_point = Some(Box::new(move |x, _| {
                if x == 10 {
                    point_for(&menu)
                } else {
                    point_for(&link)
                }
            }));
            d.push_choose("alvo_7");
            (b, d, "clique no menu e depois clique no jazz")
        },
        2,
    );
}

#[test]
fn interrupcao_escolha_decider() {
    testar_interrupcao_cenario(
        || {
            let (mut b, mut d) = banco_visual();
            setup_jazz(&mut b);
            d.push_choose("alvo_7");
            (b, d, "clique no jazz")
        },
        1,
    );
}

// =========================================================================
// 5. Respostas do Decider (só a chave certa no mesmo estado age)
// =========================================================================

#[test]
fn decider_respostas_validas_e_invalidas() {
    // 1. Chave certa -> age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        d.push_choose("alvo_7");
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).0,
            DoneKind::Done
        );
        assert_eq!(b.t.inputs.borrow().len(), 1);
        assert_eq!(m.starts, 0);
    }
    // 2. Chave que não existe -> não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        d.push_choose("alvo_999");
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("uncertain"));
    }
    // 3. None -> não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        d.push_choose_none();
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("uncertain"));
    }
    // 4. Tarde demais -> descarta Pending e não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        b.cfg.decisions_vision_timeout_ms = 30;
        d.chooses.push_back(Some(DeciderReply::AfterMs {
            delay_ms: 80,
            value: Some("alvo_7".into()),
        }));
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("timeout"));
        assert_eq!(d.dropped.get(), 1);
    }
    // 5. Depois de a janela mudar -> não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        let orig = b.s.w.clone();
        let other = WindowInfo {
            hwnd: 99,
            ..orig.clone()
        };
        // observe -> orig; pick before -> orig; pick after -> other
        b.s.fg_seq = [orig.clone(), orig.clone(), orig, other].into();
        d.push_choose("alvo_7");
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("changed"));
    }
    // 6. Depois de o título mudar -> não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        let orig = b.s.w.clone();
        let renamed = WindowInfo {
            title: "Outro Título".into(),
            ..orig.clone()
        };
        b.s.fg_seq = [orig.clone(), orig.clone(), orig, renamed].into();
        d.push_choose("alvo_7");
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("changed"));
    }
    // 7. Nunca responde -> descarta Pending e não age
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        b.cfg.decisions_vision_timeout_ms = 30;
        d.chooses.push_back(Some(DeciderReply::Never));
        let mut m = ia([DONE_GEMINI]);
        assert_eq!(
            run_visual(&mut b, &mut d, &mut m, "clique no jazz", false).1,
            "Gemini"
        );
        assert!(b.t.inputs.borrow().is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("timeout"));
        assert_eq!(d.dropped.get(), 1);
    }
}

// =========================================================================
// 6. Privacidade: small_picture e choose nunca são chamados
// =========================================================================

#[test]
fn privacidade_nunca_fotografa_nem_pergunta() {
    // Título privado
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        b.s.w.title = "Banco Central - Login".into();
        assert_eq!(
            run_visual(
                &mut b,
                &mut d,
                &mut ia([DONE_GEMINI]),
                "clique no jazz",
                false
            )
            .1,
            "Gemini"
        );
        assert!(b.s.small_marks.is_empty());
        assert!(d.seen_chooses.is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("privacy"));
    }
    // Campo de senha nos controles
    {
        let (mut b, mut d) = banco_visual();
        let mut pw = search_field();
        pw.password = true;
        b.s.nodes = vec![jazz_link(), pw];
        assert_eq!(
            run_visual(
                &mut b,
                &mut d,
                &mut ia([DONE_GEMINI]),
                "clique no jazz",
                false
            )
            .1,
            "Gemini"
        );
        assert!(b.s.small_marks.is_empty());
        assert!(d.seen_chooses.is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("privacy"));
    }
    // Foco em senha
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        b.s.f.is_password = true;
        assert_eq!(
            run_visual(
                &mut b,
                &mut d,
                &mut ia([DONE_GEMINI]),
                "clique no jazz",
                false
            )
            .1,
            "Gemini"
        );
        assert!(b.s.small_marks.is_empty());
        assert!(d.seen_chooses.is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("privacy"));
    }
    // Rótulo perigoso: nunca vira opção
    {
        let (mut b, mut d) = banco_visual();
        let mut danger = jazz_link();
        danger.name = "Comprar agora".into();
        b.s.nodes = vec![danger];
        assert_eq!(
            run_visual(
                &mut b,
                &mut d,
                &mut ia([DONE_GEMINI]),
                "clique no jazz",
                false
            )
            .1,
            "Gemini"
        );
        assert!(b.s.small_marks.is_empty());
        assert!(d.seen_chooses.is_empty());
    }
    // Área fora da janela (popup maior que a janela)
    {
        let (mut b, mut d) = banco_visual();
        setup_jazz(&mut b);
        b.s.w.rect = Some(Rect {
            left: 10,
            top: 10,
            right: 50,
            bottom: 50,
        });
        b.s.pops = vec![1];
        b.s.rects = vec![R, R];
        assert_eq!(
            run_visual(
                &mut b,
                &mut d,
                &mut ia([DONE_GEMINI]),
                "clique no jazz",
                false
            )
            .1,
            "Gemini"
        );
        assert!(b.s.small_marks.is_empty());
        assert!(d.seen_chooses.is_empty());
        assert_eq!(b.metrics.resumo().motivo_ia, Some("privacy"));
    }
}

// =========================================================================
// 7. max_* = 0 sem estouro de conta
// =========================================================================

#[test]
fn limites_zero_sem_estouro() {
    let (mut b, mut d) = banco_visual();
    b.cfg.max_actions = 0;
    b.cfg.max_seconds = 0;
    b.cfg.max_batch_steps = 0;
    b.cfg.max_internal_steps = 0;
    b.cfg.max_failures = 0;
    b.cfg.max_turns_per_session = 0;
    setup_jazz(&mut b);
    d.push_choose("alvo_7");
    let mut m = ia([DONE_GEMINI]);

    let (kind, _) = run_visual(&mut b, &mut d, &mut m, "clique no jazz", false);
    assert_eq!(kind, DoneKind::Done);
    assert_eq!(m.starts, 0);

    // Sequência local com max_actions = 0 e max_seconds = 0 (deadline = Duration::MAX)
    let mut b2 = banco_atalho();
    b2.cfg.max_actions = 0;
    b2.cfg.max_seconds = 0;
    b2.cfg.max_batch_steps = 0;
    let mut m2 = ia([DONE_GEMINI]);
    let (kind2, _) = run_local(&mut b2, &mut m2, "abre 3 abas", false);
    assert_eq!(kind2, DoneKind::Done);
    assert_eq!(b2.t.inputs.borrow().len(), 3);
    assert_eq!(m2.starts, 0);

    // Pesquisa que continua com max_seconds = 0 (deadline = Duration::MAX)
    let (mut b3, mut d3) = banco_visual();
    b3.cfg.max_actions = 0;
    b3.cfg.max_seconds = 0;
    b3.cfg.max_batch_steps = 0;
    setup_jazz(&mut b3);
    b3.s.on_open_url = Some(Box::new(|w, _| {
        w.title = "lo-fi - YouTube".into();
        true
    }));
    d3.push_choose("alvo_7");
    d3.push_choose("yes");
    let (kind3, text3) = run_visual(
        &mut b3,
        &mut d3,
        &mut ia([DONE_GEMINI]),
        "abre o YouTube, pesquisa lo-fi e coloca o primeiro vídeo",
        false,
    );
    assert_eq!(kind3, DoneKind::Done);
    assert!(text3.contains("está tocando"));
}

// =========================================================================
// Casos somados na revisão
// =========================================================================

#[test]
fn correcao_depois_de_agir_leva_o_que_ja_foi_feito() {
    let mut conferidos = 0;
    for at in 1..200 {
        let mut b = banco_atalho();
        b.t.at.set(at);
        *b.t.hook.borrow_mut() = Some(Box::new(|c| c.steer("muda o plano", None)));
        let mut m = ia([DONE_GEMINI]);
        run_local(&mut b, &mut m, "abre 2 abas", false);
        if b.t.hook.borrow().is_some() {
            break;
        }
        if b.t.inputs.borrow().len() == 1 && !m.prompts.is_empty() {
            assert!(m.prompts[0].contains("ctrl+t"), "at={at}: {}", m.prompts[0]);
            conferidos += 1;
        }
    }
    assert!(conferidos > 0);
}

#[test]
fn correcao_durante_resposta_imediata_vai_para_a_ia() {
    // Antes de começar e enquanto lê o título.
    for at in 1..=3 {
        let mut b = banco_atalho();
        b.t.at.set(at);
        *b.t.hook.borrow_mut() = Some(Box::new(|c| c.steer("muda o plano", None)));
        let mut m = ia([DONE_GEMINI]);

        let (_, text) = run_local(&mut b, &mut m, "qual a janela ativa?", false);

        assert_eq!(text, "Gemini", "at={at}");
        assert!(m.prompts[0].contains("muda o plano"));
    }
}

#[test]
fn aba_privada_ou_perigosa_nunca_vira_opcao() {
    let (mut b, mut d) = banco_visual();
    d.push_choose_none();
    b.s.tabs_list = ["Meu correio", "Banco - Login", "Comprar agora"]
        .iter()
        .zip(7..)
        .map(|(title, id)| TabInfo {
            id,
            window_id: 1,
            title: (*title).into(),
            active: false,
        })
        .collect();

    run_visual(
        &mut b,
        &mut d,
        &mut ia([DONE_GEMINI]),
        "vai pra aba de email",
        false,
    );

    let labels: Vec<_> = d.seen_chooses[0].choices.iter().map(|c| &c.1).collect();
    assert_eq!(labels, ["Aba · Meu correio"]);
}

#[test]
fn dois_controles_com_o_nome_pedido_vao_para_a_ia() {
    let mut twin = jazz_link();
    twin.element_id = 8;
    let request = Intent::Click {
        label: "jazz ao vivo".into(),
        kind: noclip_core::atalhos::ControlKind::Any,
    };
    assert_eq!(vd::controls(&[jazz_link()], &request).len(), 1);
    assert!(vd::controls(&[jazz_link(), twin], &request).is_empty());
}
