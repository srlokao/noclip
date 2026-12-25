//! Testes puros e com janela real dos realces na tela (`noclip_ui::realces`).
//! Nenhum mouse, teclado ou foco de verdade é usado; janelas ficam visíveis por no máximo 2 s.
#![allow(clippy::expect_used)]

mod apoio;

use apoio::VigiaFoco;

use std::{
    sync::{
        Arc, Barrier, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use noclip_ui::{
    janela::RetanguloPx,
    motor::MotorGrafico,
    realces::{
        ESTILO_EX_REALCE_BITS, FilaPedidos, LIMITE_INSTRUCAO_CHARS, LIMITE_ROTULO_CHARS,
        MonitorRect, OpcoesRealces, PedidoPuro, Realces, calcular_bounds_escopo,
        calcular_layout_alvo, calcular_layout_caixa, cortar_texto, unir_retangulos,
    },
};
use windows::{
    System::DispatcherQueueController,
    UI::Composition::Compositor,
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{
            Dwm::DwmFlush,
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap,
                CreateCompatibleDC, CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject,
                GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
            },
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            ProcessStatus::{
                K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
            },
            Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources},
            WinRT::{
                CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT,
                DispatcherQueueOptions,
            },
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWL_EXSTYLE,
            GetWindowLongPtrW, HWND_TOPMOST, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW,
            RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SetWindowPos, ShowWindow, UnregisterClassW, WNDCLASSW, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WindowFromPoint,
        },
    },
    core::w,
};

fn exclusivo() -> MutexGuard<'static, ()> {
    static UMA: Mutex<()> = Mutex::new(());
    UMA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega mensagens pendentes desta thread às janelas criadas pelo teste.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

fn faixa_dentro_monitor(r: RetanguloPx, m: MonitorRect) -> bool {
    r.x >= m.left
        && r.y >= m.top
        && r.x + r.largura <= m.right
        && r.y + r.altura <= m.bottom
        && r.largura > 0
        && r.altura > 0
}

// =========================================================================== Testes puros

#[test]
fn layout_caixa_acima_abaixo_quatro_bordas_negativo_e_escalas() {
    let mon = MonitorRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    // Centro da tela, 100%: seta vai acima.
    let l = calcular_layout_caixa((800, 400, 960, 450), Some((240, 44)), mon, 1.0);
    assert!(l.seta_acima);
    assert_eq!(l.seta_cx, 880);
    assert_eq!(l.seta_tip_y, 391);
    assert_eq!(l.seta_base_y, 360);
    let f = l.faixa.expect("faixa presente");
    assert!(faixa_dentro_monitor(f, mon));
    assert!(f.y + f.altura < l.seta_base_y);

    // Perto do topo (< 84 px): seta vira para baixo.
    let topo = calcular_layout_caixa((800, 30, 960, 70), Some((240, 44)), mon, 1.0);
    assert!(!topo.seta_acima);
    assert_eq!(topo.seta_tip_y, 79);
    assert_eq!(topo.seta_base_y, 110);
    let ft = topo.faixa.expect("faixa topo");
    assert!(faixa_dentro_monitor(ft, mon));
    assert!(ft.y > topo.seta_base_y);

    // Quatro bordas (esquerda, direita, topo, base): faixa sempre inteira dentro do monitor.
    for rect in [
        (5, 300, 60, 340),
        (1860, 300, 1915, 340),
        (900, 4, 1000, 34),
        (900, 1030, 1000, 1070),
    ] {
        for scale in [1.0, 1.5] {
            let lay = calcular_layout_caixa(
                rect,
                Some(((380.0 * scale) as i32, (64.0 * scale) as i32)),
                mon,
                scale,
            );
            let fx = lay.faixa.expect("faixa borda");
            assert!(
                faixa_dentro_monitor(fx, mon),
                "faixa {fx:?} saiu do monitor {mon:?} para rect={rect:?} scale={scale}"
            );
        }
    }

    // Monitor à esquerda com coordenadas negativas, 100% e 150%.
    let mon_neg = MonitorRect {
        left: -1920,
        top: -200,
        right: 0,
        bottom: 880,
    };
    for scale in [1.0, 1.5] {
        let lay_esq = calcular_layout_caixa(
            (-1910, 100, -1850, 140),
            Some(((300.0 * scale) as i32, (50.0 * scale) as i32)),
            mon_neg,
            scale,
        );
        assert!(faixa_dentro_monitor(
            lay_esq.faixa.expect("faixa neg esq"),
            mon_neg
        ));

        let lay_dir = calcular_layout_caixa(
            (-60, -180, -10, -150),
            Some(((300.0 * scale) as i32, (50.0 * scale) as i32)),
            mon_neg,
            scale,
        );
        assert!(!lay_dir.seta_acima);
        assert!(faixa_dentro_monitor(
            lay_dir.faixa.expect("faixa neg dir"),
            mon_neg
        ));
    }
}

