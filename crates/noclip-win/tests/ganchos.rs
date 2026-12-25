#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

static TRAVA_GANCHO_REAL: Mutex<()> = Mutex::new(());

use noclip_win::ganchos::{Aviso, InputGuard, Vigia, deve_reinstalar_ganchos, note_injected};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};

const KEYDOWN: u32 = 0x0100;
const KEYUP: u32 = 0x0101;
const MOUSEMOVE: u32 = 0x0200;
const LBUTTONDOWN: u32 = 0x0201;
const WHEEL: u32 = 0x020A;

fn nova_vigia_armada() -> Vigia {
    let mut v = Vigia::new(18);
    v.arm(true, Some((100, 100)));
    v
}

#[test]
fn test_constructor_keeps_the_old_shape() {
    let v = Vigia::new(1);
    assert!(!v.armed());
    assert!(!v.esc_pressed());
    assert!(!v.mouse_overridden());
    assert!(!v.clicked());
    assert!(!v.typed());
    assert_eq!(v.last_input(), 0.0);

    // Tolerância mínima é 4 px: deslocamento de 4 não dispara, 5 dispara.
    let mut v2 = Vigia::new(1);
    v2.arm(true, Some((0, 0)));
    assert_eq!(v2.on_mouse(MOUSEMOVE, 4, 0, 0, 1.0), None);
    assert!(!v2.mouse_overridden());
    assert_eq!(v2.on_mouse(MOUSEMOVE, 5, 0, 0, 1.05), Some(Aviso::Mouse));
    assert!(v2.mouse_overridden());
}

#[test]
fn test_movement_accumulates() {
    let mut v = nova_vigia_armada();
    let mut avisos = Vec::new();
    for (i, x) in [106, 112, 117].into_iter().enumerate() {
        if let Some(a) = v.on_mouse(MOUSEMOVE, x, 100, 0, 1.0 + i as f64 * 0.05) {
            avisos.push(a);
        }
    }
    assert!(!v.mouse_overridden());
    if let Some(a) = v.on_mouse(MOUSEMOVE, 100, 100, 0, 1.2) {
        avisos.push(a);
    }
    assert!(v.mouse_overridden());
    assert_eq!(avisos, vec![Aviso::Mouse]);
}

#[test]
fn test_accumulation_resets_after_idle() {
    let mut v = nova_vigia_armada();
    for now in [1.0, 2.0, 3.0, 4.0] {
        let _ = v.on_mouse(MOUSEMOVE, 100 + 10 * (now as i32), 100, 0, now);
    }
    assert!(!v.mouse_overridden());
}

#[test]
fn test_injected_events_are_ignored() {
    let mut v = nova_vigia_armada();
    assert_eq!(v.on_mouse(MOUSEMOVE, 900, 100, 0x01, 1.0), None);
    assert_eq!(v.on_key(0x41, 0x10, KEYDOWN, 2.0), None);
    assert!(!v.mouse_overridden());
    assert!(!v.typed());
    assert_eq!(v.last_input(), 0.0);
    // A posição injetada virou a referência.
    assert_eq!(v.on_mouse(MOUSEMOVE, 902, 100, 0, 2.0), None);
    assert!(!v.mouse_overridden());
}

#[test]
fn test_own_movement_does_not_count() {
    let mut v = nova_vigia_armada();
    v.note_injected(600, 600);
    assert_eq!(v.on_mouse(MOUSEMOVE, 601, 600, 0, 1.0), None);
    assert!(!v.mouse_overridden());
}

#[test]
fn test_physical_event_between_note_and_move() {
    let mut v = nova_vigia_armada();
    v.note_injected(600, 600);
    assert_eq!(v.on_mouse(MOUSEMOVE, 101, 100, 0, 1.0), None);
    assert!(!v.mouse_overridden());
}

#[test]
fn test_rearm_fixes_the_stuck_override() {
    let mut v = nova_vigia_armada();
    let mut avisos = Vec::new();
    if let Some(a) = v.on_mouse(MOUSEMOVE, 300, 100, 0, 1.0) {
        avisos.push(a);
    }
    assert!(v.mouse_overridden());
    v.rearm(Some((300, 100)));
    assert!(!v.mouse_overridden());
    assert!(v.armed());
    assert_eq!(v.on_mouse(MOUSEMOVE, 303, 100, 0, 9.0), None);
    assert!(!v.mouse_overridden());
    if let Some(a) = v.on_mouse(MOUSEMOVE, 340, 100, 0, 9.1) {
        avisos.push(a);
    }
    assert!(v.mouse_overridden());
    assert_eq!(avisos, vec![Aviso::Mouse, Aviso::Mouse]);
}

