use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::contrato::DiagError;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, HHOOK, KBDLLHOOKSTRUCT, KillTimer,
    MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WM_KEYDOWN, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_QUIT, WM_RBUTTONDOWN, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONDOWN,
};

const VK_ESCAPE: u32 = 0x1B;
const LLKHF_INJECTED: u32 = 0x10;
const LLMHF_INJECTED: u32 = 0x01;
const IDLE_RESET_S: f64 = 0.3;
const INTERVALO_VIGIA_MS: u32 = 1000;

/// Tempo mínimo (ms) de silêncio dos ganchos após entrada real para disparar reinstalação.
pub const LIMITE_SILENCIO_GANCHO_MS: i32 = 1000;

/// Aviso emitido pela `Vigia` quando a pessoa aperta Esc ou assume o controle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aviso {
    Esc,
    Mouse,
    Click,
    Key,
}

const fn is_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

fn dist(a: (i32, i32), b: (i32, i32)) -> f64 {
    let dx = (i64::from(a.0) - i64::from(b.0)) as f64;
    let dy = (i64::from(a.1) - i64::from(b.1)) as f64;
    dx.hypot(dy)
}

/// Estado puro da vigilância de teclado e mouse, sem chamadas ao Windows.
///
/// Nunca guarda nem expõe qual tecla foi apertada.
#[derive(Debug, Clone)]
pub struct Vigia {
    tolerance_px: i32,
    armed: bool,
    esc_pressed: bool,
    mouse_overridden: bool,
    clicked: bool,
    typed: bool,
    last_input: f64,
    last_pt: Option<(i32, i32)>,
    prev_pt: Option<(i32, i32)>,
    travel: f64,
    move_ts: f64,
}

impl Vigia {
    pub fn new(tolerance_px: i32) -> Self {
        Self {
            tolerance_px: tolerance_px.max(4),
            armed: false,
            esc_pressed: false,
            mouse_overridden: false,
            clicked: false,
            typed: false,
            last_input: 0.0,
            last_pt: None,
            prev_pt: None,
            travel: 0.0,
            move_ts: 0.0,
        }
    }

    fn clear_override(&mut self) {
        self.mouse_overridden = false;
        self.clicked = false;
        self.typed = false;
        self.travel = 0.0;
    }

    pub fn arm(&mut self, armed: bool, anchor_pos: Option<(i32, i32)>) {
        self.armed = armed;
        if armed {
            self.clear_override();
            self.last_pt = anchor_pos;
            self.prev_pt = None;
        }
    }

    pub fn rearm(&mut self, anchor_pos: Option<(i32, i32)>) {
        self.arm(true, anchor_pos);
    }

    pub fn note_injected(&mut self, x: i32, y: i32) {
        self.prev_pt = self.last_pt;
        self.last_pt = Some((x, y));
    }