#[test]
fn layout_alvo_e_casos_extremos_sem_panico_nem_janela_gigante() {
    let mon_neg = MonitorRect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    for scale in [1.0, 1.5] {
        for pt in [(-1910, 10), (-10, 1070), (-5000, -5000)] {
            let a = calcular_layout_alvo(pt, Some((220, 36)), mon_neg, scale);
            let r = a.rotulo.expect("rotulo");
            assert!(faixa_dentro_monitor(r, mon_neg));
            assert!(a.bounds.largura <= 8192 && a.bounds.altura <= 8192);
        }
    }

    // Retângulo vazio ou invertido.
    assert_eq!(calcular_bounds_escopo((100, 100, 100, 200), 1.0), None);
    assert_eq!(calcular_bounds_escopo((200, 100, 100, 200), 1.0), None);
    assert_eq!(calcular_bounds_escopo((100, 200, 200, 100), 1.0), None);

    let mon = MonitorRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let inv = calcular_layout_caixa((500, 500, 400, 450), None, mon, 1.5);
    assert!(inv.caixa.2 > inv.caixa.0);
    assert!(inv.caixa.3 > inv.caixa.1);
    assert!(inv.bounds.largura < 500 && inv.bounds.altura < 500);

    // Coordenadas gigantes nunca produzem janela gigante.
    let gigante = calcular_layout_caixa(
        (-1_000_000, -1_000_000, 1_000_000, 1_000_000),
        None,
        mon,
        1.0,
    );
    assert!(gigante.bounds.largura <= 8192 && gigante.bounds.altura <= 8192);
    let esc_gig =
        calcular_bounds_escopo((-500_000, -500_000, 500_000, 500_000), 1.0).expect("bounds");
    assert!(esc_gig.largura <= 8192 && esc_gig.altura <= 8192);
    let uni = unir_retangulos(Some(gigante.bounds), Some(esc_gig)).expect("uniao");
    assert!(uni.largura <= 8192 && uni.altura <= 8192);
}

#[test]
fn cortes_de_texto_sem_partir_utf8() {
    assert_eq!(cortar_texto("   ", LIMITE_INSTRUCAO_CHARS), "");
    let longo = "ação😀".repeat(40); // 200 chars, multi-byte
    let c140 = cortar_texto(&longo, LIMITE_INSTRUCAO_CHARS);
    assert_eq!(c140.chars().count(), LIMITE_INSTRUCAO_CHARS);
    let c56 = cortar_texto(&longo, LIMITE_ROTULO_CHARS);
    assert_eq!(c56.chars().count(), LIMITE_ROTULO_CHARS);
}

