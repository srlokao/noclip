// Sem console: a pessoa abre este programa com dois cliques.
#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::contrato::{Axis, DiagError};
use noclip_win::entrada::{Entrada, EventoEntrada, SistemaEntrada, TipoClique};
use noclip_win::ganchos::{Aviso, InputGuard, Vigia};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, ES_WANTRETURN, GA_ROOT, GetAncestor, GetClientRect,
    GetForegroundWindow, GetMessageW, GetWindowTextW, HMENU, LB_ADDSTRING, LB_GETTOPINDEX,
    LBS_NOTIFY, PostQuitMessage, RegisterClassW, SW_SHOW, SendMessageW, SetWindowTextW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_DESTROY, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WNDCLASSW, WS_BORDER, WS_CHILD,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

// ===========================================================================
// Modo --casos (comparação de paridade com desktop.py via JSON em stdin/stdout)
// ===========================================================================

#[derive(Deserialize)]
struct EntradaCasos {
    #[serde(default)]
    acoes: Vec<CasoAcao>,
    #[serde(default)]
    vigia: Vec<CasoVigia>,
}

#[derive(Deserialize)]
struct CasoAcao {
    virtual_screen: (i32, i32, i32, i32),
    cursor: (i32, i32),
    foreground: Vec<isize>,
    fail_guard_on: Option<usize>,
    drift_cursor: Option<(usize, i32, i32)>,
    fail_send_on: Option<usize>,
    fail_set_cursor_on: Option<usize>,
    use_on_move: bool,
    use_before_click: bool,
    fail_before_click: bool,
    acao: AcaoSpec,
}

#[derive(Deserialize)]
#[serde(tag = "tipo")]
enum AcaoSpec {
    #[serde(rename = "cursor_pos")]
    CursorPos,
    #[serde(rename = "glide")]
    Glide { x: i32, y: i32, glide_ms: u32 },
    #[serde(rename = "click")]
    Click {
        x: i32,
        y: i32,
        kind: String,
        glide_ms: u32,
    },
    #[serde(rename = "drag")]
    Drag {
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
        glide_ms: u32,
    },
    #[serde(rename = "scroll")]
    Scroll {
        x: i32,
        y: i32,
        amount: i32,
        axis: String,
        glide_ms: u32,
    },
    #[serde(rename = "type")]
    Type {
        text: String,
        clear: bool,
        submit: bool,
    },
    #[serde(rename = "key")]
    Key { key: String },
    #[serde(rename = "hotkey")]
    Hotkey { combo: String },
}

#[derive(Serialize)]
struct SaidaCasos {
    acoes: Vec<ResultadoAcao>,
    vigia: Vec<Vec<EstadoVigiaOut>>,
}

#[derive(Serialize)]
struct ResultadoAcao {
    log: Vec<serde_json::Value>,
    err: Option<(String, String, String)>,
    cursor: (i32, i32),
}

#[derive(Deserialize)]
struct CasoVigia {
    tolerance_px: i32,
    eventos: Vec<EventoVigia>,
}

#[derive(Deserialize)]
#[serde(tag = "t")]
enum EventoVigia {
    #[serde(rename = "arm")]
    Arm {
        armed: bool,
        anchor: Option<(i32, i32)>,
    },
    #[serde(rename = "rearm")]
    Rearm { anchor: Option<(i32, i32)> },
    #[serde(rename = "note")]
    Note { x: i32, y: i32 },
    #[serde(rename = "key")]
    Key {
        vk: u32,
        flags: u32,
        msg: u32,
        now: f64,
    },
    #[serde(rename = "mouse")]
    Mouse {
        msg: u32,
        x: i32,
        y: i32,
        flags: u32,
        now: f64,
    },
}

#[derive(Serialize)]
struct EstadoVigiaOut {
    aviso: Option<&'static str>,
    armed: bool,
    esc_pressed: bool,
    mouse_overridden: bool,
    clicked: bool,
    typed: bool,
    last_input: f64,
}