    pub fn on_key(&mut self, vk: u32, flags: u32, message: u32, now: f64) -> Option<Aviso> {
        if !matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN) || (flags & LLKHF_INJECTED) != 0 {
            return None;
        }
        self.last_input = now;
        if vk == VK_ESCAPE {
            self.esc_pressed = true;
            Some(Aviso::Esc)
        } else if !is_modifier_key(vk) && self.armed && !self.typed {
            self.typed = true;
            Some(Aviso::Key)
        } else {
            None
        }
    }

    pub fn on_mouse(
        &mut self,
        message: u32,
        x: i32,
        y: i32,
        flags: u32,
        now: f64,
    ) -> Option<Aviso> {
        let pt = (x, y);
        if (flags & LLMHF_INJECTED) != 0 {
            if message == WM_MOUSEMOVE {
                self.last_pt = Some(pt);
                self.prev_pt = None;
            }
            return None;
        }
        if message == WM_MOUSEMOVE {
            if now - self.move_ts > IDLE_RESET_S {
                self.travel = 0.0;
            }
            let mut step = 0.0;
            if let Some(last) = self.last_pt {
                step = dist(pt, last);
                // O evento pode ter chegado entre note_injected e o SetCursorPos.
                if let Some(prev) = self.prev_pt {
                    step = step.min(dist(pt, prev));
                }
            }
            self.last_pt = Some(pt);
            self.prev_pt = None;
            if step <= 0.0 {
                return None;
            }
            self.move_ts = now;
            self.last_input = now;
            self.travel += step;
            if self.armed && !self.mouse_overridden && self.travel > f64::from(self.tolerance_px) {
                self.mouse_overridden = true;
                return Some(Aviso::Mouse);
            }
            None
        } else if matches!(
            message,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        ) {
            self.last_input = now;
            if self.armed && !self.clicked {
                self.clicked = true;
                self.mouse_overridden = true;
                return Some(Aviso::Click);
            }
            None
        } else if matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            self.last_input = now;
            if self.armed && !self.mouse_overridden {
                self.mouse_overridden = true;
                return Some(Aviso::Mouse);
            }
            None
        } else {
            None
        }
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    pub fn esc_pressed(&self) -> bool {
        self.esc_pressed
    }

    pub fn mouse_overridden(&self) -> bool {
        self.mouse_overridden
    }

    pub fn clicked(&self) -> bool {
        self.clicked
    }

    pub fn typed(&self) -> bool {
        self.typed
    }

    pub fn last_input(&self) -> f64 {
        self.last_input
    }
}

/// Decide se os ganchos precisam ser reinstalados por silêncio suspeito.
///
/// Compara `ultima_entrada_ms` (`GetLastInputInfo`) com `ultimo_gancho_ms` (`GetTickCount`)
/// em aritmética modular de 32 bits (tratando a virada a cada ~49,7 dias). Só pede
/// reinstalação uma vez por `ultima_entrada_ms`.
pub fn deve_reinstalar_ganchos(
    ultima_entrada_ms: u32,
    ultimo_gancho_ms: u32,
    ultima_reinstalacao_ms: Option<u32>,
) -> bool {
    if ultima_reinstalacao_ms == Some(ultima_entrada_ms) {
        return false;
    }
    (ultima_entrada_ms.wrapping_sub(ultimo_gancho_ms) as i32) > LIMITE_SILENCIO_GANCHO_MS
}

struct EstadoGuarda {
    vigia: Mutex<Vigia>,
    aviso: Box<dyn Fn(Aviso) + Send + Sync>,
    inicio: Instant,
    eventos_vistos: AtomicU64,
}

static GUARDAS: Mutex<Vec<Weak<EstadoGuarda>>> = Mutex::new(Vec::new());

/// Avisa todas as guardas em execução que o Noclip vai mover o cursor para `(x, y)`.
pub fn note_injected(x: i32, y: i32) {
    let Ok(guardas) = GUARDAS.lock() else {
        return;
    };
    for guarda in guardas.iter().filter_map(Weak::upgrade) {
        if let Ok(mut vigia) = guarda.vigia.lock() {
            vigia.note_injected(x, y);
        }
    }
}

struct ContextoThread {
    estado: Arc<EstadoGuarda>,
    /// Alterna entre 0 e 1 na reinstalação para nunca contar o mesmo evento duas vezes.
    slot_ativo: Cell<u8>,
    ultimo_gancho_ms: Cell<u32>,
}

thread_local! {
    static CONTEXTO: Cell<*const ContextoThread> = const { Cell::new(std::ptr::null()) };
}

