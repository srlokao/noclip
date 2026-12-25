//! Demonstração e medição de custo dos realces na tela (`noclip_ui::realces`).
//!
//! Exemplos de uso:
//!   realces --modo caixa-cima --escala 100 --origem 200,120 --em-prints --segundos 1.5
//!   realces --custo alvo-pulsando --segundos 10

use std::{
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use noclip_ui::realces::{OpcoesRealces, Realces};
use windows::Win32::{
    Foundation::FILETIME,
    Graphics::Dwm::DwmFlush,
    System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::{
            GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessTimes,
        },
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage},
    },
};

struct Config {
    modo: String,
    escala_pct: u32,
    origem: (i32, i32),
    segundos: f64,
    em_prints: bool,
    reduzido: bool,
    custo: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            modo: "caixa-cima".into(),
            escala_pct: 100,
            origem: (200, 120),
            segundos: 1.6,
            em_prints: false,
            reduzido: false,
            custo: None,
        }
    }
}

fn ler_args() -> Config {
    let mut cfg = Config::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--modo" => {
                if let Some(v) = args.next() {
                    cfg.modo = v;
                }
            }
            "--escala" => {
                if let Some(v) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                    cfg.escala_pct = v.max(100);
                }
            }
            "--origem" => {
                if let Some(s) = args.next()
                    && let Some((x, y)) = s.split_once(',')
                    && let (Ok(x), Ok(y)) = (x.parse(), y.parse())
                {
                    cfg.origem = (x, y);
                }
            }
            "--segundos" => {
                if let Some(v) = args.next().and_then(|s| s.parse::<f64>().ok()) {
                    cfg.segundos = v.max(0.1);
                }
            }
            "--em-prints" => cfg.em_prints = true,
            "--reduzido" => cfg.reduzido = true,
            "--custo" => cfg.custo = args.next(),
            _ => {}
        }
    }
    cfg
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega mensagens pendentes desta thread.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn filetime_para_s(ft: FILETIME) -> f64 {
    let ticks = (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime);
    ticks as f64 / 10_000_000.0
}

fn ler_cpu_processo_s() -> f64 {
    let mut c = FILETIME::default();
    let mut e = FILETIME::default();
    let mut k = FILETIME::default();
    let mut u = FILETIME::default();
    // SAFETY: consulta tempos de CPU do próprio processo.
    unsafe {
        if GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u).is_ok() {
            filetime_para_s(k) + filetime_para_s(u)
        } else {
            0.0
        }
    }
}

fn ler_recursos() -> (usize, usize, u32, u32) {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: consulta memória e objetos GDI/USER do próprio processo.
    unsafe {
        let p = GetCurrentProcess();
        let gdi = GetGuiResources(p, GR_GDIOBJECTS);
        let user = GetGuiResources(p, GR_USEROBJECTS);
        let ok = K32GetProcessMemoryInfo(
            p,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        );
        if ok.as_bool() {
            (pmc.WorkingSetSize, pmc.PrivateUsage, gdi, user)
        } else {
            (0, 0, gdi, user)
        }
    }
}