struct SistemaCaso {
    cursor: (i32, i32),
    virtual_screen: (i32, i32, i32, i32),
    foreground: Vec<isize>,
    fg_idx: usize,
    tempo: f64,
    sleeps: usize,
    drift_cursor: Option<(usize, i32, i32)>,
    send_calls: usize,
    fail_send_on: Option<usize>,
    set_cursor_calls: usize,
    fail_set_cursor_on: Option<usize>,
    log: Arc<Mutex<Vec<serde_json::Value>>>,
}

impl SistemaCaso {
    fn push_log(&self, item: serde_json::Value) {
        if let Ok(mut g) = self.log.lock() {
            g.push(item);
        }
    }
}

impl SistemaEntrada for SistemaCaso {
    fn ler_cursor(&mut self) -> Option<(i32, i32)> {
        Some(self.cursor)
    }

    fn por_cursor(&mut self, x: i32, y: i32) -> bool {
        let idx = self.set_cursor_calls;
        self.set_cursor_calls += 1;
        self.push_log(serde_json::json!(["set_cursor", x, y]));
        if self.fail_set_cursor_on == Some(idx) {
            return false;
        }
        self.cursor = (x, y);
        true
    }

    fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize {
        let idx = self.send_calls;
        self.send_calls += 1;
        let ev_json: Vec<serde_json::Value> = eventos
            .iter()
            .map(|ev| match *ev {
                EventoEntrada::Mouse { flags, data } => serde_json::json!(["m", flags, data]),
                EventoEntrada::Tecla { vk, scan, flags } => {
                    serde_json::json!(["k", vk, scan, flags])
                }
            })
            .collect();
        self.push_log(serde_json::json!(["send", ev_json]));
        if self.fail_send_on == Some(idx) {
            return 0;
        }
        eventos.len()
    }

    fn janela_primeiro_plano(&mut self) -> isize {
        if self.foreground.is_empty() {
            return 0;
        }
        let v = self.foreground[self.fg_idx.min(self.foreground.len() - 1)];
        self.fg_idx += 1;
        v
    }

    fn tela_virtual(&mut self) -> (i32, i32, i32, i32) {
        self.virtual_screen
    }

    fn agora(&mut self) -> f64 {
        self.tempo
    }

    fn dormir(&mut self, segundos: f64) {
        self.push_log(serde_json::json!(["sleep", segundos]));
        self.tempo += segundos;
        self.sleeps += 1;
        if let Some((alvo, nx, ny)) = self.drift_cursor
            && self.sleeps == alvo
        {
            self.cursor = (nx, ny);
        }
    }

    fn anotar_injetado(&mut self, x: i32, y: i32) {
        self.push_log(serde_json::json!(["note_injected", x, y]));
    }
}

