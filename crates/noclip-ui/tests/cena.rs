//! A cápsula numa janela de verdade: ponteiro, âncora, redesenho e vazamento.
//! As mensagens vão só para o HWND próprio; nada de mouse, teclado ou foco de verdade.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Mutex, MutexGuard, PoisonError},
};

use noclip_core::{
    capsula::{AgenteVisto, Area, Machine},
    contrato::{DoneKind, Icon, Phase, View},
};
use noclip_ui::janela::{Capsula, OpcoesCapsula, Ponteiro};
use windows::Win32::{
    Foundation::{LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
    System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources},
    },
    UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
        WM_MOUSEMOVE, WM_RBUTTONUP,
    },
};

/// As classes de janela são do processo: uma cápsula por vez.
fn exclusivo() -> MutexGuard<'static, ()> {
    static UMA: Mutex<()> = Mutex::new(());
    UMA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega as mensagens pendentes desta thread às próprias janelas.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

#[allow(clippy::expect_used)] // Só o teste chama.
fn postar(capsula: &Capsula, msg: u32, x: i32, y: i32) {
    let lparam = LPARAM(((y & 0xFFFF) << 16 | (x & 0xFFFF)) as isize);
    // SAFETY: posta para a janela de entrada criada por este teste.
    unsafe { PostMessageW(Some(capsula.hwnd_entrada()), msg, WPARAM(0), lparam) }
        .expect("PostMessageW");
    bombear();
}

fn parada() -> Machine {
    let mut m = OpcoesCapsula::default().maquina;
    m.reduced = true;
    m
}

/// Cápsula escondida, a 96 dpi, que responde ao ponteiro como o programa e anota os eventos.
struct Bancada {
    capsula: Capsula,
    eventos: Rc<RefCell<Vec<Ponteiro>>>,
}

impl Bancada {
    #[allow(clippy::expect_used)] // Só o teste chama.
    fn nova(maquina: Machine, ancora: (i32, i32)) -> Self {
        let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
            dpi_forcado: Some(96),
            posicao_inicial: Some(ancora),
            maquina: maquina.clone(),
            ..OpcoesCapsula::default()
        })
        .expect("cápsula de teste");
        let eventos = Rc::new(RefCell::new(Vec::new()));
        let anotados = Rc::clone(&eventos);
        let mut m = maquina;
        capsula.ao_ponteiro(move |estado, p| {
            match p {
                Ponteiro::Sobre(a) => m.hover = a,
                Ponteiro::Apertou(a) => m.press = Some(a),
                Ponteiro::Soltou(_) => m.press = None,
                Ponteiro::Clicou(Area::More) => m.show(View::Menu),
                _ => {}
            }
            // O `WM_MOUSELEAVE` chega sozinho porque o ponteiro de verdade está em outro lugar.
            if !matches!(p, Ponteiro::Sobre(_)) {
                anotados.borrow_mut().push(p);
            }
            estado.atualizar(&m);
        });
        Self { capsula, eventos }
    }

    fn tomar(&self) -> Vec<Ponteiro> {
        self.eventos.take()
    }
}

