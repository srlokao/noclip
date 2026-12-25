use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::contrato::{Axis, DiagError};
use noclip_core::plano::KEYS;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, MOUSE_EVENT_FLAGS,
    MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetCursorPos, GetForegroundWindow, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, IsWindowVisible, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOWNA, SetCursorPos,
    SetWindowLongPtrW, ShowWindow, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

const TEXT_BLOCK_CHARS: usize = 16;

pub const MOUSEEVENTF_LEFTDOWN: u32 = 0x0002;
pub const MOUSEEVENTF_LEFTUP: u32 = 0x0004;
pub const MOUSEEVENTF_RIGHTDOWN: u32 = 0x0008;
pub const MOUSEEVENTF_RIGHTUP: u32 = 0x0010;
pub const MOUSEEVENTF_WHEEL: u32 = 0x0800;
pub const MOUSEEVENTF_HWHEEL: u32 = 0x1000;

pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
pub const KEYEVENTF_KEYUP: u32 = 0x0002;
pub const KEYEVENTF_UNICODE: u32 = 0x0004;

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_ALT: u16 = 0x12;
const VK_RETURN: u16 = 13;

const BOTAO_ESQUERDO_BIT: u8 = 1 << 0;
const BOTAO_DIREITO_BIT: u8 = 1 << 1;

const fn is_extended_vk(vk: u16) -> bool {
    matches!(vk, 33..=40 | 45 | 46)
}

fn lookup_key(name: &str) -> Option<u16> {
    match name {
        "insert" => Some(45),
        "esc" => Some(27),
        _ => KEYS.iter().find(|&&(k, _)| k == name).map(|&(_, vk)| vk),
    }
}

fn lookup_modifier(name: &str) -> Option<u16> {
    match name {
        "ctrl" | "control" => Some(VK_CONTROL),
        "shift" => Some(VK_SHIFT),
        "alt" => Some(VK_ALT),
        _ => None,
    }
}

/// Evento de entrada independente de Win32, convertido em `INPUT` só na implementação real.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EventoEntrada {
    Mouse { flags: u32, data: u32 },
    Tecla { vk: u16, scan: u16, flags: u32 },
}

/// Sem o `scan`: com `KEYEVENTF_UNICODE` ele é um pedaço do texto digitado.
impl std::fmt::Debug for EventoEntrada {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Mouse { flags, data } => write!(f, "Mouse({flags:#x}, {data})"),
            Self::Tecla { vk, flags, .. } => write!(f, "Tecla({vk:#x}, {flags:#x})"),
        }
    }
}

impl EventoEntrada {
    pub const fn mouse(flags: u32, data: u32) -> Self {
        Self::Mouse { flags, data }
    }

    pub const fn tecla(vk: u16, scan: u16, flags: u32) -> Self {
        Self::Tecla { vk, scan, flags }
    }

    fn para_win32(self) -> INPUT {
        match self {
            Self::Mouse { flags, data } => INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: data,
                        dwFlags: MOUSE_EVENT_FLAGS(flags),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
            Self::Tecla { vk, scan, flags } => INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: scan,
                        dwFlags: KEYBD_EVENT_FLAGS(flags),
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            },
        }
    }
}

/// Tipo de ação de ponteiro em `click_at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoClique {
    Click,
    Double,
    Right,
    Hover,
}

/// Registro atômico (sem trava e sem alocação) de botões e teclas atualmente pressionados.
pub struct Presas {
    botoes: AtomicU8,
    teclas: [AtomicU64; 4],
}

impl Presas {
    pub const fn nova() -> Self {
        Self {
            botoes: AtomicU8::new(0),
            teclas: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
        }
    }

    pub fn marcar_botao(&self, bit: u8) {
        self.botoes.fetch_or(bit, Ordering::AcqRel);
    }

    pub fn desmarcar_botao(&self, bit: u8) {
        self.botoes.fetch_and(!bit, Ordering::AcqRel);
    }

