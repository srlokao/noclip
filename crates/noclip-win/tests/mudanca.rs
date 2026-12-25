#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::cancelamento::{Cancelado, Cancelamento};
use noclip_core::contrato::Rect;
use noclip_core::quadro::{SettleConfig, settle};
use noclip_win::captura::Capturer;
use noclip_win::mudanca::{
    AvisoDeTela, CAPACIDADE_HISTORICO, EventoQuadro, FabricaMonitores, FonteMonitor, InfoMonitor,
    tela_ligada,
};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
    UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE,
    SetWindowLongPtrW, ShowWindow, TranslateMessage, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::PCWSTR;

// ---------------------------------------------------------------------------
// Fonte falsa para testar DXGI sem provocar monitor desligado / sessão bloqueada
// ---------------------------------------------------------------------------

struct FilaEventos {
    eventos: Mutex<VecDeque<EventoQuadro>>,
    cv: Condvar,
    aberturas: AtomicUsize,
    recusar_ate: AtomicUsize,
    atraso_abrir: Mutex<Duration>,
    atraso_proximo: Mutex<Duration>,
}

impl FilaEventos {
    fn nova() -> Arc<Self> {
        Arc::new(Self {
            eventos: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            aberturas: AtomicUsize::new(0),
            recusar_ate: AtomicUsize::new(0),
            atraso_abrir: Mutex::new(Duration::ZERO),
            atraso_proximo: Mutex::new(Duration::ZERO),
        })
    }

    fn empurrar(&self, ev: EventoQuadro) {
        self.eventos.lock().unwrap().push_back(ev);
        self.cv.notify_all();
    }
}

struct FonteFalsa {
    fila: Arc<FilaEventos>,
}

impl FonteMonitor for FonteFalsa {
    fn proximo(&mut self, timeout_ms: u32) -> EventoQuadro {
        let atraso = *self.fila.atraso_proximo.lock().unwrap();
        if !atraso.is_zero() {
            thread::sleep(atraso);
        }
        let guard = self.fila.eventos.lock().unwrap();
        if guard.front().is_some() {
            drop(guard);
            return self.fila.eventos.lock().unwrap().pop_front().unwrap();
        }
        let (mut g, _) = self
            .fila
            .cv
            .wait_timeout(guard, Duration::from_millis(timeout_ms as u64))
            .unwrap();
        g.pop_front().unwrap_or(EventoQuadro::Silencio)
    }
}

struct FabricaFalsa {
    info: InfoMonitor,
    fila: Arc<FilaEventos>,
}

impl FabricaMonitores for FabricaFalsa {
    type Fonte = FonteFalsa;

    fn listar(&self) -> Vec<InfoMonitor> {
        vec![self.info]
    }

    fn abrir(&self, _indice: usize) -> Option<(InfoMonitor, Self::Fonte)> {
        let atraso = *self.fila.atraso_abrir.lock().unwrap();
        if !atraso.is_zero() {
            thread::sleep(atraso);
        }
        let n = self.fila.aberturas.fetch_add(1, Ordering::SeqCst) + 1;
        if n <= self.fila.recusar_ate.load(Ordering::SeqCst) {
            return None;
        }
        Some((
            self.info,
            FonteFalsa {
                fila: Arc::clone(&self.fila),
            },
        ))
    }
}