#[test]
fn fila_junta_mil_follows_em_um_aviso_preserva_ordem_e_clear_descarta_antes() {
    let mut fila = FilaPedidos::nova();
    let mut avisos = 0usize;
    for i in 0..1000 {
        if fila.enfileirar(PedidoPuro::Follow { x: i, y: i * 2 }) {
            avisos += 1;
        }
    }
    assert_eq!(avisos, 1);
    let drenados = fila.drenar_puros();
    assert_eq!(drenados, vec![PedidoPuro::Follow { x: 999, y: 1998 }]);

    // Ordem preservada para os demais pedidos.
    assert!(fila.enfileirar(PedidoPuro::ShowScope {
        rect: (10, 20, 300, 200),
        mostrar: true,
    }));
    assert!(!fila.enfileirar(PedidoPuro::ShowTarget {
        ponto: (50, 60),
        label: "Botão".into(),
    }));
    assert!(!fila.enfileirar(PedidoPuro::Ripple { x: 70, y: 80 }));
    let ordem = fila.drenar_puros();
    assert_eq!(ordem.len(), 3);
    assert!(matches!(ordem[0], PedidoPuro::ShowScope { .. }));
    assert!(matches!(ordem[1], PedidoPuro::ShowTarget { .. }));
    assert!(matches!(ordem[2], PedidoPuro::Ripple { .. }));

    // `clear` descarta tudo que veio antes.
    assert!(fila.enfileirar(PedidoPuro::ShowScope {
        rect: (0, 0, 100, 100),
        mostrar: false,
    }));
    assert!(!fila.enfileirar(PedidoPuro::Follow { x: 1, y: 2 }));
    assert!(!fila.enfileirar(PedidoPuro::Clear));
    assert!(!fila.enfileirar(PedidoPuro::Follow { x: 5, y: 6 }));
    assert_eq!(
        fila.drenar_puros(),
        vec![PedidoPuro::Clear, PedidoPuro::Follow { x: 5, y: 6 }]
    );

    // Aviso recusado pelo Windows: o pedido seguinte tem de avisar de novo.
    assert!(fila.enfileirar(PedidoPuro::Follow { x: 1, y: 1 }));
    assert!(!fila.enfileirar(PedidoPuro::Follow { x: 2, y: 2 }));
    fila.aviso_falhou();
    assert!(fila.enfileirar(PedidoPuro::Follow { x: 3, y: 3 }));
    assert_eq!(fila.drenar_puros(), vec![PedidoPuro::Follow { x: 3, y: 3 }]);

    // Após fechar, nada entra e nenhum aviso é gerado.
    fila.fechar();
    assert!(!fila.enfileirar(PedidoPuro::Follow { x: 1, y: 1 }));
    assert!(fila.drenar_puros().is_empty());
}

// =========================================================================== Testes com janela real

struct FundoOpaco {
    hwnd: HWND,
    instancia: HINSTANCE,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

extern "system" fn wndproc_fundo(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: procedimento padrão para a janela de fundo opaco do teste.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

impl FundoOpaco {
    fn criar(x: i32, y: i32, w: i32, h: i32) -> Self {
        let classe = w!("Noclip_Teste_Fundo_Realces");
        // SAFETY: obtém instância do processo atual.
        let instancia: HINSTANCE = unsafe { GetModuleHandleW(None) }
            .expect("GetModuleHandleW")
            .into();
        // SAFETY: pincel azul escuro sólido para fundo controlado de teste.
        let brush = unsafe { CreateSolidBrush(COLORREF(0x0028_140A)) };
        let wc = WNDCLASSW {
            hInstance: instancia,
            lpszClassName: classe,
            lpfnWndProc: Some(wndproc_fundo),
            hbrBackground: brush,
            ..Default::default()
        };
        // SAFETY: registra classe temporária de teste.
        unsafe { RegisterClassW(&wc) };
        // SAFETY: cria janela popup opaca sem ativação.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                classe,
                w!(""),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(instancia),
                None,
            )
        }
        .expect("criar fundo opaco");
        // SAFETY: mostra o fundo sem ativar.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        bombear();
        Self {
            hwnd,
            instancia,
            x,
            y,
            w,
            h,
        }
    }