    pub fn marcar_tecla(&self, vk: u16) {
        if vk < 256 {
            let idx = usize::from(vk / 64);
            let mask = 1u64 << (vk % 64);
            self.teclas[idx].fetch_or(mask, Ordering::AcqRel);
        }
    }

    pub fn desmarcar_tecla(&self, vk: u16) {
        if vk < 256 {
            let idx = usize::from(vk / 64);
            let mask = 1u64 << (vk % 64);
            self.teclas[idx].fetch_and(!mask, Ordering::AcqRel);
        }
    }

    pub fn tem_alguma(&self) -> bool {
        if self.botoes.load(Ordering::Acquire) != 0 {
            return true;
        }
        self.teclas.iter().any(|w| w.load(Ordering::Acquire) != 0)
    }

    fn trocar_tudo(&self) -> (u8, [u64; 4]) {
        let b = self.botoes.swap(0, Ordering::AcqRel);
        let t = [
            self.teclas[0].swap(0, Ordering::AcqRel),
            self.teclas[1].swap(0, Ordering::AcqRel),
            self.teclas[2].swap(0, Ordering::AcqRel),
            self.teclas[3].swap(0, Ordering::AcqRel),
        ];
        (b, t)
    }
}

impl Default for Presas {
    fn default() -> Self {
        Self::nova()
    }
}

/// Estado global usado pela `Entrada<WindowsEntrada>` real e por `soltar_presas()`.
static PRESAS_REAIS: Presas = Presas::nova();

/// Solta botões e teclas registrados em `presas`, enviando em lotes fixos na pilha (sem alocação).
pub fn soltar_presas_com(presas: &Presas, mut enviar: impl FnMut(&[EventoEntrada])) {
    let (botoes, teclas) = presas.trocar_tudo();
    if botoes == 0 && teclas == [0, 0, 0, 0] {
        return;
    }

    let mut lote = [EventoEntrada::mouse(0, 0); 32];
    let mut n = 0usize;

    let mut empurrar = |ev: EventoEntrada| {
        if n == lote.len() {
            enviar(&lote[..n]);
            n = 0;
        }
        lote[n] = ev;
        n += 1;
    };

    if (botoes & BOTAO_ESQUERDO_BIT) != 0 {
        empurrar(EventoEntrada::mouse(MOUSEEVENTF_LEFTUP, 0));
    }
    if (botoes & BOTAO_DIREITO_BIT) != 0 {
        empurrar(EventoEntrada::mouse(MOUSEEVENTF_RIGHTUP, 0));
    }

    for (bloco, &bits_orig) in teclas.iter().enumerate() {
        let mut bits = bits_orig;
        while bits != 0 {
            let tz = bits.trailing_zeros() as u16;
            let vk = (bloco as u16) * 64 + tz;
            let flags = KEYEVENTF_KEYUP
                | if is_extended_vk(vk) {
                    KEYEVENTF_EXTENDEDKEY
                } else {
                    0
                };
            empurrar(EventoEntrada::tecla(vk, 0, flags));
            bits &= bits - 1;
        }
    }

    if n > 0 {
        enviar(&lote[..n]);
    }
}

/// Solta no Windows real qualquer botão ou tecla que tenha ficado preso.
///
/// Segura para uso em tratador de queda (`panic = "abort"`): não trava, não aloca,
/// não entra em pânico e pode ser chamada mais de uma vez sem efeito colateral.
pub fn soltar_presas() {
    soltar_presas_com(&PRESAS_REAIS, |eventos| {
        let mut buf = [INPUT::default(); 32];
        let count = eventos.len().min(buf.len());
        for (dst, &src) in buf.iter_mut().zip(eventos.iter()).take(count) {
            *dst = src.para_win32();
        }
        if count > 0 {
            // SAFETY: `buf[..count]` contém estruturas `INPUT` inicializadas com tamanho exato.
            let _ = unsafe { SendInput(&buf[..count], std::mem::size_of::<INPUT>() as i32) };
        }
    });
}