fn rodar_custo(cenario: &str, segundos: f64, scale: f32) -> ExitCode {
    let Ok(realces) = Realces::criar(OpcoesRealces {
        excluir_captura: true,
        movimento_reduzido: Some(false),
        escala_forcada: Some(scale),
    }) else {
        eprintln!("Não foi possível criar Realces.");
        return ExitCode::from(1);
    };
    let ctrl = realces.controle();

    // Posição fora da área visível dos monitores.
    let bx = -4000i32;
    let by = -4000i32;

    if cenario == "ciclos-500" {
        for _ in 0..10 {
            ctrl.show_highlight_box((bx, by, bx + 180, by + 60), "Clique aqui");
            ctrl.show_target((bx + 250, by + 100), "Alvo", "mostrar");
            ctrl.follow(bx + 50, by + 50);
            bombear();
            ctrl.clear();
            bombear();
        }
        let (ws0, priv0, gdi0, user0) = ler_recursos();
        for i in 0..500 {
            ctrl.show_scope(
                (bx - 40, by - 40, bx + 320, by + 220),
                if i % 2 == 0 { "fazer" } else { "mostrar" },
            );
            ctrl.show_highlight_box((bx, by, bx + 180, by + 60), "Clique aqui");
            ctrl.show_target((bx + 250, by + 100), "Alvo", "mostrar");
            ctrl.follow(bx + 50 + (i % 10), by + 50);
            bombear();
            ctrl.clear();
            bombear();
        }
        let (ws1, priv1, gdi1, user1) = ler_recursos();
        println!(
            "CICLOS500 ws0={ws0} ws1={ws1} priv0={priv0} priv1={priv1} delta_priv={} gdi0={gdi0} gdi1={gdi1} user0={user0} user1={user1}",
            priv1 as isize - priv0 as isize
        );
        return ExitCode::SUCCESS;
    }

    match cenario {
        "halo-parado" => {
            ctrl.follow(bx, by);
            bombear();
        }
        "follow-125" => {
            ctrl.follow(bx, by);
            bombear();
        }
        "alvo-pulsando" => {
            ctrl.show_target((bx, by), "Alvo", "mostrar");
            bombear();
        }
        outro => {
            eprintln!("Cenário desconhecido: {outro}");
            return ExitCode::from(2);
        }
    }

    // Aquece 200 ms antes de medir.
    thread::sleep(Duration::from_millis(200));
    bombear();

    let desenhos0 = realces.desenhos();
    let cpu0 = ler_cpu_processo_s();
    let t0 = Instant::now();
    let dur = Duration::from_secs_f64(segundos);

    if cenario == "follow-125" {
        let mut passo = 0i32;
        let intervalo = Duration::from_millis(8); // 125 Hz
        let mut proximo = t0;
        while t0.elapsed() < dur {
            proximo += intervalo;
            ctrl.follow(bx + (passo % 60), by + ((passo / 2) % 40));
            passo += 1;
            bombear();
            let agora = Instant::now();
            if proximo > agora {
                thread::sleep(proximo - agora);
            }
        }
    } else {
        while t0.elapsed() < dur {
            bombear();
            thread::sleep(Duration::from_millis(16));
        }
    }

    let dt = t0.elapsed().as_secs_f64().max(0.001);
    let cpu_s = (ler_cpu_processo_s() - cpu0).max(0.0);
    let cpu_pct = (cpu_s / dt) * 100.0;
    let desenhos_delta = realces.desenhos().saturating_sub(desenhos0);
    let (ws, priv_b, gdi, user) = ler_recursos();
    println!(
        "CUSTO cenario={cenario} dt_s={dt:.2} cpu_pct={cpu_pct:.3} desenhos={desenhos_delta} ws_mb={:.2} priv_mb={:.2} gdi={gdi} user={user}",
        ws as f64 / (1024.0 * 1024.0),
        priv_b as f64 / (1024.0 * 1024.0),
    );
    ctrl.clear();
    bombear();
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    // SAFETY: ativa DPI por monitor v2 antes de criar janelas.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let cfg = ler_args();
    let s = cfg.escala_pct as f32 / 100.0;
    if let Some(cenario) = &cfg.custo {
        return rodar_custo(cenario, cfg.segundos, s);
    }

    let Ok(realces) = Realces::criar(OpcoesRealces {
        excluir_captura: !cfg.em_prints,
        movimento_reduzido: Some(cfg.reduzido),
        escala_forcada: Some(s),
    }) else {
        eprintln!("Não foi possível criar Realces.");
        return ExitCode::from(1);
    };
    let ctrl = realces.controle();
    let (ox, oy) = cfg.origem;
    let px = |v: f32| (v * s).round() as i32;

    match cfg.modo.as_str() {
        "halo" => {
            ctrl.follow(ox + px(260.0), oy + px(150.0));
        }
        "halo-onda" => {
            ctrl.follow(ox + px(260.0), oy + px(150.0));
        }
        "escopo" => {
            ctrl.show_scope(
                (ox + px(80.0), oy + px(70.0), ox + px(440.0), oy + px(250.0)),
                "fazer",
            );
        }
        "escopo-mostrar" => {
            ctrl.show_scope(
                (ox + px(80.0), oy + px(70.0), ox + px(440.0), oy + px(250.0)),
                "mostrar",
            );
        }
        "alvo" => {
            ctrl.show_target((ox + px(260.0), oy + px(160.0)), "", "fazer");
        }
        "alvo-rotulo" => {
            ctrl.show_target((ox + px(170.0), oy + px(160.0)), "Botão Enviar", "mostrar");
        }
        "caixa-cima" => {
            ctrl.show_highlight_box(
                (
                    ox + px(180.0),
                    oy + px(170.0),
                    ox + px(340.0),
                    oy + px(220.0),
                ),
                "Clique aqui para continuar",
            );
        }
        "caixa-baixo" => {
            ctrl.show_highlight_box(
                (ox + px(180.0), oy + px(20.0), ox + px(340.0), oy + px(64.0)),
                "Clique aqui para continuar",
            );
        }
        "caixa-longa" => {
            ctrl.show_highlight_box(
                (ox + px(180.0), oy + px(210.0), ox + px(340.0), oy + px(260.0)),
                "Clique neste botão para confirmar o envio do relatório semanal com os dois anexos preparados para a equipe do projeto.",
            );
        }
        outro => {
            eprintln!("Modo desconhecido: {outro}");
            return ExitCode::from(2);
        }
    }

    bombear();
    // SAFETY: garante primeiro quadro composto pelo DWM.
    unsafe {
        let _ = DwmFlush();
    }

    if cfg.modo == "halo-onda" {
        // Dispara a onda exatamente quando avisa READY para o comparador fotografar no meio (~180 ms).
        ctrl.ripple(ox + px(260.0), oy + px(150.0));
        bombear();
        // SAFETY: garante início da onda no DWM.
        unsafe {
            let _ = DwmFlush();
        }
    }
    println!("READY");

    let inicio = Instant::now();
    let limite = Duration::from_secs_f64(cfg.segundos);
    while inicio.elapsed() < limite {
        bombear();
        thread::sleep(Duration::from_millis(10));
    }

    ctrl.clear();
    bombear();
    ExitCode::SUCCESS
}