    /// Captura em memória os pixels BGRA apenas da área do nosso fundo opaco.
    fn capturar_bgra(&self) -> Vec<u8> {
        let mut buf = vec![0u8; (self.w * self.h * 4) as usize];
        // SAFETY: BitBlt somente sobre o retângulo do nosso fundo opaco controlado.
        unsafe {
            let hdc_tela = GetDC(None);
            let hdc_mem = CreateCompatibleDC(Some(hdc_tela));
            let hbmp = CreateCompatibleBitmap(hdc_tela, self.w, self.h);
            let antigo = SelectObject(hdc_mem, hbmp.into());
            let _ = BitBlt(
                hdc_mem,
                0,
                0,
                self.w,
                self.h,
                Some(hdc_tela),
                self.x,
                self.y,
                SRCCOPY,
            );
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: self.w,
                    biHeight: -self.h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            GetDIBits(
                hdc_mem,
                hbmp,
                0,
                self.h as u32,
                Some(buf.as_mut_ptr() as *mut _),
                &mut bi,
                DIB_RGB_COLORS,
            );
            SelectObject(hdc_mem, antigo);
            let _ = DeleteObject(hbmp.into());
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(None, hdc_tela);
        }
        buf
    }
}

impl Drop for FundoOpaco {
    fn drop(&mut self) {
        // SAFETY: destrói e desregistra a janela temporária do teste.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = UnregisterClassW(w!("Noclip_Teste_Fundo_Realces"), Some(self.instancia));
        }
    }
}

fn contar_pixels_accent(bgra: &[u8]) -> usize {
    // ACCENT = #ff1fd8 -> R=255, G=31, B=216. Tolerância para composição/antialiasing.
    bgra.as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[2] > 180 && px[0] > 150 && u16::from(px[1]) + 90 < u16::from(px[0]))
        .count()
}

#[test]
fn estilos_clickthrough_foco_e_exclusao_de_captura() {
    let _uma = exclusivo();
    let foco = VigiaFoco::nova();

    let fundo = FundoOpaco::criar(140, 140, 320, 260);
    let realces = Realces::criar(OpcoesRealces {
        excluir_captura: true,
        movimento_reduzido: Some(true),
        escala_forcada: Some(1.0),
    })
    .expect("criar Realces");

    // Estilos estendidos nas duas janelas.
    for hwnd in [realces.hwnd_halo(), realces.hwnd_destaques()] {
        // SAFETY: lê GWL_EXSTYLE de janela pertencente a esta thread.
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        assert_eq!(
            ex & ESTILO_EX_REALCE_BITS,
            ESTILO_EX_REALCE_BITS,
            "estilos estendidos incompletos: 0x{ex:08x}"
        );
    }
    assert!(realces.excluded_from_capture());

    let ctrl = realces.controle();
    ctrl.show_highlight_box((220, 240, 360, 300), "Clique aqui");
    ctrl.follow(190, 190);
    bombear();
    // SAFETY: aguarda composição do DWM.
    unsafe {
        let _ = DwmFlush();
    }
    thread::sleep(Duration::from_millis(40));

    // WindowFromPoint no centro da caixa e do halo NÃO devolve nossas janelas de realce.
    // SAFETY: consulta janela sob coordenadas inventadas sem mover cursor.
    let sob_caixa = unsafe { WindowFromPoint(POINT { x: 290, y: 270 }) };
    // SAFETY: consulta janela sob o halo sem mover cursor.
    let sob_halo = unsafe { WindowFromPoint(POINT { x: 190, y: 190 }) };
    assert_ne!(sob_caixa, realces.hwnd_destaques());
    assert_ne!(sob_caixa, realces.hwnd_halo());
    assert_ne!(sob_halo, realces.hwnd_halo());
    assert_ne!(sob_halo, realces.hwnd_destaques());

    // Foco não mudou.
    foco.conferir();

    // Com exclusão ligada, captura comum não enxerga os realces sobre o nosso fundo.
    let cap_excluido = fundo.capturar_bgra();
    assert_eq!(
        contar_pixels_accent(&cap_excluido),
        0,
        "realces apareceram na captura mesmo com WDA_EXCLUDEFROMCAPTURE ligado"
    );

    // Desliga exclusão sem recriar as janelas: agora captura enxerga a caixa ACCENT.
    assert!(!realces.definir_excluir_captura(false));
    assert!(!realces.excluded_from_capture());
    // SAFETY: aguarda DWM refletir mudança de afinidade.
    unsafe {
        let _ = DwmFlush();
    }
    thread::sleep(Duration::from_millis(60));
    let cap_visivel = fundo.capturar_bgra();
    assert!(
        contar_pixels_accent(&cap_visivel) > 50,
        "realces não apareceram na captura após desligar WDA_EXCLUDEFROMCAPTURE"
    );

    // Liga exclusão de volta sem recriar.
    assert!(realces.definir_excluir_captura(true));
    assert!(realces.excluded_from_capture());
    ctrl.clear();
    bombear();
}