fn esperar_pronto(aviso: &AvisoDeTela, regiao: Rect) -> noclip_win::mudanca::Marca {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(2) {
        let m = aviso.marca();
        if aviso.mudou(m, regiao, None) == Some(false) {
            return m;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("aviso não ficou pronto no prazo");
}

#[test]
fn fonte_falsa_silencio_regiao_ignorar_e_cursor() {
    let mon = Rect {
        left: 0,
        top: 0,
        right: 1600,
        bottom: 900,
    };
    let fila = FilaEventos::nova();
    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: mon,
                girado: false,
            },
            fila: Arc::clone(&fila),
        },
        Duration::from_millis(10),
        Duration::from_millis(40),
    );

    let regiao = Rect {
        left: 100,
        top: 100,
        right: 500,
        bottom: 500,
    };
    let capsula = Rect {
        left: 200,
        top: 200,
        right: 300,
        bottom: 260,
    };
    let m0 = esperar_pronto(&aviso, regiao);

    // Só cursor (lista vazia) não é mudança.
    fila.empurrar(EventoQuadro::Mudancas(vec![]));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(aviso.mudou(m0, regiao, Some(capsula)), Some(false));

    // Mudança fora da região -> Some(false)
    fila.empurrar(EventoQuadro::Mudancas(vec![Rect {
        left: 800,
        top: 600,
        right: 900,
        bottom: 700,
    }]));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(aviso.mudou(m0, regiao, Some(capsula)), Some(false));

    // Mudança inteiramente dentro da cápsula (`ignorar`) -> Some(false)
    fila.empurrar(EventoQuadro::Mudancas(vec![Rect {
        left: 210,
        top: 210,
        right: 290,
        bottom: 250,
    }]));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(aviso.mudou(m0, regiao, Some(capsula)), Some(false));

    // Mudança na região fora da cápsula -> Some(true)
    fila.empurrar(EventoQuadro::Mudancas(vec![Rect {
        left: 120,
        top: 120,
        right: 150,
        bottom: 150,
    }]));
    let t0 = Instant::now();
    while aviso.mudou(m0, regiao, Some(capsula)) != Some(true)
        && t0.elapsed() < Duration::from_secs(1)
    {
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(aviso.mudou(m0, regiao, Some(capsula)), Some(true));

    // Região fora do monitor vigiado -> None (nunca Some(false))
    let fora_mon = Rect {
        left: 1500,
        top: 0,
        right: 1700,
        bottom: 200,
    };
    assert_eq!(aviso.mudou(m0, fora_mon, None), None);
}

#[test]
fn fonte_falsa_acesso_perdido_recusa_e_backoff() {
    let mon = Rect {
        left: 0,
        top: 0,
        right: 1600,
        bottom: 900,
    };
    let fila = FilaEventos::nova();
    // Recusa as 2 primeiras aberturas (ex: NOT_CURRENTLY_AVAILABLE / UNSUPPORTED), abre na 3ª.
    fila.recusar_ate.store(2, Ordering::SeqCst);

    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: mon,
                girado: false,
            },
            fila: Arc::clone(&fila),
        },
        Duration::from_millis(15),
        Duration::from_millis(60),
    );
    let regiao = Rect {
        left: 0,
        top: 0,
        right: 400,
        bottom: 400,
    };
    // Enquanto recusado, responde None.
    assert_eq!(aviso.mudou(aviso.marca(), regiao, None), None);

    // Após backoff, abre e passa a responder Some(false).
    let marca_antes_perda = esperar_pronto(&aviso, regiao);
    assert!(fila.aberturas.load(Ordering::SeqCst) >= 3);

    // Simula DXGI_ERROR_ACCESS_LOST -> passa a responder None e recria.
    let aberturas_antes = fila.aberturas.load(Ordering::SeqCst);
    fila.empurrar(EventoQuadro::Perdido);
    let t0 = Instant::now();
    while fila.aberturas.load(Ordering::SeqCst) <= aberturas_antes
        && t0.elapsed() < Duration::from_secs(2)
    {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(fila.aberturas.load(Ordering::SeqCst) > aberturas_antes);

    // Marca tirada ANTES da perda continua respondendo None (nunca Some(false)).
    let marca_depois = esperar_pronto(&aviso, regiao);
    assert_eq!(aviso.mudou(marca_antes_perda, regiao, None), None);
    assert_eq!(aviso.mudou(marca_depois, regiao, None), Some(false));
}

#[test]
fn fonte_falsa_enxurrada_de_retangulos_descarta_historico_com_none() {
    let mon = Rect {
        left: 0,
        top: 0,
        right: 1600,
        bottom: 900,
    };
    let fila = FilaEventos::nova();
    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: mon,
                girado: false,
            },
            fila: Arc::clone(&fila),
        },
        Duration::from_millis(10),
        Duration::from_millis(40),
    );
    let regiao = Rect {
        left: 100,
        top: 100,
        right: 200,
        bottom: 200,
    };
    let marca_antiga = esperar_pronto(&aviso, regiao);

    // Envia mais retângulos fora da região do que a capacidade do histórico circular.
    let lote = vec![
        Rect {
            left: 1000,
            top: 700,
            right: 1010,
            bottom: 710,
        };
        CAPACIDADE_HISTORICO + 100
    ];
    fila.empurrar(EventoQuadro::Mudancas(lote));

    let t0 = Instant::now();
    while aviso.mudou(marca_antiga, regiao, None).is_some() && t0.elapsed() < Duration::from_secs(2)
    {
        thread::sleep(Duration::from_millis(5));
    }
    // Como o histórico antigo foi descartado, `marca_antiga` precisa retornar None, nunca Some(false).
    assert_eq!(aviso.mudou(marca_antiga, regiao, None), None);

    // Marca nova volta a responder Some(false).
    let marca_nova = aviso.marca();
    assert_eq!(aviso.mudou(marca_nova, regiao, None), Some(false));
}