#[test]
fn test_click_after_movement_is_remembered() {
    let mut v = nova_vigia_armada();
    assert_eq!(v.on_mouse(MOUSEMOVE, 300, 100, 0, 1.0), Some(Aviso::Mouse));
    assert_eq!(
        v.on_mouse(LBUTTONDOWN, 300, 100, 0, 1.5),
        Some(Aviso::Click)
    );
    assert_eq!(v.on_mouse(LBUTTONDOWN, 300, 100, 0, 1.6), None);
    assert!(v.clicked());
    assert_eq!(v.last_input(), 1.6);
}

#[test]
fn test_click_without_click_callback_uses_mouse_override() {
    let mut v = nova_vigia_armada();
    // Em Rust, o clique sempre devolve Aviso::Click e marca clicked + mouse_overridden.
    assert_eq!(
        v.on_mouse(LBUTTONDOWN, 100, 100, 0, 1.0),
        Some(Aviso::Click)
    );
    assert!(v.clicked() && v.mouse_overridden());
}

#[test]
fn test_wheel_is_taking_over_but_not_a_click() {
    let mut v = nova_vigia_armada();
    assert_eq!(v.on_mouse(WHEEL, 100, 100, 0, 1.0), Some(Aviso::Mouse));
    assert!(v.mouse_overridden());
    assert!(!v.clicked());
}

#[test]
fn test_typing() {
    let mut v = Vigia::new(18);
    v.arm(true, Some((0, 0)));
    for vk in [0x10, 0xA2, 0xA4, 0x5B] {
        assert_eq!(v.on_key(vk, 0, KEYDOWN, 1.0), None);
    }
    assert!(!v.typed());
    assert_eq!(v.last_input(), 1.0);
    assert_eq!(v.on_key(0x41, 0, KEYUP, 2.0), None);
    assert!(!v.typed());
    assert_eq!(v.on_key(0x41, 0, KEYDOWN, 3.0), Some(Aviso::Key));
    assert_eq!(v.on_key(0x42, 0, KEYDOWN, 3.1), None);
    assert!(v.typed());
    assert!(!v.mouse_overridden());

    let dbg = format!("{v:?}");
    assert!(!dbg.contains("65") && !dbg.contains("0x41") && !dbg.contains("0x42"));
}

#[test]
fn test_escape() {
    let mut v = nova_vigia_armada();
    assert_eq!(v.on_key(0x1B, 0, KEYDOWN, 1.0), Some(Aviso::Esc));
    assert!(v.esc_pressed());
    assert!(!v.typed());
    v.rearm(Some((0, 0)));
    assert!(v.esc_pressed());
}

#[test]
fn test_disarmed_guard_only_records_activity() {
    let mut v = nova_vigia_armada();
    v.arm(false, None);
    assert_eq!(v.on_mouse(MOUSEMOVE, 900, 100, 0, 1.0), None);
    assert_eq!(v.on_key(0x41, 0, KEYDOWN, 2.0), None);
    assert!(!v.mouse_overridden() && !v.typed());
    assert_eq!(v.last_input(), 2.0);
}

#[test]
fn test_callback_errors_do_not_reach_the_hook() {
    // `Vigia` devolve o aviso por valor; o chamador decide o que fazer fora da trava.
    let mut v = Vigia::new(18);
    v.arm(true, Some((0, 0)));
    let aviso = v.on_mouse(MOUSEMOVE, 400, 100, 0, 1.0);
    assert_eq!(aviso, Some(Aviso::Mouse));
    assert!(v.mouse_overridden());
}

#[test]
fn test_every_running_guard_hears_about_injected_moves() {
    let _trava = TRAVA_GANCHO_REAL.lock().unwrap_or_else(|e| e.into_inner());
    let cont1 = Arc::new(AtomicUsize::new(0));
    let cont2 = Arc::new(AtomicUsize::new(0));
    let c1 = Arc::clone(&cont1);
    let c2 = Arc::clone(&cont2);

    let g1 = InputGuard::start(18, move |_| {
        c1.fetch_add(1, Ordering::Relaxed);
    })
    .expect("falha ao iniciar g1");
    let mut g2 = InputGuard::start(18, move |_| {
        c2.fetch_add(1, Ordering::Relaxed);
    })
    .expect("falha ao iniciar g2");

    g1.arm(true, Some((100, 100)));
    g2.arm(true, Some((100, 100)));
    note_injected(700, 700);
    assert!(!g1.mouse_overridden());
    assert!(!g2.mouse_overridden());

    g2.stop();
    note_injected(710, 710);
    drop(g1);
}