#[test]
fn hide_for_capture_sem_exclusao_some_antes_de_voltar() {
    let _uma = exclusivo();
    let realces = Realces::criar(OpcoesRealces {
        excluir_captura: false,
        movimento_reduzido: Some(true),
        escala_forcada: Some(1.0),
    })
    .expect("criar Realces");
    assert!(!realces.excluded_from_capture());

    let ctrl = realces.controle();
    ctrl.show_scope((200, 200, 400, 320), "mostrar");
    ctrl.follow(250, 250);
    bombear();
    // SAFETY: consulta visibilidade das janelas desta thread.
    unsafe {
        assert!(IsWindowVisible(realces.hwnd_destaques()).as_bool());
        assert!(IsWindowVisible(realces.hwnd_halo()).as_bool());
    }

    // Outra thread chama hide_for_capture enquanto a UI bombeia: ao retornar, já sumiu.
    let rodando = Arc::new(AtomicBool::new(true));
    let rodando_w = Arc::clone(&rodando);
    let ctrl_w = ctrl.clone();
    let hwnd_d = realces.hwnd_destaques().0 as usize;
    let hwnd_h = realces.hwnd_halo().0 as usize;

    let handle = thread::spawn(move || {
        ctrl_w.hide_for_capture();
        // SAFETY: IsWindowVisible é seguro para consulta de estado de janela viva.
        let vis_d = unsafe { IsWindowVisible(HWND(hwnd_d as *mut _)).as_bool() };
        // SAFETY: IsWindowVisible é seguro para consulta de estado de janela viva.
        let vis_h = unsafe { IsWindowVisible(HWND(hwnd_h as *mut _)).as_bool() };
        assert!(!vis_d, "destaques ainda visíveis após hide_for_capture");
        assert!(!vis_h, "halo ainda visível após hide_for_capture");

        ctrl_w.restore_after_capture();
        // SAFETY: consulta restauração.
        let rest_d = unsafe { IsWindowVisible(HWND(hwnd_d as *mut _)).as_bool() };
        // SAFETY: consulta restauração.
        let rest_h = unsafe { IsWindowVisible(HWND(hwnd_h as *mut _)).as_bool() };
        assert!(rest_d, "destaques não voltaram após restore_after_capture");
        assert!(rest_h, "halo não voltou após restore_after_capture");
        rodando_w.store(false, Ordering::Release);
    });

    let limite = Instant::now() + Duration::from_secs(2);
    while rodando.load(Ordering::Acquire) && Instant::now() < limite {
        bombear();
        thread::sleep(Duration::from_millis(2));
    }
    handle.join().expect("thread hide_for_capture");
    ctrl.clear();
    bombear();
}