#[test]
fn regras_do_ponteiro() {
    let _uma = exclusivo();
    let mut m = parada();
    m.audio = true;
    m.open_entry();
    let b = Bancada::nova(m, (700, 0));
    let c = &b.capsula;
    let largura = c.geometria().entrada.largura;
    assert_eq!(largura, 500);
    let cy = 29;
    let corpo = 10;
    let mais = largura - 109;
    let microfone = largura - 69;

    // Clique no corpo.
    postar(c, WM_LBUTTONDOWN, corpo, cy);
    postar(c, WM_LBUTTONUP, corpo, cy);
    assert_eq!(
        b.tomar(),
        [
            Ponteiro::Apertou(Area::Bar),
            Ponteiro::Soltou(Area::Bar),
            Ponteiro::Clicou(Area::Bar),
        ]
    );

    // Soltar fora de onde apertou não é clique.
    postar(c, WM_LBUTTONDOWN, mais, cy);
    postar(c, WM_LBUTTONUP, corpo, cy);
    assert_eq!(
        b.tomar(),
        [Ponteiro::Apertou(Area::More), Ponteiro::Soltou(Area::More)]
    );

    // Arrastar leva a ilha para o lado, sem tirar do topo, e não é clique; menos de 5 px não
    // arrasta.
    let antes = c.geometria().entrada;
    postar(c, WM_LBUTTONDOWN, corpo, cy);
    postar(c, WM_MOUSEMOVE, corpo + 2, cy + 2);
    assert_eq!(c.geometria().entrada, antes);
    postar(c, WM_MOUSEMOVE, corpo + 40, cy + 30);
    postar(c, WM_LBUTTONUP, corpo, cy);
    let depois = c.geometria().entrada;
    assert_eq!((depois.x - antes.x, depois.y - antes.y), (40, 0));
    assert_eq!(
        b.tomar(),
        [Ponteiro::Apertou(Area::Bar), Ponteiro::Soltou(Area::Bar)]
    );

    // O microfone só aperta e solta, mesmo soltando em cima.
    postar(c, WM_LBUTTONDOWN, microfone, cy);
    postar(c, WM_LBUTTONUP, microfone, cy);
    assert_eq!(
        b.tomar(),
        [Ponteiro::Apertou(Area::Mic), Ponteiro::Soltou(Area::Mic)]
    );

    // Botão direito sem o menu vira evento.
    postar(c, WM_RBUTTONUP, corpo, cy);
    assert_eq!(b.tomar(), [Ponteiro::BotaoDireito]);

    // `atualizar` de dentro do evento: o clique no "…" abre o menu e a janela cresce.
    postar(c, WM_LBUTTONDOWN, mais, cy);
    postar(c, WM_LBUTTONUP, mais, cy);
    assert_eq!(
        b.tomar(),
        [
            Ponteiro::Apertou(Area::More),
            Ponteiro::Soltou(Area::More),
            Ponteiro::Clicou(Area::More),
        ]
    );
    assert!(c.geometria().entrada.altura > 200);
}

#[test]
fn captura_perdida_ainda_solta() {
    let _uma = exclusivo();
    let mut m = parada();
    m.audio = true;
    m.open_entry();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        posicao_inicial: Some((700, 0)),
        maquina: m,
        ..OpcoesCapsula::default()
    })
    .expect("cápsula de teste");
    let eventos = Rc::new(RefCell::new(Vec::new()));
    let anotados = Rc::clone(&eventos);
    capsula.ao_ponteiro(move |_, p| {
        if matches!(p, Ponteiro::Sobre(_)) {
            return;
        }
        anotados.borrow_mut().push(p);
        if p == Ponteiro::Apertou(Area::Mic) {
            // Perder a captura de dentro do evento entra na fila, sem reentrar na chamada.
            // SAFETY: solta a captura desta thread.
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() }
                .expect("ReleaseCapture");
        }
    });
    postar(&capsula, WM_LBUTTONDOWN, 500 - 69, 29);
    postar(&capsula, WM_LBUTTONUP, 500 - 69, 29);
    assert_eq!(
        *eventos.borrow(),
        [Ponteiro::Apertou(Area::Mic), Ponteiro::Soltou(Area::Mic)]
    );
}

fn area_util() -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: consulta o monitor principal; `cbSize` está preenchido.
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        assert!(GetMonitorInfoW(monitor, &mut info).as_bool());
    }
    info.rcWork
}

#[test]
fn a_ilha_cresce_do_topo_sem_sair_do_meio() {
    let _uma = exclusivo();
    let area = area_util();
    let meio = (area.left + area.right) / 2;
    let mut m = parada();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        // Uma altura guardada de quando a cápsula andava pela tela não vale mais.
        posicao_inicial: Some((meio, area.bottom - 60)),
        maquina: m.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("cápsula de teste");
    let conferir = |altura_minima: i32| {
        let g = capsula.geometria();
        assert_eq!(g.entrada.y, area.top);
        assert_eq!(g.entrada.x + g.entrada.largura / 2, meio);
        assert_eq!(g.desenho.y, area.top);
        assert_eq!(g.desenho.x + g.desenho.largura / 2, meio);
        assert!(g.entrada.altura >= altura_minima);
        g.entrada
    };
    let parada = conferir(28);

    m.confirm(
        "Posso enviar este e-mail para a equipe?",
        "Assunto: relatório da semana, com dois anexos e cinco destinatários na lista.",
        "Enviar",
        Icon::Enviar,
    );
    capsula.atualizar(&m);
    conferir(120);

    m.idle();
    capsula.atualizar(&m);
    assert_eq!(conferir(28), parada);
}