/// Chamadas mínimas ao sistema necessárias para controlar mouse e teclado.
pub trait SistemaEntrada {
    fn ler_cursor(&mut self) -> Option<(i32, i32)>;
    fn por_cursor(&mut self, x: i32, y: i32) -> bool;
    fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize;
    fn janela_primeiro_plano(&mut self) -> isize;
    fn tela_virtual(&mut self) -> (i32, i32, i32, i32);
    fn agora(&mut self) -> f64;
    fn dormir(&mut self, segundos: f64);
    fn anotar_injetado(&mut self, x: i32, y: i32) {
        crate::ganchos::note_injected(x, y);
    }
}

/// Implementação real apoiada na Win32 API.
pub struct WindowsEntrada {
    inicio: Instant,
}

impl WindowsEntrada {
    pub fn new() -> Self {
        Self {
            inicio: Instant::now(),
        }
    }
}

impl Default for WindowsEntrada {
    fn default() -> Self {
        Self::new()
    }
}

impl SistemaEntrada for WindowsEntrada {
    fn ler_cursor(&mut self) -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        // SAFETY: `pt` é uma estrutura `POINT` válida gravável na pilha.
        unsafe { GetCursorPos(&mut pt) }.ok()?;
        Some((pt.x, pt.y))
    }

    fn por_cursor(&mut self, x: i32, y: i32) -> bool {
        // SAFETY: `SetCursorPos` aceita quaisquer coordenadas inteiras de tela.
        unsafe { SetCursorPos(x, y) }.is_ok()
    }

    fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize {
        if eventos.is_empty() {
            return 0;
        }
        let inputs: Vec<INPUT> = eventos.iter().map(|ev| ev.para_win32()).collect();
        // SAFETY: `inputs` é um slice contíguo de `INPUT` válidos com `cbSize == size_of::<INPUT>()`.
        unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize }
    }

    fn janela_primeiro_plano(&mut self) -> isize {
        // SAFETY: `GetForegroundWindow` não tem pré-condições.
        let fg = unsafe { GetForegroundWindow() };
        if fg.0.is_null() {
            return 0;
        }
        // SAFETY: `fg` é um HWND retornado por `GetForegroundWindow`.
        let root = unsafe { GetAncestor(fg, GA_ROOT) };
        if root.0.is_null() {
            fg.0 as isize
        } else {
            root.0 as isize
        }
    }

    fn tela_virtual(&mut self) -> (i32, i32, i32, i32) {
        // SAFETY: `GetSystemMetrics` com constantes `SM_*VIRTUALSCREEN` não tem pré-condições.
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        }
    }

    fn agora(&mut self) -> f64 {
        self.inicio.elapsed().as_secs_f64()
    }

    fn dormir(&mut self, segundos: f64) {
        if segundos > 0.0 {
            thread::sleep(Duration::from_secs_f64(segundos));
        }
    }
}

enum FontePresas {
    Global(&'static Presas),
    Propria(Presas),
}

impl FontePresas {
    fn as_ref(&self) -> &Presas {
        match self {
            Self::Global(p) => p,
            Self::Propria(p) => p,
        }
    }
}

/// Controlador de entrada (mouse e teclado) por coordenadas de tela.
pub struct Entrada<S: SistemaEntrada = WindowsEntrada> {
    sistema: S,
    presas: FontePresas,
}

impl Entrada<WindowsEntrada> {
    pub fn new() -> Self {
        Self {
            sistema: WindowsEntrada::new(),
            presas: FontePresas::Global(&PRESAS_REAIS),
        }
    }
}

impl Default for Entrada<WindowsEntrada> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: SistemaEntrada> Entrada<S> {
    pub fn com_sistema(sistema: S) -> Self {
        Self {
            sistema,
            presas: FontePresas::Propria(Presas::nova()),
        }
    }

    pub fn sistema(&self) -> &S {
        &self.sistema
    }

