#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::c_void;
use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use noclip_core::contrato::Rect;
use noclip_win::captura::Capturer;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
    UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, LWA_ALPHA, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetLayeredWindowAttributes, ShowWindow,
    TranslateMessage, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::PCWSTR;

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    const WM_PAINT: u32 = 0x000F;
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        // SAFETY: `hwnd` é válido durante `WM_PAINT`.
        unsafe {
            let hdc = BeginPaint(hwnd, &mut ps);
            // Metade esquerda: azul vivo RGB(20, 90, 220), metade direita: verde RGB(30, 200, 80).
            let b_left = CreateSolidBrush(COLORREF(0x00DC_5A14));
            let b_right = CreateSolidBrush(COLORREF(0x0050_C81E));
            let r_left = RECT {
                left: 0,
                top: 0,
                right: 80,
                bottom: 120,
            };
            let r_right = RECT {
                left: 80,
                top: 0,
                right: 160,
                bottom: 120,
            };
            let _ = FillRect(hdc, &r_left, b_left);
            let _ = FillRect(hdc, &r_right, b_right);
            let _ = DeleteObject(b_left.into());
            let _ = DeleteObject(b_right.into());
            let _ = EndPaint(hwnd, &ps);
        }
        return LRESULT(0);
    }
    // SAFETY: fallback padrão do Win32.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

struct JanelaTeste {
    hwnd: HWND,
}

impl JanelaTeste {
    fn criar(x: i32, y: i32, w: i32, h: i32, layered: bool) -> Self {
        let cls: Vec<u16> = "NoclipCapturaTesteWnd\0".encode_utf16().collect();
        // SAFETY: cria uma janela própria sem foco para teste visual isolado.
        unsafe {
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst,
                lpszClassName: PCWSTR(cls.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
            let mut ex = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
            if layered {
                ex |= WS_EX_LAYERED;
            }
            let hwnd = CreateWindowExW(
                ex,
                PCWSTR(cls.as_ptr()),
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                w,
                h,
                None,
                None,
                Some(hinst),
                Some(null_mut::<c_void>()),
            )
            .unwrap();
            if layered {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA).unwrap();
            }
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(hwnd), None, true);
            let _ = UpdateWindow(hwnd);
            pump_messages(hwnd);
            Self { hwnd }
        }
    }
}

impl Drop for JanelaTeste {
    fn drop(&mut self) {
        // SAFETY: destrói a janela criada por este teste.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn pump_messages(hwnd: HWND) {
    let mut msg = MSG::default();
    // SAFETY: consome mensagens pendentes da janela de teste.
    unsafe {
        while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn contadores() -> (u32, u32, usize) {
    // SAFETY: consulta contadores do próprio processo.
    unsafe {
        let proc = GetCurrentProcess();
        let gdi = GetGuiResources(proc, GR_GDIOBJECTS);
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(proc, &mut handles);
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let _ = K32GetProcessMemoryInfo(
            proc,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        (gdi, handles, pmc.PrivateUsage)
    }
}

#[test]
fn retangulo_invalido_e_estouro_retornam_erro() {
    let mut cap = Capturer::new();
    for bad in [
        Rect {
            left: 10,
            top: 10,
            right: 10,
            bottom: 20,
        },
        Rect {
            left: 20,
            top: 10,
            right: 10,
            bottom: 20,
        },
        Rect {
            left: 10,
            top: 20,
            right: 20,
            bottom: 10,
        },
        Rect {
            left: i32::MIN,
            top: 0,
            right: i32::MAX,
            bottom: 10,
        },
        Rect {
            left: 0,
            top: 0,
            right: 20_000,
            bottom: 20_000,
        },
    ] {
        assert!(cap.grab(bad).is_err(), "esperava erro para {bad:?}");
    }
}

#[test]
fn fora_dos_monitores_sai_preto_sem_lixo_anterior() {
    let mut cap = Capturer::new();
    // Primeiro captura uma janela própria colorida (160x120) para popular o DIB reutilizável.
    let win = JanelaTeste::criar(80, 80, 160, 120, false);
    thread::sleep(Duration::from_millis(60));
    pump_messages(win.hwnd);
    let dentro = cap
        .grab(Rect {
            left: 80,
            top: 80,
            right: 240,
            bottom: 200,
        })
        .unwrap();
    assert!(dentro.bgrx.iter().any(|&b| b != 0));
    drop(win);

    // Agora captura o MESMO tamanho em coordenadas negativas bem fora de qualquer monitor.
    let fora = cap
        .grab(Rect {
            left: -20_000,
            top: -20_000,
            right: -19_840,
            bottom: -19_880,
        })
        .unwrap();
    assert_eq!((fora.width, fora.height), (160, 120));
    assert!(
        fora.bgrx
            .as_chunks::<4>()
            .0
            .iter()
            .all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0),
        "área fora dos monitores não saiu preta"
    );
}

#[test]
fn janela_propria_opaca_e_layered_aparecem_sem_captureblt() {
    let mut cap = Capturer::new();
    for layered in [false, true] {
        let win = JanelaTeste::criar(100, 100, 160, 120, layered);
        thread::sleep(Duration::from_millis(80));
        pump_messages(win.hwnd);
        let frame = cap
            .grab(Rect {
                left: 100,
                top: 100,
                right: 260,
                bottom: 220,
            })
            .unwrap();
        let px = |x: usize, y: usize| {
            let i = (y * frame.width as usize + x) * 4;
            [frame.bgrx[i + 2], frame.bgrx[i + 1], frame.bgrx[i]]
        };
        assert_eq!(
            px(40, 60),
            [20, 90, 220],
            "metade esquerda divergente (layered={layered})"
        );
        assert_eq!(
            px(120, 60),
            [30, 200, 80],
            "metade direita divergente (layered={layered})"
        );
        drop(win);
    }
}

#[test]
fn trezentas_fotos_sem_vazar_gdi_identificadores_ou_memoria() {
    let mut cap = Capturer::new();
    let rect = Rect {
        left: 0,
        top: 0,
        right: 320,
        bottom: 180,
    };
    // Aquecimento para estabilizar alocações iniciais.
    for _ in 0..10 {
        let _ = cap.grab(rect).unwrap();
    }
    let (gdi0, h0, mem0) = contadores();
    for _ in 0..300 {
        let f = cap.grab(rect).unwrap();
        assert_eq!((f.width, f.height), (320, 180));
    }
    let (gdi1, h1, mem1) = contadores();
    assert!(
        gdi1 <= gdi0 + 2,
        "vazamento de objetos GDI: antes={gdi0}, depois={gdi1}"
    );
    assert!(
        h1 <= h0 + 4,
        "vazamento de identificadores: antes={h0}, depois={h1}"
    );
    assert!(
        mem1 <= mem0 + 8 * 1024 * 1024,
        "aumento de memória privada: antes={mem0}, depois={mem1}"
    );
}