/// Todas as vistas, na ordem em que a `Machine` chega nelas.
fn vista(m: &mut Machine, i: usize) -> View {
    m.busy = false;
    m.agente = None;
    match i {
        0 => {
            m.connected = false;
            m.idle();
        }
        1 => {
            m.connected = true;
            m.idle();
        }
        2 => m.open_entry(),
        3 => m.show(View::Menu),
        4 => m.working("Abrindo o YouTube", Some(Icon::Globo), Phase::Agindo),
        5 => {
            m.listen();
            m.push_level(0.6);
        }
        6 => m.confirm(
            "Posso enviar o e-mail?",
            "Para a equipe.",
            "Enviar",
            Icon::Enviar,
        ),
        7 => m.handoff("Faça o login."),
        8 => m.finish(DoneKind::Done, "Pronto."),
        9 => m.finish(DoneKind::Error, "Não consegui abrir o site."),
        10 => m.finish(DoneKind::Ask, "Qual arquivo?"),
        11 => m.show(View::Dados),
        12 => m.show(View::Escolher),
        _ => {
            m.agente = Some(AgenteVisto {
                texto: "Claude: Lendo os arquivos".into(),
                icone: Icon::Teclado,
            });
            m.idle();
        }
    }
    m.view
}

#[test]
fn atualizar_repetido_nao_redesenha() {
    let _uma = exclusivo();
    let mut m = parada();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        maquina: m.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("cápsula de teste");
    let mut vistas = Vec::new();
    for i in 0..View::TODOS.len() {
        vistas.push(vista(&mut m, i));
        let antes = capsula.desenhos();
        capsula.atualizar(&m);
        assert!(capsula.desenhos() > antes, "{:?} não desenhou", m.view);
        let desenhado = capsula.desenhos();
        capsula.atualizar(&m);
        capsula.atualizar(&m.clone());
        assert_eq!(capsula.desenhos(), desenhado, "{:?} redesenhou", m.view);
    }
    assert_eq!(
        vistas,
        [
            View::Desconectado,
            View::Parado,
            View::Entrada,
            View::Menu,
            View::Trabalhando,
            View::Ouvindo,
            View::Confirmar,
            View::Assumir,
            View::Pronto,
            View::Erro,
            View::Pergunta,
            View::Dados,
            View::Escolher,
            View::Agente,
        ]
    );
}

fn recursos() -> (isize, i64) {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: consulta memória e objetos GDI do próprio processo.
    unsafe {
        let processo = GetCurrentProcess();
        assert!(
            K32GetProcessMemoryInfo(
                processo,
                &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            )
            .as_bool()
        );
        (
            pmc.PrivateUsage as isize,
            i64::from(GetGuiResources(processo, GR_GDIOBJECTS)),
        )
    }
}

#[test]
fn duzentas_passagens_pelas_vistas_nao_vazam() {
    let _uma = exclusivo();
    let mut m = parada();
    m.reduced = false;
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        maquina: m.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("cápsula de teste");
    // O compositor devolve superfícies em lotes e a memória oscila; um vazamento sobe o piso.
    let mut passar = |voltas: usize| {
        let mut piso = (isize::MAX, i64::MAX);
        for _ in 0..voltas {
            for i in 0..View::TODOS.len() {
                vista(&mut m, i);
                capsula.atualizar(&m);
            }
            bombear();
            let (memoria, gdi) = recursos();
            piso = (piso.0.min(memoria), piso.1.min(gdi));
        }
        piso
    };
    passar(40);
    let (memoria_meio, gdi_meio) = passar(80);
    let (memoria_fim, gdi_fim) = passar(80);
    println!("memória privada: {memoria_meio} -> {memoria_fim}; GDI: {gdi_meio} -> {gdi_fim}");
    assert!(gdi_fim - gdi_meio <= 2, "GDI: {gdi_meio} -> {gdi_fim}");
    assert!(
        memoria_fim - memoria_meio < 16 * 1024 * 1024,
        "memória privada: {memoria_meio} -> {memoria_fim}"
    );
}
