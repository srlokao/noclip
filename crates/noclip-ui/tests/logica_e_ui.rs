mod apoio;

use apoio::VigiaFoco;

use std::{cell::RefCell, rc::Rc};

use noclip_core::{
    capsula::{Area, Machine},
    contrato::{Icon, Phase},
};
use noclip_ui::{
    animacao::Spring,
    janela::{Capsula, OpcoesCapsula, Ponteiro, escalar_px},
    texto::elipsizar_com,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::{SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE},
};

#[test]
fn mola_bate_com_valores_gerados_pelo_python() {
    // Valores gerados por `ilha.Spring(300.0)` com target=420.0 (response=0.34, damping=0.86).
    let esperado_sub = [
        (0.016, 304.427547, 506.547071, false),
        (0.016, 314.952918, 776.699768, false),
        (0.032, 342.763110, 891.934547, false),
        (0.050, 381.613964, 624.465660, false),
        (0.080, 412.449458, 192.465535, false),
        (0.100, 420.364184, 14.658258, false),
        (0.150, 420.202670, -3.240382, false),
        (0.200, 420.000000, 0.000000, true),
    ];

    let mut s = Spring::padrao(300.0);
    s.target = 420.0;
    for &(dt, v_py, vel_py, settled_py) in &esperado_sub {
        let v = s.step(dt);
        assert!(
            (v - v_py).abs() < 1e-5,
            "valor divergiu do Python em dt={dt}: rust={v}, py={v_py}"
        );
        assert!(
            (s.velocity - vel_py).abs() < 1e-4,
            "velocidade divergiu do Python em dt={dt}: rust={}, py={vel_py}",
            s.velocity
        );
        assert_eq!(s.settled(), settled_py);
    }

    // Caso criticamente amortecido (damping=1.0).
    let esperado_crit = [
        (0.05, 23.630945, 677.773749, false),
        (0.05, 55.129077, 538.056122, false),
        (0.10, 88.343219, 169.544321, false),
        (0.20, 99.482909, 8.417141, false),
        (0.30, 100.000000, 0.000000, true),
    ];
    let mut s2 = Spring::new(0.0, 0.34, 1.0);
    s2.target = 100.0;
    for &(dt, v_py, vel_py, settled_py) in &esperado_crit {
        let v = s2.step(dt);
        assert!((v - v_py).abs() < 1e-5, "rust={v}, py={v_py}");
        assert!((s2.velocity - vel_py).abs() < 1e-4);
        assert_eq!(s2.settled(), settled_py);
    }
}

#[test]
fn reticencias() {
    let medir = |s: &str| s.chars().count() as f32 * 7.5;
    let curto = elipsizar_com("Abrindo YouTube", 200.0, medir);
    assert_eq!(curto, "Abrindo YouTube");
    let longo = elipsizar_com(
        "Lendo a página inteira para encontrar o resultado",
        120.0,
        medir,
    );
    assert!(longo.ends_with('…'));
    assert!(medir(&longo) <= 120.0);
}

#[test]
fn cliques_via_mensagens_disparam_eventos_sem_roubar_foco() {
    let foco = VigiaFoco::nova();

    let mut maquina = Machine::default();
    maquina.reduced = true;
    maquina.busy = true;
    maquina.working("Abrindo o YouTube", Some(Icon::Globo), Phase::Agindo);
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        posicao_inicial: Some((700, 0)),
        maquina: maquina.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("falha ao criar cápsula de teste");

    let eventos = Rc::new(RefCell::new(Vec::<Ponteiro>::new()));
    let ev_clone = Rc::clone(&eventos);
    capsula.ao_ponteiro(move |estado, ponteiro| {
        match ponteiro {
            Ponteiro::Sobre(a) => maquina.hover = a,
            Ponteiro::Apertou(a) => {
                maquina.press = Some(a);
                ev_clone.borrow_mut().push(ponteiro);
            }
            _ => {
                maquina.press = None;
                ev_clone.borrow_mut().push(ponteiro);
            }
        }
        estado.atualizar(&maquina);
    });

    capsula.mostrar();
    foco.conferir();

    let hwnd = capsula.hwnd_entrada();
    let cy = escalar_px(21, 96);
    let pack = |x: i32, y: i32| LPARAM(((y & 0xFFFF) << 16 | (x & 0xFFFF)) as isize);

    // 1. Move o ponteiro sobre a cápsula para ativar hover (torna o botão Pausar visível).
    let x_corpo = escalar_px(100, 96);
    // SAFETY: envia mensagens sintéticas diretamente ao wndproc da nossa janela de entrada.
    unsafe {
        let _ = SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(0)), Some(pack(x_corpo, cy)));
        // Clique no corpo.
        let _ = SendMessageW(
            hwnd,
            WM_LBUTTONDOWN,
            Some(WPARAM(1)),
            Some(pack(x_corpo, cy)),
        );
        let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(pack(x_corpo, cy)));

        // Clique em Pausar. A ilha cresceu para ele caber.
        let w = capsula.geometria().entrada.largura;
        let x_pausar = w - escalar_px(53, 96);
        let _ = SendMessageW(
            hwnd,
            WM_MOUSEMOVE,
            Some(WPARAM(0)),
            Some(pack(x_pausar, cy)),
        );
        let _ = SendMessageW(
            hwnd,
            WM_LBUTTONDOWN,
            Some(WPARAM(1)),
            Some(pack(x_pausar, cy)),
        );
        let _ = SendMessageW(
            hwnd,
            WM_LBUTTONUP,
            Some(WPARAM(0)),
            Some(pack(x_pausar, cy)),
        );

        // Clique em Parar.
        let x_parar = w - escalar_px(21, 96);
        let _ = SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(0)), Some(pack(x_parar, cy)));
        let _ = SendMessageW(
            hwnd,
            WM_LBUTTONDOWN,
            Some(WPARAM(1)),
            Some(pack(x_parar, cy)),
        );
        let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(pack(x_parar, cy)));

        // Apertar Parar e soltar no corpo ou fora da cápsula desiste: nenhum evento.
        for (x, y) in [(x_corpo, cy), (x_parar, -40)] {
            let _ = SendMessageW(
                hwnd,
                WM_LBUTTONDOWN,
                Some(WPARAM(1)),
                Some(pack(x_parar, cy)),
            );
            let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(pack(x, y)));
        }
    }

    capsula.esconder();

    foco.conferir();

    let completo = |a| {
        [
            Ponteiro::Apertou(a),
            Ponteiro::Soltou(a),
            Ponteiro::Clicou(a),
        ]
    };
    let desistiu = [Ponteiro::Apertou(Area::Stop), Ponteiro::Soltou(Area::Stop)];
    let mut esperado = Vec::new();
    for a in [Area::Bar, Area::Pause, Area::Stop] {
        esperado.extend(completo(a));
    }
    esperado.extend(desistiu);
    esperado.extend(desistiu);
    assert_eq!(*eventos.borrow(), esperado);
}