#[test]
fn ligar_a_exclusao_com_tudo_escondido_traz_os_realces_de_volta() {
    let _uma = exclusivo();
    let realces = Realces::criar(OpcoesRealces {
        excluir_captura: false,
        movimento_reduzido: Some(true),
        escala_forcada: Some(1.0),
    })
    .expect("criar Realces");
    let visiveis = || {
        [realces.hwnd_destaques(), realces.hwnd_halo()].map(|h| {
            // SAFETY: consulta visibilidade de janelas desta thread.
            unsafe { IsWindowVisible(h).as_bool() }
        })
    };
    let ctrl = realces.controle();
    ctrl.show_scope((200, 200, 400, 320), "fazer");
    ctrl.follow(250, 250);
    bombear();
    assert_eq!(visiveis(), [true, true]);

    // Na própria thread da interface a espera vira execução imediata.
    ctrl.hide_for_capture();
    assert_eq!(visiveis(), [false, false]);
    assert!(realces.definir_excluir_captura(true));
    // Com a exclusão ligada esta chamada não faz nada; quem restaura é a troca acima.
    ctrl.restore_after_capture();
    assert_eq!(visiveis(), [true, true]);
    ctrl.clear();
    bombear();
    assert_eq!(visiveis(), [false, false]);
}

#[test]
fn coordenadas_no_limite_do_inteiro_nao_derrubam_a_interface() {
    let _uma = exclusivo();
    let realces = Realces::criar(OpcoesRealces::default()).expect("criar Realces");
    let ctrl = realces.controle();
    let (a, b) = (i32::MIN, i32::MAX);
    for rect in [(a, a, b, b), (b, b, a, a), (b, b, b, b), (a, a, a, a)] {
        ctrl.show_scope(rect, "mostrar");
        ctrl.show_highlight_box(rect, "Instrução");
        ctrl.show_target((rect.0, rect.1), "Alvo", "mostrar");
        ctrl.follow(rect.0, rect.1);
        ctrl.ripple(rect.2, rect.3);
        // Sem esperar: só interessa que as contas não estourem.
        bombear();
        ctrl.clear();
        bombear();
    }
}

#[test]
fn chamadas_de_outra_thread_com_interface_parada_voltam_em_menos_de_5ms() {
    let _uma = exclusivo();
    let realces = Realces::criar(OpcoesRealces {
        excluir_captura: true,
        movimento_reduzido: Some(true),
        escala_forcada: Some(1.0),
    })
    .expect("criar Realces");
    let ctrl = realces.controle();

    let barreira = Arc::new(Barrier::new(2));
    let barreira_w = Arc::clone(&barreira);
    let parada = Arc::new(AtomicBool::new(false));
    let parada_w = Arc::clone(&parada);

    let handle = thread::spawn(move || {
        barreira_w.wait();
        let t0 = Instant::now();
        ctrl.show_scope((100, 100, 400, 300), "mostrar");
        ctrl.show_target((200, 200), "Alvo", "fazer");
        ctrl.show_highlight_box((120, 140, 280, 190), "Instrução");
        for i in 0..100 {
            ctrl.follow(100 + i, 150 + i);
        }
        ctrl.ripple(200, 250);
        ctrl.hide_cursor();
        ctrl.hide_for_capture(); // excluído da captura: volta na hora
        ctrl.restore_after_capture();
        ctrl.clear();
        let dur = t0.elapsed();
        // Garante que a interface ainda estava parada ao final da medição.
        assert!(
            parada_w.load(Ordering::Acquire),
            "a interface já tinha voltado a rodar antes do fim da medição"
        );
        assert!(
            dur < Duration::from_millis(5),
            "chamadas levaram {dur:?} (limite 5 ms)"
        );
    });

    parada.store(true, Ordering::Release);
    barreira.wait();
    thread::sleep(Duration::from_millis(300));
    parada.store(false, Ordering::Release);

    handle.join().expect("thread trabalhadora");
    bombear();
}