    pub fn presas(&self) -> &Presas {
        self.presas.as_ref()
    }

    pub fn cursor_pos(&mut self) -> Result<(i32, i32), DiagError> {
        self.sistema
            .ler_cursor()
            .ok_or_else(|| DiagError::new("NOCLIP-E08", "input", "Não foi possível ler o cursor."))
    }

    fn check_point(&mut self, sx: i32, sy: i32) -> Result<(), DiagError> {
        let (vx, vy, vw, vh) = self.sistema.tela_virtual();
        let x = i64::from(sx);
        let y = i64::from(sy);
        let vx64 = i64::from(vx);
        let vy64 = i64::from(vy);
        if !(vx64 <= x && x < vx64 + i64::from(vw) && vy64 <= y && y < vy64 + i64::from(vh)) {
            return Err(DiagError::new(
                "NOCLIP-E04",
                "geometry",
                "Ponto fora da tela.",
            ));
        }
        Ok(())
    }

    fn move_to(
        &mut self,
        sx: i32,
        sy: i32,
        on_move: &mut Option<&mut dyn FnMut(i32, i32)>,
    ) -> Result<(), DiagError> {
        self.sistema.anotar_injetado(sx, sy);
        if !self.sistema.por_cursor(sx, sy) {
            return Err(DiagError::new(
                "NOCLIP-E08",
                "input",
                "Não foi possível mover o mouse.",
            ));
        }
        if let Some(cb) = on_move.as_deref_mut() {
            cb(sx, sy);
        }
        Ok(())
    }

    /// Desliza o cursor até `(sx, sy)` com ease-out; `glide_ms == 0` salta direto.
    pub fn glide(
        &mut self,
        sx: i32,
        sy: i32,
        glide_ms: u32,
        mut on_move: Option<&mut dyn FnMut(i32, i32)>,
        mut guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        self.glide_interno(sx, sy, glide_ms, &mut on_move, &mut guard)
    }

    fn glide_interno(
        &mut self,
        sx: i32,
        sy: i32,
        glide_ms: u32,
        on_move: &mut Option<&mut dyn FnMut(i32, i32)>,
        guard: &mut Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        let (x0, y0) = self.cursor_pos()?;
        let dx = (i64::from(sx) - i64::from(x0)) as f64;
        let dy = (i64::from(sy) - i64::from(y0)) as f64;
        let distance = dx.hypot(dy);
        let duration = if glide_ms > 0 && distance > 1.0 {
            f64::from(glide_ms) / 1000.0 * (distance / 800.0).clamp(0.25, 1.0)
        } else {
            0.0
        };
        let started = self.sistema.agora();
        if duration > 0.0 {
            loop {
                let t = (self.sistema.agora() - started) / duration;
                if t >= 1.0 {
                    break;
                }
                let one_minus_t = 1.0 - t;
                let eased = 1.0 - one_minus_t * one_minus_t * one_minus_t;
                if let Some(g) = guard.as_deref_mut() {
                    g()?;
                }
                let nx = (f64::from(x0) + dx * eased).round_ties_even() as i32;
                let ny = (f64::from(y0) + dy * eased).round_ties_even() as i32;
                self.move_to(nx, ny, on_move)?;
                self.sistema.dormir(0.008);
            }
        }
        self.move_to(sx, sy, on_move)
    }

    fn assert_cursor(&mut self, sx: i32, sy: i32) -> Result<(), DiagError> {
        let (x, y) = self.cursor_pos()?;
        if (i64::from(x) - i64::from(sx)).abs() > 2 || (i64::from(y) - i64::from(sy)).abs() > 2 {
            return Err(DiagError::new(
                "NOCLIP-E05",
                "override",
                "O cursor se moveu antes da ação.",
            ));
        }
        Ok(())
    }