fn executar_caso_acao(caso: CasoAcao) -> ResultadoAcao {
    let log = Arc::new(Mutex::new(Vec::new()));
    let sis = SistemaCaso {
        cursor: caso.cursor,
        virtual_screen: caso.virtual_screen,
        foreground: caso.foreground,
        fg_idx: 0,
        tempo: 0.0,
        sleeps: 0,
        drift_cursor: caso.drift_cursor,
        send_calls: 0,
        fail_send_on: caso.fail_send_on,
        set_cursor_calls: 0,
        fail_set_cursor_on: caso.fail_set_cursor_on,
        log: Arc::clone(&log),
    };
    let mut ent = Entrada::com_sistema(sis);

    let mut guard_n = 0usize;
    let fail_guard_on = caso.fail_guard_on;
    let log_g = Arc::clone(&log);
    let mut guard_fn = move || -> Result<(), DiagError> {
        guard_n += 1;
        if let Ok(mut g) = log_g.lock() {
            g.push(serde_json::json!(["guard", guard_n]));
        }
        if fail_guard_on == Some(guard_n) {
            return Err(DiagError::new("NOCLIP-E01", "cancel", "Interrompido."));
        }
        Ok(())
    };

    let log_m = Arc::clone(&log);
    let mut on_move_fn = move |x: i32, y: i32| {
        if let Ok(mut g) = log_m.lock() {
            g.push(serde_json::json!(["on_move", x, y]));
        }
    };

    let fail_bc = caso.fail_before_click;
    let log_bc = Arc::clone(&log);
    let mut before_click_fn = move || -> Result<(), DiagError> {
        if let Ok(mut g) = log_bc.lock() {
            g.push(serde_json::json!(["before_click"]));
        }
        if fail_bc {
            return Err(DiagError::new("NOCLIP-E02", "policy", "Bloqueado."));
        }
        Ok(())
    };

    let res: Result<(), DiagError> = match caso.acao {
        AcaoSpec::CursorPos => ent.cursor_pos().map(|_| ()),
        AcaoSpec::Glide { x, y, glide_ms } => ent.glide(
            x,
            y,
            glide_ms,
            caso.use_on_move
                .then_some(&mut on_move_fn as &mut dyn FnMut(i32, i32)),
            Some(&mut guard_fn),
        ),
        AcaoSpec::Click {
            x,
            y,
            kind,
            glide_ms,
        } => {
            let tipo = match kind.as_str() {
                "click" => Ok(TipoClique::Click),
                "double_click" => Ok(TipoClique::Double),
                "right_click" => Ok(TipoClique::Right),
                "hover" => Ok(TipoClique::Hover),
                _ => Err(DiagError::new(
                    "NOCLIP-E09",
                    "action",
                    "Tipo de clique inválido.",
                )),
            };
            match tipo {
                Ok(t) => ent.click_at(
                    x,
                    y,
                    t,
                    glide_ms,
                    Some(&mut guard_fn),
                    caso.use_on_move
                        .then_some(&mut on_move_fn as &mut dyn FnMut(i32, i32)),
                    caso.use_before_click.then_some(
                        &mut before_click_fn as &mut dyn FnMut() -> Result<(), DiagError>,
                    ),
                ),
                Err(e) => Err(e),
            }
        }
        AcaoSpec::Drag {
            x0,
            y0,
            x1,
            y1,
            glide_ms,
        } => ent.drag_between(
            (x0, y0),
            (x1, y1),
            glide_ms,
            Some(&mut guard_fn),
            caso.use_on_move
                .then_some(&mut on_move_fn as &mut dyn FnMut(i32, i32)),
        ),
        AcaoSpec::Scroll {
            x,
            y,
            amount,
            axis,
            glide_ms,
        } => {
            let eixo = match axis.as_str() {
                "vertical" => Ok(Axis::Vertical),
                "horizontal" => Ok(Axis::Horizontal),
                _ => Err(DiagError::new(
                    "NOCLIP-E09",
                    "action",
                    "Eixo de rolagem inválido.",
                )),
            };
            match eixo {
                Ok(ax) => ent.scroll_at(
                    x,
                    y,
                    amount,
                    ax,
                    glide_ms,
                    Some(&mut guard_fn),
                    caso.use_on_move
                        .then_some(&mut on_move_fn as &mut dyn FnMut(i32, i32)),
                ),
                Err(e) => Err(e),
            }
        }
        AcaoSpec::Type {
            text,
            clear,
            submit,
        } => ent.type_text(&text, clear, submit, Some(&mut guard_fn)),
        AcaoSpec::Key { key } => ent.press_key(&key, Some(&mut guard_fn)),
        AcaoSpec::Hotkey { combo } => ent.press_hotkey(&combo, Some(&mut guard_fn)),
    };

    let err = res
        .err()
        .map(|e| (e.code.to_owned(), e.stage.to_owned(), e.message));
    let cursor = ent.sistema().cursor;
    let out_log = log.lock().map(|g| g.clone()).unwrap_or_default();
    ResultadoAcao {
        log: out_log,
        err,
        cursor,
    }
}

fn executar_caso_vigia(caso: CasoVigia) -> Vec<EstadoVigiaOut> {
    let mut v = Vigia::new(caso.tolerance_px);
    let mut saida = Vec::with_capacity(caso.eventos.len());
    for ev in caso.eventos {
        let aviso = match ev {
            EventoVigia::Arm { armed, anchor } => {
                v.arm(armed, anchor);
                None
            }
            EventoVigia::Rearm { anchor } => {
                v.rearm(anchor);
                None
            }
            EventoVigia::Note { x, y } => {
                v.note_injected(x, y);
                None
            }
            EventoVigia::Key {
                vk,
                flags,
                msg,
                now,
            } => v.on_key(vk, flags, msg, now),
            EventoVigia::Mouse {
                msg,
                x,
                y,
                flags,
                now,
            } => v.on_mouse(msg, x, y, flags, now),
        };
        let aviso_str = aviso.map(|a| match a {
            Aviso::Esc => "esc",
            Aviso::Mouse => "mouse",
            Aviso::Click => "click",
            Aviso::Key => "key",
        });
        saida.push(EstadoVigiaOut {
            aviso: aviso_str,
            armed: v.armed(),
            esc_pressed: v.esc_pressed(),
            mouse_overridden: v.mouse_overridden(),
            clicked: v.clicked(),
            typed: v.typed(),
            last_input: v.last_input(),
        });
    }
    saida
}