#[test]
fn fonte_falsa_monitor_girado_conta_monitor_inteiro() {
    let mon = Rect {
        left: 0,
        top: 0,
        right: 900,
        bottom: 1600,
    };
    let fila = FilaEventos::nova();
    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: mon,
                girado: true,
            },
            fila: Arc::clone(&fila),
        },
        Duration::from_millis(10),
        Duration::from_millis(40),
    );
    let regiao = Rect {
        left: 0,
        top: 0,
        right: 100,
        bottom: 100,
    };
    let m0 = esperar_pronto(&aviso, regiao);

    // Pinta longe da região, mas monitor está girado -> conta o monitor inteiro.
    fila.empurrar(EventoQuadro::Mudancas(vec![Rect {
        left: 800,
        top: 1500,
        right: 850,
        bottom: 1550,
    }]));
    let t0 = Instant::now();
    while aviso.mudou(m0, regiao, None) != Some(true) && t0.elapsed() < Duration::from_secs(1) {
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(aviso.mudou(m0, regiao, None), Some(true));
}

#[test]
fn fonte_falsa_esperar_mudanca_cancela_na_hora_e_fonte_lenta_encerra() {
    let mon = Rect {
        left: 0,
        top: 0,
        right: 1600,
        bottom: 900,
    };
    let fila = FilaEventos::nova();
    *fila.atraso_proximo.lock().unwrap() = Duration::from_millis(15);
    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: mon,
                girado: false,
            },
            fila: Arc::clone(&fila),
        },
        Duration::from_millis(10),
        Duration::from_millis(40),
    );
    let regiao = Rect {
        left: 0,
        top: 0,
        right: 200,
        bottom: 200,
    };
    let m0 = esperar_pronto(&aviso, regiao);

    let cancelar = Cancelamento::novo();
    let cancelar_t = cancelar.clone();
    let disparador = thread::spawn(move || {
        thread::sleep(Duration::from_millis(30));
        cancelar_t.cancelar();
    });

    let t0 = Instant::now();
    let res = aviso.esperar_mudanca(m0, regiao, None, Duration::from_secs(5), &cancelar);
    let dt = t0.elapsed();
    let _ = disparador.join();
    assert_eq!(res, Err(Cancelado));
    assert!(
        dt < Duration::from_millis(250),
        "cancelamento demorou {dt:?}"
    );

    let t_drop = Instant::now();
    drop(aviso);
    assert!(
        t_drop.elapsed() < Duration::from_millis(150),
        "Drop demorou {:?}",
        t_drop.elapsed()
    );
}

// ---------------------------------------------------------------------------
// Provas reais com janela própria + DXGI Desktop Duplication
// ---------------------------------------------------------------------------

struct EstadoJanelaDxgi {
    cor_bloco: u32,
}

unsafe extern "system" fn wnd_proc_dxgi(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_PAINT: u32 = 0x000F;
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: lê ponteiro de estado guardado em `GWLP_USERDATA` desta janela própria.
        unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const EstadoJanelaDxgi;
            let cor = if ptr.is_null() {
                0x0020_2020
            } else {
                (*ptr).cor_bloco
            };
            let hdc = BeginPaint(hwnd, &mut ps);
            let bg = CreateSolidBrush(COLORREF(0x00F0_F0F0));
            let r_bg = RECT {
                left: 0,
                top: 0,
                right: 300,
                bottom: 200,
            };
            let _ = FillRect(hdc, &r_bg, bg);
            let _ = DeleteObject(bg.into());

            let blk = CreateSolidBrush(COLORREF(cor));
            let r_blk = RECT {
                left: 20,
                top: 20,
                right: 120,
                bottom: 120,
            };
            let _ = FillRect(hdc, &r_blk, blk);
            let _ = DeleteObject(blk.into());
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    // SAFETY: fallback padrão.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

struct JanelaDxgi {
    hwnd: HWND,
    estado: Box<EstadoJanelaDxgi>,
}

impl JanelaDxgi {
    fn criar(x: i32, y: i32) -> Self {
        let cls: Vec<u16> = "NoclipDxgiTesteWnd\0".encode_utf16().collect();
        let mut estado = Box::new(EstadoJanelaDxgi {
            cor_bloco: 0x0010_10E0,
        });
        // SAFETY: cria janela própria opaca sem foco.
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc_dxgi),
                hInstance: hinst,
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                300,
                200,
                None,
                None,
                Some(hinst),
                Some(null_mut::<c_void>()),
            )
            .unwrap();
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                (&mut *estado as *mut EstadoJanelaDxgi) as isize,
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, true);
            let _ = UpdateWindow(hwnd);
            pump(hwnd);
            Self { hwnd, estado }
        }
    }

    fn pintar(&mut self, cor: u32) {
        self.estado.cor_bloco = cor;
        let r_blk = RECT {
            left: 20,
            top: 20,
            right: 120,
            bottom: 120,
        };
        // SAFETY: invalida apenas a área do bloco na janela própria.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&r_blk), false);
            let _ = UpdateWindow(self.hwnd);
        }
        pump(self.hwnd);
    }
}