fn processar_tecla(slot: u8, code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let ptr = CONTEXTO.get();
        if !ptr.is_null() {
            // SAFETY: `ptr` aponta para `ContextoThread` vivo na pilha da thread dos ganchos
            // durante todo o tempo em que os ganchos estão instalados.
            let ctx = unsafe { &*ptr };
            if ctx.slot_ativo.get() == slot {
                // SAFETY: `GetTickCount` não tem pré-condições.
                ctx.ultimo_gancho_ms.set(unsafe { GetTickCount() });
                ctx.estado.eventos_vistos.fetch_add(1, Ordering::Relaxed);
                // SAFETY: para `WH_KEYBOARD_LL` com `code >= 0`, `lparam` aponta para `KBDLLHOOKSTRUCT`.
                let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
                let now = ctx.estado.inicio.elapsed().as_secs_f64();
                let aviso =
                    ctx.estado.vigia.lock().ok().and_then(|mut v| {
                        v.on_key(info.vkCode, info.flags.0, wparam.0 as u32, now)
                    });
                if let Some(a) = aviso {
                    (ctx.estado.aviso)(a);
                }
            }
        }
    }
    // SAFETY: encadeia para o próximo gancho conforme exigido pelo Win32.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn processar_mouse(slot: u8, code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let ptr = CONTEXTO.get();
        if !ptr.is_null() {
            // SAFETY: `ptr` aponta para `ContextoThread` vivo na pilha da thread dos ganchos
            // durante todo o tempo em que os ganchos estão instalados.
            let ctx = unsafe { &*ptr };
            if ctx.slot_ativo.get() == slot {
                // SAFETY: `GetTickCount` não tem pré-condições.
                ctx.ultimo_gancho_ms.set(unsafe { GetTickCount() });
                ctx.estado.eventos_vistos.fetch_add(1, Ordering::Relaxed);
                // SAFETY: para `WH_MOUSE_LL` com `code >= 0`, `lparam` aponta para `MSLLHOOKSTRUCT`.
                let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
                let now = ctx.estado.inicio.elapsed().as_secs_f64();
                let aviso = ctx.estado.vigia.lock().ok().and_then(|mut v| {
                    v.on_mouse(wparam.0 as u32, info.pt.x, info.pt.y, info.flags, now)
                });
                if let Some(a) = aviso {
                    (ctx.estado.aviso)(a);
                }
            }
        }
    }
    // SAFETY: encadeia para o próximo gancho conforme exigido pelo Win32.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn kb_proc_a(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    processar_tecla(0, code, wparam, lparam)
}

unsafe extern "system" fn kb_proc_b(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    processar_tecla(1, code, wparam, lparam)
}

unsafe extern "system" fn ms_proc_a(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    processar_mouse(0, code, wparam, lparam)
}

unsafe extern "system" fn ms_proc_b(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    processar_mouse(1, code, wparam, lparam)
}

fn instalar_par(slot: u8) -> Result<(HHOOK, HHOOK), DiagError> {
    let kb_fn: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT =
        if slot == 0 { kb_proc_a } else { kb_proc_b };
    let ms_fn: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT =
        if slot == 0 { ms_proc_a } else { ms_proc_b };

    // SAFETY: ganchos de baixo nível usam `hmod = None` e `thread_id = 0` (global).
    let h_kb =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_fn), None, 0) }.map_err(|_| {
            DiagError::new(
                "NOCLIP-E08",
                "input_guard",
                "Não foi possível instalar o gancho de teclado.",
            )
        })?;

    // SAFETY: `ms_fn` tem assinatura compatível com `HOOKPROC`.
    let h_ms = match unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(ms_fn), None, 0) } {
        Ok(h) => h,
        Err(_) => {
            // SAFETY: `h_kb` acabou de ser instalado com sucesso nesta thread.
            let _ = unsafe { UnhookWindowsHookEx(h_kb) };
            return Err(DiagError::new(
                "NOCLIP-E08",
                "input_guard",
                "Não foi possível instalar o gancho de mouse.",
            ));
        }
    };

    Ok((h_kb, h_ms))
}

fn ler_cursor_real() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    // SAFETY: `pt` é uma estrutura `POINT` válida gravável na pilha.
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    Some((pt.x, pt.y))
}