fn modo_casos() -> Result<(), String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("falha ao ler stdin: {e}"))?;
    let entrada: EntradaCasos =
        serde_json::from_str(&buf).map_err(|e| format!("JSON inválido: {e}"))?;
    let acoes = entrada.acoes.into_iter().map(executar_caso_acao).collect();
    let vigia = entrada.vigia.into_iter().map(executar_caso_vigia).collect();
    let out = SaidaCasos { acoes, vigia };
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    serde_json::to_writer(&mut lock, &out).map_err(|e| format!("falha ao escrever JSON: {e}"))?;
    let _ = lock.flush();
    Ok(())
}

// ===========================================================================
// Modo --ao-vivo (executado apenas pela pessoa; compila mas não é rodado em testes)
// ===========================================================================

const ID_COMECAR: usize = 101;
const ID_ALVO: usize = 102;
const ID_EDIT: usize = 103;
const ID_LISTA: usize = 104;
const ID_STATUS: usize = 105;

struct EstadoVivo {
    hwnd_main: AtomicIsize,
    hwnd_alvo: AtomicIsize,
    hwnd_edit: AtomicIsize,
    hwnd_lista: AtomicIsize,
    hwnd_drag: AtomicIsize,
    hwnd_status: AtomicIsize,
    cliques_alvo: AtomicUsize,
    arraste_inicio: AtomicBool,
    arraste_moveu: AtomicBool,
    arraste_fim: AtomicBool,
    rodando: AtomicBool,
    linhas_status: Mutex<Vec<String>>,
}

static VIVO: std::sync::OnceLock<Arc<EstadoVivo>> = std::sync::OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_de(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

fn registrar_status(st: &EstadoVivo, linha: impl Into<String>) {
    let texto = {
        let Ok(mut linhas) = st.linhas_status.lock() else {
            return;
        };
        linhas.push(linha.into());
        linhas.join("\r\n")
    };
    let h = hwnd_de(st.hwnd_status.load(Ordering::Acquire));
    if !h.0.is_null() {
        let w = to_wide(&texto);
        // SAFETY: `h` é o controle de status criado na janela principal e `w` termina em NUL.
        let _ = unsafe { SetWindowTextW(h, PCWSTR(w.as_ptr())) };
    }
}

fn centro_tela(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT::default();
    // SAFETY: `hwnd` é uma janela filha válida.
    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
    let mut pt = POINT {
        x: (rc.left + rc.right) / 2,
        y: (rc.top + rc.bottom) / 2,
    };
    // SAFETY: converte o ponto da área cliente para coordenadas de tela.
    let _ = unsafe { ClientToScreen(hwnd, &mut pt) };
    (pt.x, pt.y)
}

fn pontos_arraste(hwnd: HWND) -> ((i32, i32), (i32, i32)) {
    let mut rc = RECT::default();
    // SAFETY: `hwnd` é a área de arrastar válida.
    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
    let mut p0 = POINT {
        x: rc.left + 20,
        y: (rc.top + rc.bottom) / 2,
    };
    let mut p1 = POINT {
        x: (rc.right - 20).max(rc.left + 30),
        y: (rc.top + rc.bottom) / 2,
    };
    // SAFETY: converte pontos locais para tela.
    let _ = unsafe { ClientToScreen(hwnd, &mut p0) };
    // SAFETY: converte pontos locais para tela.
    let _ = unsafe { ClientToScreen(hwnd, &mut p1) };
    ((p0.x, p0.y), (p1.x, p1.y))
}

fn ler_texto_controle(hwnd: HWND) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: `buf` tem capacidade de 1024 u16 para receber o texto do controle.
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if n <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn janela_em_foco_raiz() -> isize {
    // SAFETY: `GetForegroundWindow` não tem pré-condições.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() {
        return 0;
    }
    // SAFETY: `fg` é um HWND válido.
    let root = unsafe { GetAncestor(fg, GA_ROOT) };
    if root.0.is_null() {
        fg.0 as isize
    } else {
        root.0 as isize
    }
}