impl Drop for JanelaDxgi {
    fn drop(&mut self) {
        // SAFETY: limpa userdata e destrói a janela própria.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn pump(hwnd: HWND) {
    let mut msg = MSG::default();
    // SAFETY: drena mensagens pendentes da janela própria.
    unsafe {
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

static DXGI_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn dxgi_real_detecta_bloco_respeita_ignorar_e_settle_economiza_fotos() {
    let _guard = DXGI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut win = JanelaDxgi::criar(120, 120);
    thread::sleep(Duration::from_millis(120));
    pump(win.hwnd);

    let aviso = AvisoDeTela::iniciar();
    let regiao_bloco = Rect {
        left: 140,
        top: 140,
        right: 240,
        bottom: 240,
    };
    let regiao_fora = Rect {
        left: 280,
        top: 140,
        right: 400,
        bottom: 240,
    };
    let regiao_janela = Rect {
        left: 120,
        top: 120,
        right: 420,
        bottom: 320,
    };
    if !tela_ligada() {
        // Apagada, a janela muda sem o DXGI avisar: a resposta nunca pode ser "não mudou".
        eprintln!("monitor apagado: conferida só a resposta \"não sei\"");
        for tentativa in 0..20u32 {
            let m = aviso.marca();
            win.pintar(0x0020_8000u32.wrapping_add(tentativa * 0x0015_1020));
            thread::sleep(Duration::from_millis(30));
            // O monitor pode acender no meio do teste: aí "mudou" também está certo.
            assert_ne!(aviso.mudou(m, regiao_bloco, None), Some(false));
        }
        return;
    }
    let _ = esperar_pronto(&aviso, regiao_janela);
    thread::sleep(Duration::from_millis(60));

    // 1) Pinta bloco -> Some(true) na região do bloco, Some(false) fora (dentro da mesma janela parada),
    //    e Some(false) se o bloco estiver dentro de `ignorar`.
    let mut ok_ignorar_e_fora = false;
    for tentativa in 0..40u32 {
        let m = aviso.marca();
        let cancelar = Cancelamento::novo();
        win.pintar(0x0020_8000u32.wrapping_add(tentativa * 0x0015_1020));
        let res = aviso
            .esperar_mudanca(m, regiao_bloco, None, Duration::from_secs(1), &cancelar)
            .unwrap();
        assert_eq!(res, Some(true), "DXGI não acusou pintura do bloco");
        let ignorado = aviso.mudou(m, regiao_janela, Some(regiao_bloco)) == Some(false);
        let fora = aviso.mudou(m, regiao_fora, None) == Some(false);
        if ignorado && fora {
            ok_ignorar_e_fora = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if !ok_ignorar_e_fora {
        // Um vídeo atrás da janela conta como mudança nela. As fontes falsas provam a regra.
        eprintln!("tela em movimento: parte de `ignorar` não conferida");
    }

    // 2) settle com e sem o aviso sobre a janela parada: mesma decisão, menos fotos com aviso.
    //    Repete se a tela atrás da janela mexer durante a medição.
    let mut cap = Capturer::new();
    let cfg = SettleConfig {
        min_ms: 60,
        max_ms: 400,
        poll_ms: 45,
    };
    for _ in 0..4 {
        thread::sleep(Duration::from_millis(60));
        let prev = cap.grab(regiao_janela).unwrap();
        let t_sem = Instant::now();
        let mut fotos_sem = 0usize;
        let (_, mudou_sem) = settle::<_, _, _, _, fn() -> Option<bool>>(
            &prev,
            cfg,
            || {
                fotos_sem += 1;
                cap.grab(regiao_janela)
            },
            || t_sem.elapsed(),
            |d| {
                if !d.is_zero() {
                    thread::sleep(d);
                }
                true
            },
            None,
        )
        .unwrap();

        let marca_atual = Cell::new(aviso.marca());
        let prev2 = cap.grab(regiao_janela).unwrap();
        let t_com = Instant::now();
        let mut fotos_com = 0usize;
        let (_, mudou_com) = settle(
            &prev2,
            cfg,
            || {
                marca_atual.set(aviso.marca());
                fotos_com += 1;
                cap.grab(regiao_janela)
            },
            || t_com.elapsed(),
            |d| {
                if !d.is_zero() {
                    thread::sleep(d);
                }
                true
            },
            Some(|| aviso.mudou(marca_atual.get(), regiao_janela, None)),
        )
        .unwrap();
        assert_eq!(mudou_sem, mudou_com);
        assert!(fotos_com <= fotos_sem, "com={fotos_com} sem={fotos_sem}");
        if fotos_com < fotos_sem {
            break;
        }
    }
    drop(win);
    let td = Instant::now();
    drop(aviso);
    assert!(td.elapsed() < Duration::from_millis(150));
}

#[test]
fn cinquenta_ciclos_aviso_sem_vazar_identificadores_e_drop_rapido() {
    let _guard = DXGI_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Aquecimento para estabilizar pool D3D/DXGI do processo.
    for _ in 0..2 {
        let a = AvisoDeTela::iniciar();
        thread::sleep(Duration::from_millis(40));
        drop(a);
    }
    let mut h0 = 0u32;
    // SAFETY: consulta contagem de handles do próprio processo.
    unsafe {
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut h0);
    }
    let mut max_drop = Duration::ZERO;
    let canto = Rect {
        left: 100,
        top: 100,
        right: 200,
        bottom: 200,
    };
    for ciclo in 0..50 {
        let a = AvisoDeTela::iniciar();
        // Metade para no meio da abertura. Aí a parada espera o Windows, que às vezes leva 300 ms
        // para abrir o vídeo, então o prazo só vale para a outra metade.
        if ciclo % 2 == 0 || !tela_ligada() {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let _ = esperar_pronto(&a, canto);
        let t0 = Instant::now();
        drop(a);
        max_drop = max_drop.max(t0.elapsed());
    }
    let mut h1 = 0u32;
    // SAFETY: consulta contagem de handles do próprio processo.
    unsafe {
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut h1);
    }
    assert!(
        max_drop <= Duration::from_millis(150),
        "Drop excedeu 150 ms: max={max_drop:?}"
    );
    // Margem pequena para caches internos do driver D3D/DXGI.
    assert!(
        h1 <= h0 + 20,
        "vazamento de identificadores em 50 ciclos: antes={h0}, depois={h1}"
    );
}

#[test]
fn cancelamento_esperar_acorda_imediato() {
    let c = Cancelamento::novo();
    let flag = Arc::new(AtomicBool::new(false));
    let c2 = c.clone();
    let f2 = Arc::clone(&flag);
    let h = thread::spawn(move || {
        thread::sleep(Duration::from_millis(25));
        f2.store(true, Ordering::SeqCst);
        c2.cancelar();
    });
    let t0 = Instant::now();
    let ok = c.esperar(Duration::from_secs(5));
    let dt = t0.elapsed();
    let _ = h.join();
    assert!(!ok);
    assert!(flag.load(Ordering::SeqCst));
    assert!(dt < Duration::from_millis(200));
}

#[test]
fn cancelar_bem_na_hora_de_dormir_nunca_se_perde() {
    let regiao = Rect {
        left: 0,
        top: 0,
        right: 100,
        bottom: 100,
    };
    let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
        FabricaFalsa {
            info: InfoMonitor {
                rect: regiao,
                girado: false,
            },
            fila: FilaEventos::nova(),
        },
        Duration::from_millis(10),
        Duration::from_millis(20),
    );
    let marca = esperar_pronto(&aviso, regiao);
    for i in 0..4000u32 {
        let c = Cancelamento::novo();
        let c2 = c.clone();
        let largada = Arc::new(std::sync::Barrier::new(2));
        let largada2 = Arc::clone(&largada);
        let h = thread::spawn(move || {
            largada2.wait();
            for _ in 0..(i % 64) * 8 {
                std::hint::spin_loop();
            }
            c2.cancelar();
        });
        largada.wait();
        let t0 = Instant::now();
        if i % 2 == 0 {
            assert!(!c.esperar(Duration::from_secs(5)));
        } else {
            let r = aviso.esperar_mudanca(marca, regiao, None, Duration::from_secs(5), &c);
            assert_eq!(r, Err(Cancelado));
        }
        assert!(t0.elapsed() < Duration::from_secs(1), "rodada {i}");
        h.join().unwrap();
    }
}