fn ler_ultima_entrada_ms() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info.cbSize` foi preenchido com o tamanho exato de `LASTINPUTINFO`.
    if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        Some(info.dwTime)
    } else {
        None
    }
}

/// Guarda de entrada de baixo nível em thread própria (`WH_KEYBOARD_LL` e `WH_MOUSE_LL`).
///
/// Encerra a thread e remove os ganchos no `Drop`, que espera o aviso em andamento terminar: não
/// segure, ao parar, uma trava que o aviso também use.
pub struct InputGuard {
    estado: Arc<EstadoGuarda>,
    tid: u32,
    thread: Option<JoinHandle<()>>,
}

impl InputGuard {
    /// Inicia a thread de ganchos e só retorna depois que os dois ganchos foram instalados.
    pub fn start(
        tolerancia: i32,
        aviso: impl Fn(Aviso) + Send + Sync + 'static,
    ) -> Result<Self, DiagError> {
        let estado = Arc::new(EstadoGuarda {
            vigia: Mutex::new(Vigia::new(tolerancia)),
            aviso: Box::new(aviso),
            inicio: Instant::now(),
            eventos_vistos: AtomicU64::new(0),
        });

        let (tx, rx) = mpsc::sync_channel::<Result<u32, DiagError>>(1);
        let estado_thread = Arc::clone(&estado);

        let handle = thread::Builder::new()
            .name("NoclipInputGuard".to_owned())
            .spawn(move || {
                // SAFETY: `GetCurrentThreadId` não tem pré-condições.
                let tid = unsafe { GetCurrentThreadId() };
                let mut msg = MSG::default();
                // Garante que a fila de mensagens da thread exista antes de avisar `start`.
                // SAFETY: `msg` é um `MSG` válido na pilha.
                let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };

                // Todo movimento do mouse espera por esta thread, mesmo com o PC carregado.
                // SAFETY: `GetCurrentThread` é um pseudo-handle sempre válido.
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };

                // SAFETY: `GetTickCount` não tem pré-condições.
                let tick_inicial = unsafe { GetTickCount() };
                let ctx = ContextoThread {
                    estado: estado_thread,
                    slot_ativo: Cell::new(0),
                    ultimo_gancho_ms: Cell::new(tick_inicial),
                };
                CONTEXTO.set(&ctx);

                let (mut h_kb, mut h_ms) = match instalar_par(0) {
                    Ok(par) => par,
                    Err(e) => {
                        CONTEXTO.set(std::ptr::null());
                        let _ = tx.send(Err(e));
                        return;
                    }
                };

                // SAFETY: cria temporizador de 1 s associado à fila de mensagens da thread.
                let timer_id = unsafe { SetTimer(None, 0, INTERVALO_VIGIA_MS, None) };
                let _ = tx.send(Ok(tid));

                let mut ultima_reinstalacao: Option<u32> = None;
                loop {
                    // SAFETY: `msg` é válido na pilha; `GetMessageW` bloqueia até chegar mensagem.
                    let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
                    if res.0 <= 0 {
                        break;
                    }
                    if msg.message == WM_TIMER
                        && let Some(ultima_entrada) = ler_ultima_entrada_ms()
                        && deve_reinstalar_ganchos(
                            ultima_entrada,
                            ctx.ultimo_gancho_ms.get(),
                            ultima_reinstalacao,
                        )
                    {
                        let proximo_slot = 1 - ctx.slot_ativo.get();
                        if let Ok((novo_kb, novo_ms)) = instalar_par(proximo_slot) {
                            ctx.slot_ativo.set(proximo_slot);
                            // SAFETY: `h_kb` e `h_ms` são ganchos válidos instalados nesta thread.
                            let _ = unsafe { UnhookWindowsHookEx(h_kb) };
                            // SAFETY: `h_ms` é um gancho válido instalado nesta thread.
                            let _ = unsafe { UnhookWindowsHookEx(h_ms) };
                            h_kb = novo_kb;
                            h_ms = novo_ms;
                            ultima_reinstalacao = Some(ultima_entrada);
                        }
                    }
                    // SAFETY: `msg` acabou de ser preenchido por `GetMessageW`.
                    let _ = unsafe { TranslateMessage(&msg) };
                    // SAFETY: `msg` acabou de ser preenchido por `GetMessageW`.
                    let _ = unsafe { DispatchMessageW(&msg) };
                }

                if timer_id != 0 {
                    // SAFETY: `timer_id` foi retornado por `SetTimer(None, ...)` nesta thread.
                    let _ = unsafe { KillTimer(None, timer_id) };
                }
                // SAFETY: `h_kb` e `h_ms` são os ganchos atualmente ativos desta thread.
                let _ = unsafe { UnhookWindowsHookEx(h_kb) };
                // SAFETY: `h_ms` é o gancho de mouse atualmente ativo desta thread.
                let _ = unsafe { UnhookWindowsHookEx(h_ms) };
                CONTEXTO.set(std::ptr::null());
            })
            .map_err(|_| {
                DiagError::new(
                    "NOCLIP-E08",
                    "input_guard",
                    "Não foi possível iniciar a thread de vigilância.",
                )
            })?;

        match rx.recv() {
            Ok(Ok(tid)) => {
                if let Ok(mut lista) = GUARDAS.lock() {
                    lista.push(Arc::downgrade(&estado));
                }
                Ok(Self {
                    estado,
                    tid,
                    thread: Some(handle),
                })
            }
            Ok(Err(e)) => {
                let _ = handle.join();
                Err(e)
            }
            Err(_) => {
                let _ = handle.join();
                Err(DiagError::new(
                    "NOCLIP-E08",
                    "input_guard",
                    "A thread de vigilância encerrou antes de instalar os ganchos.",
                ))
            }
        }
    }

    pub fn arm(&self, armed: bool, anchor_pos: Option<(i32, i32)>) {
        let anchor = if armed {
            anchor_pos.or_else(ler_cursor_real)
        } else {
            None
        };
        if let Ok(mut vigia) = self.estado.vigia.lock() {
            vigia.arm(armed, anchor);
        }
    }

    pub fn rearm(&self) {
        self.arm(true, None);
    }

    pub fn armed(&self) -> bool {
        self.estado.vigia.lock().is_ok_and(|v| v.armed())
    }

    pub fn esc_pressed(&self) -> bool {
        self.estado.vigia.lock().is_ok_and(|v| v.esc_pressed())
    }

    pub fn mouse_overridden(&self) -> bool {
        self.estado.vigia.lock().is_ok_and(|v| v.mouse_overridden())
    }

    pub fn clicked(&self) -> bool {
        self.estado.vigia.lock().is_ok_and(|v| v.clicked())
    }

    pub fn typed(&self) -> bool {
        self.estado.vigia.lock().is_ok_and(|v| v.typed())
    }

    /// Último toque da pessoa no mouse ou no teclado desde o começo, se houve.
    pub fn last_input(&self) -> Option<Instant> {
        let segundos = self.estado.vigia.lock().ok()?.last_input();
        (segundos > 0.0).then(|| self.estado.inicio + Duration::from_secs_f64(segundos))
    }

    pub fn eventos_vistos(&self) -> u64 {
        self.estado.eventos_vistos.load(Ordering::Relaxed)
    }

    /// Para a thread de ganchos e remove os ganchos instalados.
    pub fn stop(&mut self) {
        if let Ok(mut lista) = GUARDAS.lock() {
            let alvo = Arc::as_ptr(&self.estado);
            lista.retain(|w| w.upgrade().is_some_and(|a| Arc::as_ptr(&a) != alvo));
        }
        if let Ok(mut vigia) = self.estado.vigia.lock() {
            vigia.arm(false, None);
        }

        let Some(handle) = self.thread.take() else {
            return;
        };

        if self.tid != 0 {
            for _ in 0..5 {
                // SAFETY: `self.tid` é o ID da thread de ganchos criada em `start`.
                if unsafe { PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }

        if thread::current().id() != handle.thread().id() {
            let _ = handle.join();
        }
    }
}

impl Drop for InputGuard {
    fn drop(&mut self) {
        self.stop();
    }
}