fn veredito(ok: bool, resultado: &Result<(), DiagError>) -> String {
    match resultado {
        _ if ok => "ok".to_owned(),
        Err(e) => format!("falhou ({})", e.message),
        Ok(()) => "falhou".to_owned(),
    }
}

/// Leva o cursor de um lado ao outro, devagar, até o `guard` interromper ou passarem 15 segundos.
fn passear(
    entrada: &mut Entrada,
    p0: (i32, i32),
    p1: (i32, i32),
    guard: &mut dyn FnMut() -> Result<(), DiagError>,
) -> Result<(), DiagError> {
    let inicio = Instant::now();
    while inicio.elapsed() < Duration::from_secs(15) {
        for (x, y) in [p0, p1] {
            entrada.glide(x, y, 2500, None, Some(&mut *guard))?;
        }
    }
    Ok(())
}

fn executar_roteiro_ao_vivo(st: Arc<EstadoVivo>) {
    let hwnd_main = st.hwnd_main.load(Ordering::Acquire);
    let mut entrada = Entrada::new();

    let esc_ns = Arc::new(AtomicU64::new(0));
    let inicio_vivo = Instant::now();
    let esc_ns_cb = Arc::clone(&esc_ns);
    let guarda = match InputGuard::start(18, move |aviso| {
        if aviso == Aviso::Esc && esc_ns_cb.load(Ordering::Acquire) == 0 {
            esc_ns_cb.store(inicio_vivo.elapsed().as_nanos() as u64, Ordering::Release);
        }
    }) {
        Ok(g) => g,
        Err(e) => {
            registrar_status(&st, format!("Erro ao iniciar ganchos: {}", e.message));
            st.rodando.store(false, Ordering::Release);
            return;
        }
    };

    let mut checar_foco = || -> Result<(), DiagError> {
        if janela_em_foco_raiz() != hwnd_main {
            return Err(DiagError::new(
                "NOCLIP-E03",
                "focus",
                "A janela de teste perdeu o foco.",
            ));
        }
        if guarda.esc_pressed() {
            return Err(DiagError::new(
                "NOCLIP-E01",
                "cancel",
                "Interrompido com Esc.",
            ));
        }
        Ok(())
    };

    registrar_status(&st, "Solte o mouse e o teclado até eu pedir.");
    thread::sleep(Duration::from_millis(1500));
    guarda.arm(true, None);

    // 1. Clique no botão alvo
    let h_alvo = hwnd_de(st.hwnd_alvo.load(Ordering::Acquire));
    let (bx, by) = centro_tela(h_alvo);
    let antes = st.cliques_alvo.load(Ordering::Acquire);
    let r1 = entrada.click_at(
        bx,
        by,
        TipoClique::Click,
        110,
        Some(&mut checar_foco),
        None,
        None,
    );
    thread::sleep(Duration::from_millis(80));
    let ok1 = r1.is_ok() && st.cliques_alvo.load(Ordering::Acquire) > antes;
    registrar_status(&st, format!("1) Clique no botão: {}", veredito(ok1, &r1)));

    // 2. Digitação com acento, emoji e duas linhas
    let h_edit = hwnd_de(st.hwnd_edit.load(Ordering::Acquire));
    let (ex, ey) = centro_tela(h_edit);
    let r2 = entrada
        .click_at(
            ex,
            ey,
            TipoClique::Click,
            110,
            Some(&mut checar_foco),
            None,
            None,
        )
        .and_then(|()| {
            entrada.type_text(
                "Olá çãõ 😀\nSegunda linha",
                true,
                false,
                Some(&mut checar_foco),
            )
        });
    thread::sleep(Duration::from_millis(80));
    let txt = ler_texto_controle(h_edit);
    let ok2 = r2.is_ok() && txt.contains("Olá çãõ 😀") && txt.contains("Segunda linha");
    registrar_status(
        &st,
        format!(
            "2) Digitação (acento, emoji, 2 linhas): {}",
            veredito(ok2, &r2)
        ),
    );

    // 3. Ctrl+A + substituição
    let r3 = entrada
        .press_hotkey("ctrl+a", Some(&mut checar_foco))
        .and_then(|()| entrada.type_text("Tudo limpo", false, false, Some(&mut checar_foco)));
    thread::sleep(Duration::from_millis(80));
    let ok3 = r3.is_ok() && ler_texto_controle(h_edit).trim() == "Tudo limpo";
    registrar_status(&st, format!("3) Atalho Ctrl+A: {}", veredito(ok3, &r3)));

    // 4. Arrastar na área dedicada
    let h_drag = hwnd_de(st.hwnd_drag.load(Ordering::Acquire));
    let (p0, p1) = pontos_arraste(h_drag);
    st.arraste_inicio.store(false, Ordering::Release);
    st.arraste_moveu.store(false, Ordering::Release);
    st.arraste_fim.store(false, Ordering::Release);
    let r4 = entrada.drag_between(p0, p1, 110, Some(&mut checar_foco), None);
    thread::sleep(Duration::from_millis(80));
    let ok4 = r4.is_ok()
        && st.arraste_inicio.load(Ordering::Acquire)
        && st.arraste_moveu.load(Ordering::Acquire)
        && st.arraste_fim.load(Ordering::Acquire);
    registrar_status(&st, format!("4) Arrastar: {}", veredito(ok4, &r4)));

    // 5. Rolagem na lista
    let h_lista = hwnd_de(st.hwnd_lista.load(Ordering::Acquire));
    let (lx, ly) = centro_tela(h_lista);
    // SAFETY: `h_lista` é um LISTBOX válido.
    let top_antes = unsafe { SendMessageW(h_lista, LB_GETTOPINDEX, None, None) }.0;
    let r5 = entrada.scroll_at(
        lx,
        ly,
        -5,
        Axis::Vertical,
        110,
        Some(&mut checar_foco),
        None,
    );
    thread::sleep(Duration::from_millis(80));
    // SAFETY: `h_lista` é um LISTBOX válido.
    let top_depois = unsafe { SendMessageW(h_lista, LB_GETTOPINDEX, None, None) }.0;
    let ok5 = r5.is_ok() && top_depois > top_antes;
    registrar_status(&st, format!("5) Rolar lista: {}", veredito(ok5, &r5)));

    // O movimento do próprio Noclip não pode parecer da pessoa.
    let assumiu = guarda.mouse_overridden() || guarda.clicked() || guarda.typed();
    registrar_status(
        &st,
        format!(
            "Nenhum toque seu até aqui: {}",
            if assumiu {
                "percebi um toque. Se você não tocou em nada, me avise"
            } else {
                "ok"
            }
        ),
    );

    // 6. Mexer o mouse durante o deslize
    registrar_status(&st, "6) Mexa o mouse agora (até 15 segundos)...");
    guarda.rearm();
    let r6 = passear(&mut entrada, p0, p1, &mut || {
        if janela_em_foco_raiz() != hwnd_main {
            return Err(DiagError::new("NOCLIP-E03", "focus", "Foco perdido."));
        }
        if guarda.mouse_overridden() {
            return Err(DiagError::new("NOCLIP-E05", "override", "Você assumiu."));
        }
        Ok(())
    });
    let ok6 = matches!(r6, Err(ref e) if e.code == "NOCLIP-E05");
    registrar_status(
        &st,
        format!("6) Movimento seu percebido: {}", veredito(ok6, &r6)),
    );

    // 7. Esc durante o deslize
    thread::sleep(Duration::from_millis(1000));
    registrar_status(
        &st,
        "7) Solte o mouse e aperte Esc agora (até 15 segundos)...",
    );
    let r7 = passear(&mut entrada, p0, p1, &mut || {
        if guarda.esc_pressed() {
            return Err(DiagError::new("NOCLIP-E01", "cancel", "Esc pressionado."));
        }
        Ok(())
    });
    let fim_ns = inicio_vivo.elapsed().as_nanos() as u64;
    let t_esc = esc_ns.load(Ordering::Acquire);
    if matches!(r7, Err(ref e) if e.code == "NOCLIP-E01") && t_esc > 0 {
        let delta_ms = fim_ns.saturating_sub(t_esc) as f64 / 1_000_000.0;
        registrar_status(&st, format!("7) Esc parou o mouse em {delta_ms:.1} ms: ok"));
    } else {
        registrar_status(&st, "7) Esc durante o deslize: falhou");
    }

    entrada.release_held();
    drop(guarda);
    registrar_status(&st, "Fim. Pode fechar esta janela.");
    st.rodando.store(false, Ordering::Release);
}