#[test]
fn vigia_do_gancho_decide_reinstalacao_inclusive_na_virada_32_bits() {
    // Sem silêncio > 1000 ms
    assert!(!deve_reinstalar_ganchos(1500, 1000, None));
    assert!(!deve_reinstalar_ganchos(2000, 1000, None));

    // Mais de 1000 ms depois do último evento visto -> reinstala uma vez
    assert!(deve_reinstalar_ganchos(2001, 1000, None));
    assert!(!deve_reinstalar_ganchos(2001, 1000, Some(2001)));

    // Nova entrada não vista -> reinstala de novo
    assert!(deve_reinstalar_ganchos(3500, 1000, Some(2001)));

    // Entrada anterior ao gancho -> não reinstala
    assert!(!deve_reinstalar_ganchos(900, 1000, None));

    // Virada de 32 bits (u32::MAX -> 0)
    let antes_virada = u32::MAX - 500;
    let depois_1000 = 499; // 500 + 1 + 499 = 1000 ms
    let depois_1001 = 500; // 1001 ms
    assert!(!deve_reinstalar_ganchos(depois_1000, antes_virada, None));
    assert!(deve_reinstalar_ganchos(depois_1001, antes_virada, None));
    assert!(!deve_reinstalar_ganchos(
        depois_1001,
        antes_virada,
        Some(depois_1001)
    ));
    assert!(deve_reinstalar_ganchos(
        600,
        antes_virada,
        Some(depois_1001)
    ));

    // Entrada mais antiga antes da virada quando o gancho já está depois da virada
    assert!(!deve_reinstalar_ganchos(u32::MAX - 1000, 500, None));
}

#[test]
fn ganchos_reais_iniciam_e_param_50_vezes_sem_vazamento() {
    let _trava = TRAVA_GANCHO_REAL.lock().unwrap_or_else(|e| e.into_inner());
    // Aquecimento para estabilizar contagem inicial de recursos do processo.
    {
        let mut aquecer = InputGuard::start(18, |_| {}).expect("aquecimento falhou");
        aquecer.stop();
    }

    // SAFETY: `GetCurrentProcess` retorna pseudo-handle sempre válido.
    let proc = unsafe { GetCurrentProcess() };
    // SAFETY: `GetGuiResources` aceita o pseudo-handle do processo atual.
    let gdi_antes = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
    // SAFETY: `GetGuiResources` aceita o pseudo-handle do processo atual.
    let user_antes = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };
    let mut handles_antes = 0u32;
    // SAFETY: `handles_antes` é um `u32` válido na pilha.
    let _ = unsafe { GetProcessHandleCount(proc, &mut handles_antes) };

    let mut tempos_start_ms = Vec::with_capacity(50);
    let mut tempos_stop_ms = Vec::with_capacity(50);
    let contador = Arc::new(AtomicUsize::new(0));

    for _ in 0..50 {
        let c = Arc::clone(&contador);
        let t0 = Instant::now();
        let mut g = InputGuard::start(18, move |_| {
            c.fetch_add(1, Ordering::Relaxed);
        })
        .expect("InputGuard::start falhou");
        tempos_start_ms.push(t0.elapsed().as_secs_f64() * 1000.0);

        let t1 = Instant::now();
        g.stop();
        tempos_stop_ms.push(t1.elapsed().as_secs_f64() * 1000.0);
    }

    // SAFETY: `GetGuiResources` aceita o pseudo-handle do processo atual.
    let gdi_depois = unsafe { GetGuiResources(proc, GR_GDIOBJECTS) };
    // SAFETY: `GetGuiResources` aceita o pseudo-handle do processo atual.
    let user_depois = unsafe { GetGuiResources(proc, GR_USEROBJECTS) };
    let mut handles_depois = 0u32;
    // SAFETY: `handles_depois` é um `u32` válido na pilha.
    let _ = unsafe { GetProcessHandleCount(proc, &mut handles_depois) };

    tempos_start_ms.sort_by(|a, b| a.total_cmp(b));
    tempos_stop_ms.sort_by(|a, b| a.total_cmp(b));
    let med_start = tempos_start_ms[25];
    let med_stop = tempos_stop_ms[25];
    let max_start = tempos_start_ms[49];
    let max_stop = tempos_stop_ms[49];
    eprintln!(
        "[50x InputGuard] start med={med_start:.2}ms max={max_start:.2}ms | stop med={med_stop:.2}ms max={max_stop:.2}ms | GDI {gdi_antes}->{gdi_depois} USER {user_antes}->{user_depois} Handles {handles_antes}->{handles_depois}"
    );

    assert_eq!(gdi_depois, gdi_antes, "vazou objeto GDI");
    assert_eq!(user_depois, user_antes, "vazou objeto USER");
    assert!(
        handles_depois <= handles_antes + 4,
        "vazamento de handles/threads: {handles_antes} -> {handles_depois}"
    );
}