#[test]
fn destruir_enquanto_outra_thread_chama_sem_parar() {
    let _uma = exclusivo();
    let realces = Realces::criar(OpcoesRealces {
        excluir_captura: false,
        movimento_reduzido: Some(true),
        escala_forcada: Some(1.0),
    })
    .expect("criar Realces");
    let ctrl = realces.controle();
    let parar = Arc::new(AtomicBool::new(false));
    let parar_w = Arc::clone(&parar);

    let handle = thread::spawn(move || {
        let mut i = 0i32;
        while !parar_w.load(Ordering::Acquire) {
            ctrl.follow(-2000 + (i % 50), -2000);
            if i % 10 == 0 {
                ctrl.ripple(-2000, -2000);
                ctrl.show_scope((-2200, -2200, -1900, -1900), "fazer");
            }
            if i % 25 == 0 {
                ctrl.clear();
            }
            i = i.wrapping_add(1);
            thread::sleep(Duration::from_millis(1));
        }
        // Depois da destruição, nenhuma chamada pode travar ou entrar em pânico.
        let t0 = Instant::now();
        ctrl.follow(100, 100);
        ctrl.ripple(100, 100);
        ctrl.show_target((100, 100), "x", "fazer");
        ctrl.hide_for_capture();
        ctrl.restore_after_capture();
        ctrl.clear();
        assert!(t0.elapsed() < Duration::from_millis(20));
    });

    for _ in 0..10 {
        bombear();
        thread::sleep(Duration::from_millis(5));
    }
    drop(realces);
    parar.store(true, Ordering::Release);
    handle.join().expect("thread concorrente");
}

#[test]
fn criar_com_motor_compartilhado_e_500_ciclos_sem_vazamento() {
    let _uma = exclusivo();
    let opcoes = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_STA,
    };
    // SAFETY: cria dispatcher STA na thread do teste.
    let _disp: DispatcherQueueController =
        unsafe { CreateDispatcherQueueController(opcoes) }.expect("dispatcher");
    let compositor = Compositor::new().expect("compositor");
    let gfx = MotorGrafico::criar(&compositor).expect("motor");

    let realces = Realces::criar_com_motor(
        &compositor,
        &gfx,
        OpcoesRealces {
            excluir_captura: true,
            movimento_reduzido: Some(true),
            escala_forcada: Some(1.0),
        },
    )
    .expect("Realces com motor compartilhado");
    let ctrl = realces.controle();

    // Aquecimento antes da linha de base.
    for _ in 0..10 {
        ctrl.show_highlight_box((-2400, -2200, -2200, -2140), "Clique no botão");
        ctrl.show_target((-2100, -2100), "Alvo", "mostrar");
        ctrl.follow(-2050, -2050);
        bombear();
        ctrl.clear();
        bombear();
    }

    let ler_recursos = || -> (u32, u32, usize) {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        // SAFETY: consulta GDI, USER e PrivateUsage do processo atual.
        unsafe {
            let p = GetCurrentProcess();
            let gdi = GetGuiResources(p, GR_GDIOBJECTS);
            let user = GetGuiResources(p, GR_USEROBJECTS);
            let _ = K32GetProcessMemoryInfo(
                p,
                &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
                size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            );
            (gdi, user, pmc.PrivateUsage)
        }
    };

    let (gdi0, user0, priv0) = ler_recursos();
    for i in 0..500 {
        ctrl.show_scope(
            (-2500, -2300, -2000, -2000),
            if i % 2 == 0 { "fazer" } else { "mostrar" },
        );
        ctrl.show_highlight_box((-2400, -2200, -2200, -2140), "Clique aqui");
        ctrl.show_target((-2100, -2100), "Alvo", "mostrar");
        ctrl.follow(-2050 + (i % 10), -2050);
        bombear();
        ctrl.clear();
        bombear();
    }
    let (gdi1, user1, priv1) = ler_recursos();

    assert!(
        gdi1 <= gdi0 + 4,
        "vazamento de objetos GDI: antes={gdi0} depois={gdi1}"
    );
    assert!(
        user1 <= user0 + 4,
        "vazamento de objetos USER: antes={user0} depois={user1}"
    );
    let delta_mb = priv1.saturating_sub(priv0) as f64 / (1024.0 * 1024.0);
    assert!(
        delta_mb < 32.0,
        "crescimento excessivo de memória privada após 500 ciclos: {delta_mb:.2} MB"
    );
}