    fn arrive(
        &mut self,
        sx: i32,
        sy: i32,
        glide_ms: u32,
        guard: &mut Option<&mut dyn FnMut() -> Result<(), DiagError>>,
        on_move: &mut Option<&mut dyn FnMut(i32, i32)>,
    ) -> Result<(), DiagError> {
        self.check_point(sx, sy)?;
        if let Some(g) = guard.as_deref_mut() {
            g()?;
        }
        self.glide_interno(sx, sy, glide_ms, on_move, guard)?;
        self.sistema.dormir(0.02);
        if let Some(g) = guard.as_deref_mut() {
            g()?;
        }
        self.assert_cursor(sx, sy)
    }

    pub fn release_held(&mut self) {
        let sistema = &mut self.sistema;
        soltar_presas_com(self.presas.as_ref(), |eventos| {
            sistema.enviar(eventos);
        });
    }

    fn send(&mut self, eventos: &[EventoEntrada]) -> Result<(), DiagError> {
        let aceitos = self.sistema.enviar(eventos);
        if aceitos == eventos.len() {
            return Ok(());
        }

        // Só uma parte entrou: anota o que essa parte deixou apertado e solta antes do erro.
        let presas = self.presas.as_ref();
        let mut caractere = None;
        for &evento in &eventos[..aceitos] {
            match evento {
                EventoEntrada::Mouse { flags, .. } => match flags {
                    MOUSEEVENTF_LEFTDOWN => presas.marcar_botao(BOTAO_ESQUERDO_BIT),
                    MOUSEEVENTF_LEFTUP => presas.desmarcar_botao(BOTAO_ESQUERDO_BIT),
                    MOUSEEVENTF_RIGHTDOWN => presas.marcar_botao(BOTAO_DIREITO_BIT),
                    MOUSEEVENTF_RIGHTUP => presas.desmarcar_botao(BOTAO_DIREITO_BIT),
                    _ => {}
                },
                EventoEntrada::Tecla { vk, scan, flags } => {
                    let soltou = (flags & KEYEVENTF_KEYUP) != 0;
                    if (flags & KEYEVENTF_UNICODE) != 0 {
                        caractere = (!soltou).then_some(scan);
                    } else if soltou {
                        presas.desmarcar_tecla(vk);
                    } else {
                        presas.marcar_tecla(vk);
                    }
                }
            }
        }
        self.release_held();
        if let Some(scan) = caractere {
            self.sistema.enviar(&[EventoEntrada::tecla(
                0,
                scan,
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
            )]);
        }
        Err(DiagError::new(
            "NOCLIP-E08",
            "input",
            "O Windows bloqueou a entrada. Confira o aplicativo.",
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn click_at(
        &mut self,
        sx: i32,
        sy: i32,
        kind: TipoClique,
        glide_ms: u32,
        mut guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
        mut on_move: Option<&mut dyn FnMut(i32, i32)>,
        before_click: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        self.arrive(sx, sy, glide_ms, &mut guard, &mut on_move)?;
        if kind == TipoClique::Hover {
            return Ok(());
        }
        if let Some(bc) = before_click {
            bc()?;
            if let Some(g) = guard.as_deref_mut() {
                g()?;
            }
            self.assert_cursor(sx, sy)?;
        }
        let (down, up) = if kind == TipoClique::Right {
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        } else {
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        };
        self.send(&[EventoEntrada::mouse(down, 0), EventoEntrada::mouse(up, 0)])?;
        if kind == TipoClique::Double {
            self.sistema.dormir(0.04);
            if let Some(g) = guard {
                g()?;
            }
            self.assert_cursor(sx, sy)?;
            self.send(&[EventoEntrada::mouse(down, 0), EventoEntrada::mouse(up, 0)])?;
        }
        Ok(())
    }

    pub fn drag_between(
        &mut self,
        p0: (i32, i32),
        p1: (i32, i32),
        glide_ms: u32,
        mut guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
        mut on_move: Option<&mut dyn FnMut(i32, i32)>,
    ) -> Result<(), DiagError> {
        let (x1, y1) = p1;
        self.check_point(x1, y1)?;
        let (x0, y0) = p0;
        self.arrive(x0, y0, glide_ms, &mut guard, &mut on_move)?;

        self.presas.as_ref().marcar_botao(BOTAO_ESQUERDO_BIT);
        let res = (|| -> Result<(), DiagError> {
            self.send(&[EventoEntrada::mouse(MOUSEEVENTF_LEFTDOWN, 0)])?;
            const STEPS: i32 = 16;
            let dx = (i64::from(x1) - i64::from(x0)) as f64;
            let dy = (i64::from(y1) - i64::from(y0)) as f64;
            for i in 1..=STEPS {
                if let Some(g) = guard.as_deref_mut() {
                    g()?;
                }
                let t = f64::from(i) / f64::from(STEPS);
                let eased = t * t * (3.0 - 2.0 * t);
                let nx = (f64::from(x0) + dx * eased).round_ties_even() as i32;
                let ny = (f64::from(y0) + dy * eased).round_ties_even() as i32;
                self.move_to(nx, ny, &mut on_move)?;
                self.sistema.dormir(0.012);
            }
            self.sistema.dormir(0.03);
            if let Some(g) = guard.as_deref_mut() {
                g()?;
            }
            Ok(())
        })();
        self.release_held();
        res
    }

    #[allow(clippy::too_many_arguments)]
    pub fn scroll_at(
        &mut self,
        sx: i32,
        sy: i32,
        amount: i32,
        axis: Axis,
        glide_ms: u32,
        mut guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
        mut on_move: Option<&mut dyn FnMut(i32, i32)>,
    ) -> Result<(), DiagError> {
        self.arrive(sx, sy, glide_ms, &mut guard, &mut on_move)?;
        let flag = match axis {
            Axis::Horizontal => MOUSEEVENTF_HWHEEL,
            Axis::Vertical => MOUSEEVENTF_WHEEL,
        };
        let data = amount.wrapping_mul(120) as u32;
        self.send(&[EventoEntrada::mouse(flag, data)])
    }

    fn checkpoint(
        &mut self,
        root: isize,
        guard: &mut Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        if let Some(g) = guard.as_deref_mut() {
            g()?;
        }
        if self.sistema.janela_primeiro_plano() != root {
            return Err(DiagError::new(
                "NOCLIP-E03",
                "focus",
                "O foco mudou durante a digitação.",
            ));
        }
        Ok(())
    }

    pub fn type_text(
        &mut self,
        text: &str,
        clear: bool,
        submit: bool,
        mut guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        let root = self.sistema.janela_primeiro_plano();
        if root == 0 {
            return Err(DiagError::new(
                "NOCLIP-E03",
                "focus",
                "Nenhuma janela em foco para digitar.",
            ));
        }

        self.checkpoint(root, &mut guard)?;
        if clear {
            self.checkpoint(root, &mut guard)?;
            let res = self.enviar_atalho(&[VK_CONTROL], u16::from(b'A'), 0);
            self.release_held();
            res?;
        }

        let normalizado = text.replace("\r\n", "\n").replace('\r', "\n");
        for (index, line) in normalizado.split('\n').enumerate() {
            if index > 0 {
                self.checkpoint(root, &mut guard)?;
                self.presas.as_ref().marcar_tecla(VK_SHIFT);
                let res = self.send(&[
                    EventoEntrada::tecla(VK_SHIFT, 0, 0),
                    EventoEntrada::tecla(VK_RETURN, 0, 0),
                    EventoEntrada::tecla(VK_RETURN, 0, KEYEVENTF_KEYUP),
                ]);
                self.release_held();
                res?;
            }

            let mut chars = line.chars().peekable();
            while chars.peek().is_some() {
                self.checkpoint(root, &mut guard)?;
                let mut eventos = Vec::with_capacity(TEXT_BLOCK_CHARS * 4);
                let mut buf = [0u16; 2];
                for _ in 0..TEXT_BLOCK_CHARS {
                    let Some(ch) = chars.next() else {
                        break;
                    };
                    for &mut unit in ch.encode_utf16(&mut buf) {
                        eventos.push(EventoEntrada::tecla(0, unit, KEYEVENTF_UNICODE));
                        eventos.push(EventoEntrada::tecla(
                            0,
                            unit,
                            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        ));
                    }
                }
                self.send(&eventos)?;
            }
        }

        if submit {
            self.checkpoint(root, &mut guard)?;
            self.press_key("enter", None)?;
        }
        Ok(())
    }

    pub fn press_key(
        &mut self,
        key: &str,
        guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        let name = key.to_lowercase();
        let vk = lookup_key(&name)
            .ok_or_else(|| DiagError::new("NOCLIP-E09", "action", "Tecla não permitida."))?;
        let flags = if is_extended_vk(vk) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            0
        };
        if let Some(g) = guard {
            g()?;
        }
        self.presas.as_ref().marcar_tecla(vk);
        let res = self.send(&[EventoEntrada::tecla(vk, 0, flags)]);
        self.release_held();
        res
    }

    fn enviar_atalho(&mut self, mods: &[u16], vk: u16, flags: u32) -> Result<(), DiagError> {
        for &mod_vk in mods {
            self.presas.as_ref().marcar_tecla(mod_vk);
            self.send(&[EventoEntrada::tecla(mod_vk, 0, 0)])?;
        }
        self.send(&[
            EventoEntrada::tecla(vk, 0, flags),
            EventoEntrada::tecla(vk, 0, flags | KEYEVENTF_KEYUP),
        ])
    }

    pub fn press_hotkey(
        &mut self,
        combo: &str,
        guard: Option<&mut dyn FnMut() -> Result<(), DiagError>>,
    ) -> Result<(), DiagError> {
        let (mods, vk) = parse_hotkey(combo)?;
        let flags = if is_extended_vk(vk) {
            KEYEVENTF_EXTENDEDKEY
        } else {
            0
        };
        if let Some(g) = guard {
            g()?;
        }
        let res = self.enviar_atalho(&mods, vk, flags);
        self.release_held();
        res
    }
}

pub fn parse_hotkey(combo: &str) -> Result<(Vec<u16>, u16), DiagError> {
    let parts: Vec<String> = combo
        .split('+')
        .map(|p| p.trim().to_lowercase())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return Err(DiagError::new("NOCLIP-E09", "action", "Atalho inválido."));
    }

    let mut mods = Vec::new();
    for mod_name in &parts[..parts.len() - 1] {
        let vk = lookup_modifier(mod_name).ok_or_else(|| {
            DiagError::new(
                "NOCLIP-E02",
                "policy",
                "Modificador não permitido no atalho.",
            )
        })?;
        if !mods.contains(&vk) {
            mods.push(vk);
        }
    }

    let key_name = &parts[parts.len() - 1];
    if key_name == "f4" && mods.contains(&VK_ALT) {
        return Err(DiagError::new(
            "NOCLIP-E02",
            "policy",
            "Atalho bloqueado por segurança.",
        ));
    }
    if (key_name == "delete" || key_name == "del")
        && mods.contains(&VK_CONTROL)
        && mods.contains(&VK_ALT)
    {
        return Err(DiagError::new(
            "NOCLIP-E02",
            "policy",
            "Atalho bloqueado por segurança.",
        ));
    }

    let key_vk = if let Some(vk) = lookup_key(key_name) {
        vk
    } else if key_name.len() == 1 {
        let b = key_name.as_bytes()[0];
        if b.is_ascii_lowercase() || b.is_ascii_digit() {
            u16::from(b.to_ascii_uppercase())
        } else {
            return Err(DiagError::new(
                "NOCLIP-E09",
                "action",
                "Tecla não permitida no atalho.",
            ));
        }
    } else if let Some(rest) = key_name.strip_prefix('f')
        && !rest.is_empty()
        && rest.bytes().all(|b| b.is_ascii_digit())
        && let Ok(n) = rest.parse::<u16>()
        && (1..=12).contains(&n)
    {
        0x70 + n - 1
    } else {
        return Err(DiagError::new(
            "NOCLIP-E09",
            "action",
            "Tecla não permitida no atalho.",
        ));
    };

    Ok((mods, key_vk))
}

#[inline]
fn to_hwnd(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}

/// Guardião RAII que deixa a entrada atravessar janelas visíveis do próprio processo.
///
/// Janelas em camadas ganham `WS_EX_TRANSPARENT` (e só perdem se este guardião colocou);
/// as demais são ocultadas e reexibidas com `SW_SHOWNA` no `Drop`, nunca ativando foco.
///
/// O Windows espera a thread dona de cada janela: ela não pode estar parada aguardando quem abriu.
pub struct Passagem {
    transparentes: Vec<isize>,
    ocultas: Vec<isize>,
}

impl Passagem {
    pub fn abrir(hwnds: &[isize]) -> Self {
        let mut transparentes = Vec::new();
        let mut ocultas = Vec::new();
        // SAFETY: `GetCurrentProcessId` não tem pré-condições.
        let proprio_pid = unsafe { GetCurrentProcessId() };

        for &raw in hwnds {
            if raw == 0 {
                continue;
            }
            let h_raw = to_hwnd(raw);
            // SAFETY: `GetAncestor` aceita qualquer HWND e retorna nulo se inválido.
            let h_root = unsafe { GetAncestor(h_raw, GA_ROOT) };
            let hwnd = if h_root.0.is_null() { h_raw } else { h_root };

            // SAFETY: `IsWindow` valida o HWND internamente.
            let existe = unsafe { IsWindow(Some(hwnd)) }.as_bool();
            // SAFETY: `IsWindowVisible` valida o HWND internamente.
            let visivel = unsafe { IsWindowVisible(hwnd) }.as_bool();
            if !existe || !visivel {
                continue;
            }

            let mut pid = 0u32;
            // SAFETY: `pid` é uma variável local válida na pilha.
            let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            if pid != proprio_pid {
                continue;
            }

            let hwnd_num = hwnd.0 as isize;
            // SAFETY: `hwnd` é uma janela válida do próprio processo.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
            if (style & WS_EX_LAYERED.0 as isize) != 0 {
                if (style & WS_EX_TRANSPARENT.0 as isize) == 0 {
                    transparentes.push(hwnd_num);
                    // SAFETY: `hwnd` é uma janela válida do próprio processo.
                    let _ = unsafe {
                        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_TRANSPARENT.0 as isize)
                    };
                }
            } else {
                ocultas.push(hwnd_num);
                // SAFETY: `hwnd` é uma janela válida do próprio processo.
                let _ = unsafe { ShowWindow(hwnd, SW_HIDE) };
            }
        }

        Self {
            transparentes,
            ocultas,
        }
    }
}

impl Drop for Passagem {
    fn drop(&mut self) {
        for &hwnd_num in &self.transparentes {
            let hwnd = to_hwnd(hwnd_num);
            // SAFETY: `IsWindow` verifica se a janela ainda existe antes de restaurar o estilo.
            if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                // SAFETY: `hwnd` acabou de ser confirmado como janela válida.
                let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
                // SAFETY: remove apenas o bit `WS_EX_TRANSPARENT` colocado em `abrir`.
                let _ = unsafe {
                    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_TRANSPARENT.0 as isize))
                };
            }
        }
        for &hwnd_num in &self.ocultas {
            let hwnd = to_hwnd(hwnd_num);
            // SAFETY: `IsWindow` verifica se a janela ainda existe antes de reexibir.
            if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
                // SAFETY: `SW_SHOWNA` exibe sem ativar nem roubar foco.
                let _ = unsafe { ShowWindow(hwnd, SW_SHOWNA) };
            }
        }
    }
}