unsafe extern "system" fn wnd_proc_drag(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(st) = VIVO.get() {
        match msg {
            WM_LBUTTONDOWN => st.arraste_inicio.store(true, Ordering::Release),
            WM_MOUSEMOVE => {
                if st.arraste_inicio.load(Ordering::Acquire) {
                    st.arraste_moveu.store(true, Ordering::Release);
                }
            }
            WM_LBUTTONUP => st.arraste_fim.store(true, Ordering::Release),
            _ => {}
        }
    }
    // SAFETY: delega demais mensagens ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

unsafe extern "system" fn wnd_proc_main(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if let Some(st) = VIVO.get() {
                if id == ID_ALVO {
                    st.cliques_alvo.fetch_add(1, Ordering::AcqRel);
                } else if id == ID_COMECAR && !st.rodando.swap(true, Ordering::AcqRel) {
                    let st_clone = Arc::clone(st);
                    let _ = thread::Builder::new()
                        .name("NoclipAoVivo".to_owned())
                        .spawn(move || executar_roteiro_ao_vivo(st_clone));
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: encerra o laço de mensagens da janela principal.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            // SAFETY: delega mensagens não tratadas ao procedimento padrão.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn modo_ao_vivo() -> Result<(), String> {
    // SAFETY: `GetModuleHandleW(None)` retorna o módulo atual.
    let hinst = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let cls_main = to_wide("NoclipEntradaAoVivoMain");
    let cls_drag = to_wide("NoclipEntradaAoVivoDrag");

    // SAFETY: `GetStockObject(WHITE_BRUSH)` retorna um pincel padrão do sistema.
    let brush = HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0);

    let wc_main = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc_main),
        hInstance: hinst.into(),
        hbrBackground: brush,
        lpszClassName: PCWSTR(cls_main.as_ptr()),
        ..Default::default()
    };
    let wc_drag = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc_drag),
        hInstance: hinst.into(),
        hbrBackground: brush,
        lpszClassName: PCWSTR(cls_drag.as_ptr()),
        ..Default::default()
    };

    // SAFETY: estruturas `WNDCLASSW` válidas com nomes terminados em NUL.
    let _ = unsafe { RegisterClassW(&wc_main) };
    // SAFETY: estrutura `WNDCLASSW` válida.
    let _ = unsafe { RegisterClassW(&wc_drag) };

    let st = Arc::new(EstadoVivo {
        hwnd_main: AtomicIsize::new(0),
        hwnd_alvo: AtomicIsize::new(0),
        hwnd_edit: AtomicIsize::new(0),
        hwnd_lista: AtomicIsize::new(0),
        hwnd_drag: AtomicIsize::new(0),
        hwnd_status: AtomicIsize::new(0),
        cliques_alvo: AtomicUsize::new(0),
        arraste_inicio: AtomicBool::new(false),
        arraste_moveu: AtomicBool::new(false),
        arraste_fim: AtomicBool::new(false),
        rodando: AtomicBool::new(false),
        linhas_status: Mutex::new(Vec::new()),
    });
    let _ = VIVO.set(Arc::clone(&st));

    let titulo = to_wide("Noclip — Teste ao vivo de entrada");
    // SAFETY: cria a janela principal do exemplo.
    let hwnd_main = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_main.as_ptr()),
            PCWSTR(titulo.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            540,
            480,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW main: {e}"))?;
    st.hwnd_main.store(hwnd_main.0 as isize, Ordering::Release);

    let cls_btn = to_wide("BUTTON");
    let cls_edit = to_wide("EDIT");
    let cls_list = to_wide("LISTBOX");
    let txt_comecar = to_wide("Começar");
    let txt_alvo = to_wide("Botão alvo");

    // SAFETY: controles filhos criados dentro de `hwnd_main`.
    let _ = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_btn.as_ptr()),
            PCWSTR(txt_comecar.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            12,
            12,
            110,
            30,
            Some(hwnd_main),
            Some(HMENU(ID_COMECAR as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    };
    // SAFETY: controle filho válido.
    let h_alvo = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_btn.as_ptr()),
            PCWSTR(txt_alvo.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            134,
            12,
            110,
            30,
            Some(hwnd_main),
            Some(HMENU(ID_ALVO as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW alvo: {e}"))?;
    st.hwnd_alvo.store(h_alvo.0 as isize, Ordering::Release);

    // SAFETY: campo de texto multilinha.
    let h_edit = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_edit.as_ptr()),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL) as u32),
            12,
            54,
            240,
            90,
            Some(hwnd_main),
            Some(HMENU(ID_EDIT as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW edit: {e}"))?;
    st.hwnd_edit.store(h_edit.0 as isize, Ordering::Release);

    // SAFETY: lista rolável.
    let h_lista = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_list.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WS_VSCROLL | WINDOW_STYLE(LBS_NOTIFY as u32),
            264,
            54,
            240,
            90,
            Some(hwnd_main),
            Some(HMENU(ID_LISTA as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW lista: {e}"))?;
    st.hwnd_lista.store(h_lista.0 as isize, Ordering::Release);
    for i in 1..=60 {
        let item = to_wide(&format!("Item {i:02}"));
        // SAFETY: `LB_ADDSTRING` recebe ponteiro UTF-16 terminado em NUL em `lparam`.
        let _ = unsafe {
            SendMessageW(
                h_lista,
                LB_ADDSTRING,
                None,
                Some(LPARAM(item.as_ptr() as isize)),
            )
        };
    }

    let txt_drag = to_wide("Área de arrastar");
    // SAFETY: área de arrastar filha de `hwnd_main`.
    let h_drag = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_drag.as_ptr()),
            PCWSTR(txt_drag.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_BORDER,
            12,
            156,
            492,
            60,
            Some(hwnd_main),
            None,
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW drag: {e}"))?;
    st.hwnd_drag.store(h_drag.0 as isize, Ordering::Release);

    // SAFETY: painel de status somente leitura.
    let h_status = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_edit.as_ptr()),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
            12,
            228,
            492,
            195,
            Some(hwnd_main),
            Some(HMENU(ID_STATUS as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW status: {e}"))?;
    st.hwnd_status.store(h_status.0 as isize, Ordering::Release);
    registrar_status(&st, "Clique em 'Começar' para iniciar o teste ao vivo.");

    // SAFETY: exibe a janela principal.
    let _ = unsafe { ShowWindow(hwnd_main, SW_SHOW) };
    let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    loop {
        // SAFETY: laço de mensagens padrão da thread da UI.
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        // O campo de várias linhas do Windows nem sempre trata Ctrl+A sozinho.
        // SAFETY: `GetKeyState` não tem pré-condições; `h_edit` é um controle desta thread.
        unsafe {
            if msg.message == WM_KEYDOWN
                && msg.hwnd == h_edit
                && msg.wParam.0 == usize::from(b'A')
                && GetKeyState(i32::from(VK_CONTROL.0)) < 0
            {
                SendMessageW(h_edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                continue;
            }
        }
        // SAFETY: `msg` preenchido por `GetMessageW`.
        let _ = unsafe { TranslateMessage(&msg) };
        // SAFETY: `msg` preenchido por `GetMessageW`.
        let _ = unsafe { DispatchMessageW(&msg) };
    }
    // SAFETY: garante destruição caso saia do laço com janela aberta.
    let _ = unsafe { DestroyWindow(hwnd_main) };
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let res = if args.iter().any(|a| a == "--casos") {
        modo_casos()
    } else {
        // Nada se mexe até a pessoa clicar em "Começar".
        modo_ao_vivo()
    };
    if let Err(e) = res {
        eprintln!("Erro: {e}");
        std::process::exit(1);
    }
}
