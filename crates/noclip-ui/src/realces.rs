//! Realces na tela: halo do cursor com onda de clique, contorno de escopo, alvo pulsante e
//! caixa de instrução do modo Mostrar.
//!
//! [`Realces`] vive na thread da interface e entrega um [`ControleRealces`] (`Clone + Send + Sync`)
//! para o motor. O desenho usa `Windows.UI.Composition` (`ShapeVisual` para geometrias e superfícies
//! pequenas só para o anel do halo e os textos).

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    f32::consts::{FRAC_PI_2, PI, TAU},
    ffi::c_void,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::ThreadId,
    time::{Duration, Instant},
};

use windows::{
    Foundation::Numerics::{Vector2, Vector3},
    System::DispatcherQueueController,
    UI::{
        Color,
        Composition::{
            AnimationIterationBehavior, CompositionEllipseGeometry, CompositionSpriteShape,
            Compositor, ContainerVisual, Desktop::DesktopWindowTarget, ShapeVisual, SpriteVisual,
            Visual,
        },
    },
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
                },
                D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_ROUNDED_RECT,
            },
            Dwm::DwmFlush,
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            WinRT::{
                Composition::ICompositorDesktopInterop, CreateDispatcherQueueController,
                DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
            },
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
                GetMessageW, GetWindowLongPtrW, HTTRANSPARENT, HWND_TOPMOST, IsWindow, LWA_ALPHA,
                MA_NOACTIVATE, MSG, PostMessageW, RegisterClassW, SPI_GETCLIENTAREAANIMATION,
                SW_HIDE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetLayeredWindowAttributes,
                SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow,
                SystemParametersInfoW, TranslateMessage, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE,
                WDA_NONE, WINDOW_EX_STYLE, WM_APP, WM_MOUSEACTIVATE, WM_NCHITTEST, WNDCLASSW,
                WNDPROC, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{BOOL, Error, Interface, PCWSTR, h, w},
};

use crate::{
    animacao::{animar_opacidade, timespan_segundos},
    janela::RetanguloPx,
    motor::{CamadaSuperficie, MotorGrafico},
    texto::{criar_formato_texto, criar_formato_texto_quebrado, criar_layout_texto},
};

/// As cores que dão a volta nos anéis: o magenta do Noclip, mais claro e mais fundo.
const FLOW: [[u8; 3]; 5] = [
    [255, 92, 226],
    [255, 31, 216],
    [255, 236, 252],
    [255, 31, 216],
    [196, 18, 190],
];

/// Lado lógico da janela do halo do cursor (`HALO_SIZE` em `overlay.py`).
pub const HALO_SIZE_LOGICO: i32 = 88;
/// Duração da onda de clique em segundos (`RIPPLE_SECONDS` em `overlay.py`).
pub const ONDA_SEGUNDOS: f64 = 0.4;
/// Limite de caracteres da faixa de instrução da caixa de destaque.
pub const LIMITE_INSTRUCAO_CHARS: usize = 140;
/// Limite de caracteres do rótulo do alvo.
pub const LIMITE_ROTULO_CHARS: usize = 56;
/// Largura máxima lógica da quebra de linha da faixa de instrução.
pub const LARGURA_MAX_FAIXA_LOGICA: f32 = 380.0;
/// Duração da entrada em opacidade dos destaques (segundos).
pub const ENTRADA_OPACIDADE_S: f64 = 0.15;
/// Tempo máximo de espera síncrona para `hide_for_capture` / `restore_after_capture`.
const TIMEOUT_CAPTURA_MS: u64 = 250;
/// Limite máximo de lado da janela de destaques para evitar janelas gigantes em entradas inválidas.
const MAX_JANELA_DIM: i32 = 8192;
/// Maior coordenada aceita; o Windows não passa de 32 mil.
const COORD_MAX: i32 = 1_000_000;

/// Bits de estilos estendidos das duas janelas de realces.
pub const ESTILO_EX_REALCE_BITS: u32 = WS_EX_NOREDIRECTIONBITMAP.0
    | WS_EX_LAYERED.0
    | WS_EX_TRANSPARENT.0
    | WS_EX_TOPMOST.0
    | WS_EX_NOACTIVATE.0
    | WS_EX_TOOLWINDOW.0;

/// Estilos estendidos das duas janelas de realces.
pub const ESTILO_EX_REALCE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(ESTILO_EX_REALCE_BITS);

/// Mensagem privada usada para acordar a thread da interface quando chegam pedidos.
pub const WM_APP_REALCES: u32 = WM_APP + 42;

const CLASSE_HALO: PCWSTR = w!("Noclip_Realce_Halo");
const CLASSE_DESTAQUES: PCWSTR = w!("Noclip_Realce_Destaques");
const DPI_BASE: u32 = 96;

// As cores da ilha.
const COR_ACCENT: [u8; 4] = [0xff, 0x1f, 0xd8, 0xff];
const COR_BANNER_BG: [u8; 4] = [0x00, 0x00, 0x00, 0xff];
const COR_BANNER_FG: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
const COR_BANNER_EDGE: [u8; 4] = [0x2e, 0x2e, 0x34, 0xff];

/// Retângulo completo de um monitor em pixels físicos (pode ter coordenadas negativas).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorRect {
    pub const fn largura(self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    pub const fn altura(self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }
}

/// Opções de criação de [`Realces`].
#[derive(Debug, Clone, Copy)]
pub struct OpcoesRealces {
    /// Exclui as duas janelas da captura (`WDA_EXCLUDEFROMCAPTURE`). Padrão: `true`.
    pub excluir_captura: bool,
    /// Sobrescreve o movimento reduzido do Windows (`None` consulta o sistema).
    pub movimento_reduzido: Option<bool>,
    /// Força uma escala fixa (ex. `Some(1.5)` em 150%). `None` usa o DPI do monitor.
    pub escala_forcada: Option<f32>,
}

impl Default for OpcoesRealces {
    fn default() -> Self {
        Self {
            excluir_captura: true,
            movimento_reduzido: None,
            escala_forcada: None,
        }
    }
}

/// Resultado puro do posicionamento da caixa destacada, da seta e da faixa de instrução.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutCaixa {
    /// Retângulo da caixa já expandido em `5 * scale` para cada lado (pixels físicos).
    pub caixa: (i32, i32, i32, i32),
    /// Se a seta e a faixa ficaram acima (`true`) ou abaixo (`false`) da caixa.
    pub seta_acima: bool,
    /// Coordenada X do centro da seta (pixels físicos).
    pub seta_cx: i32,
    /// Coordenada Y da base da seta (pixels físicos).
    pub seta_base_y: i32,
    /// Coordenada Y da ponta da seta (pixels físicos).
    pub seta_tip_y: i32,
    /// Retângulo da faixa de instrução (pill) em pixels físicos, inteira dentro do monitor.
    pub faixa: Option<RetanguloPx>,
    /// Caixa delimitadora total necessária para desenhar caixa, seta e faixa.
    pub bounds: RetanguloPx,
}

/// Resultado puro do posicionamento do alvo pulsante e do seu rótulo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutAlvo {
    pub cx: i32,
    pub cy: i32,
    /// Retângulo da pill do rótulo em pixels físicos, inteiro dentro do monitor.
    pub rotulo: Option<RetanguloPx>,
    /// Caixa delimitadora total necessária para desenhar o anel máximo e o rótulo.
    pub bounds: RetanguloPx,
}

/// Corta `texto` (após `trim`) em no máximo `max_chars` caracteres UTF-8, sem partir caractere.
pub fn cortar_texto(texto: &str, max_chars: usize) -> String {
    texto.trim().chars().take(max_chars).collect()
}

/// Converte DPI para escala (mínimo 1.0).
pub fn escala_de_dpi(dpi: u32) -> f32 {
    if dpi == 0 {
        1.0
    } else {
        (dpi as f32 / DPI_BASE as f32).max(1.0)
    }
}

/// Traz coordenadas absurdas para uma faixa em que as contas não estouram.
fn coord(v: i32) -> i32 {
    v.clamp(-COORD_MAX, COORD_MAX)
}

fn coord_retangulo(r: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    (coord(r.0), coord(r.1), coord(r.2), coord(r.3))
}

fn px_i32(valor_logico: f32, scale: f32) -> i32 {
    (valor_logico * scale).round() as i32
}

fn limitar_dim_retangulo(r: RetanguloPx) -> RetanguloPx {
    RetanguloPx {
        x: r.x,
        y: r.y,
        largura: r.largura.clamp(1, MAX_JANELA_DIM),
        altura: r.altura.clamp(1, MAX_JANELA_DIM),
    }
}

fn retangulo_de_extremos(x0: i32, y0: i32, x1: i32, y1: i32) -> RetanguloPx {
    let left = x0.min(x1);
    let top = y0.min(y1);
    let right = x0.max(x1);
    let bottom = y0.max(y1);
    limitar_dim_retangulo(RetanguloPx {
        x: left,
        y: top,
        largura: right.saturating_sub(left).max(1),
        altura: bottom.saturating_sub(top).max(1),
    })
}

/// União de dois retângulos opcionais, limitada a `MAX_JANELA_DIM`.
pub fn unir_retangulos(a: Option<RetanguloPx>, b: Option<RetanguloPx>) -> Option<RetanguloPx> {
    match (a, b) {
        (None, None) => None,
        (Some(r), None) | (None, Some(r)) => Some(limitar_dim_retangulo(r)),
        (Some(ra), Some(rb)) => {
            let left = ra.x.min(rb.x);
            let top = ra.y.min(rb.y);
            let right =
                ra.x.saturating_add(ra.largura)
                    .max(rb.x.saturating_add(rb.largura));
            let bottom =
                ra.y.saturating_add(ra.altura)
                    .max(rb.y.saturating_add(rb.altura));
            Some(retangulo_de_extremos(left, top, right, bottom))
        }
    }
}

/// Calcula a caixa delimitadora do contorno de escopo (`None` se vazio ou invertido).
pub fn calcular_bounds_escopo(
    screen_rect: (i32, i32, i32, i32),
    scale: f32,
) -> Option<RetanguloPx> {
    let (x0, y0, x1, y1) = coord_retangulo(screen_rect);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let s = scale.max(1.0);
    let margem = (4.0 * s).ceil() as i32;
    let rx0 = x0.saturating_sub(margem);
    let ry0 = y0.saturating_sub(margem);
    let rx1 = x1.saturating_add(margem);
    let ry1 = y1.saturating_add(margem);
    Some(retangulo_de_extremos(rx0, ry0, rx1, ry1))
}

/// Calcula o layout completo de `show_highlight_box`, mantendo a faixa inteira dentro de `monitor`.
pub fn calcular_layout_caixa(
    screen_rect: (i32, i32, i32, i32),
    tamanho_faixa: Option<(i32, i32)>,
    monitor: MonitorRect,
    scale: f32,
) -> LayoutCaixa {
    let s = scale.max(1.0);
    let (x0, y0, mut x1, mut y1) = coord_retangulo(screen_rect);
    if x1 <= x0 {
        x1 = x0.saturating_add(px_i32(36.0, s).max(1));
    }
    if y1 <= y0 {
        y1 = y0.saturating_add(px_i32(28.0, s).max(1));
    }
    // Evita caixa gigante para retângulos absurdos.
    if x1.saturating_sub(x0) > MAX_JANELA_DIM - 64 {
        x1 = x0.saturating_add(MAX_JANELA_DIM - 64);
    }
    if y1.saturating_sub(y0) > MAX_JANELA_DIM - 64 {
        y1 = y0.saturating_add(MAX_JANELA_DIM - 64);
    }

    let pad_caixa = px_i32(5.0, s);
    let caixa = (
        x0.saturating_sub(pad_caixa),
        y0.saturating_sub(pad_caixa),
        x1.saturating_add(pad_caixa),
        y1.saturating_add(pad_caixa),
    );
    let cx = x0.saturating_add(x1.saturating_sub(x0) / 2);

    let margem_mon = px_i32(8.0, s);
    let limiar_topo = px_i32(84.0, s);
    let dist_tip = px_i32(9.0, s);
    let dist_base = px_i32(40.0, s);
    let dist_faixa = px_i32(24.0, s);
    let folga_seta_faixa = px_i32(6.0, s);

    let mut seta_acima = y0.saturating_sub(monitor.top) >= limiar_topo;
    if seta_acima && let Some((_, fh)) = tamanho_faixa {
        let base_acima = y0.saturating_sub(dist_base);
        let cy_acima = base_acima.saturating_sub(dist_faixa);
        let top_acima = (cy_acima - fh / 2).min(base_acima - folga_seta_faixa - fh);
        let base_abaixo = y1.saturating_add(dist_base);
        let cy_abaixo = base_abaixo.saturating_add(dist_faixa);
        let bottom_abaixo = (cy_abaixo - fh / 2).max(base_abaixo + folga_seta_faixa) + fh;
        if top_acima < monitor.top.saturating_add(margem_mon)
            && bottom_abaixo <= monitor.bottom.saturating_sub(margem_mon)
        {
            seta_acima = false;
        }
    }

    let (seta_tip_y, seta_base_y) = if seta_acima {
        (y0.saturating_sub(dist_tip), y0.saturating_sub(dist_base))
    } else {
        (y1.saturating_add(dist_tip), y1.saturating_add(dist_base))
    };

    let faixa = tamanho_faixa.map(|(fw, fh)| {
        let fw = fw.clamp(1, monitor.largura().max(1));
        let fh = fh.clamp(1, monitor.altura().max(1));
        let min_x = monitor.left.saturating_add(margem_mon);
        let max_x = monitor
            .right
            .saturating_sub(margem_mon)
            .saturating_sub(fw)
            .max(min_x);
        let fx = (cx - fw / 2).clamp(min_x, max_x);

        let fy_desejado = if seta_acima {
            let cy_des = seta_base_y.saturating_sub(dist_faixa);
            (cy_des - fh / 2).min(seta_base_y - folga_seta_faixa - fh)
        } else {
            let cy_des = seta_base_y.saturating_add(dist_faixa);
            (cy_des - fh / 2).max(seta_base_y + folga_seta_faixa)
        };
        let min_y = monitor.top.saturating_add(margem_mon);
        let max_y = monitor
            .bottom
            .saturating_sub(margem_mon)
            .saturating_sub(fh)
            .max(min_y);
        let fy = fy_desejado.clamp(min_y, max_y);

        RetanguloPx {
            x: fx,
            y: fy,
            largura: fw,
            altura: fh,
        }
    });

    let borda = (6.0 * s).ceil() as i32;
    let asa = (10.0 * s).ceil() as i32;
    let caixa_bounds = retangulo_de_extremos(
        caixa.0.saturating_sub(borda),
        caixa.1.saturating_sub(borda),
        caixa.2.saturating_add(borda),
        caixa.3.saturating_add(borda),
    );
    let seta_bounds = retangulo_de_extremos(
        cx.saturating_sub(asa),
        seta_base_y.min(seta_tip_y).saturating_sub(borda),
        cx.saturating_add(asa),
        seta_base_y.max(seta_tip_y).saturating_add(borda),
    );
    let mut bounds = unir_retangulos(Some(caixa_bounds), Some(seta_bounds)).unwrap_or(caixa_bounds);
    if let Some(f) = faixa {
        bounds = unir_retangulos(Some(bounds), Some(f)).unwrap_or(bounds);
    }

    LayoutCaixa {
        caixa,
        seta_acima,
        seta_cx: cx,
        seta_base_y,
        seta_tip_y,
        faixa,
        bounds,
    }
}

/// Calcula o layout completo de `show_target`, mantendo o rótulo inteiro dentro de `monitor`.
pub fn calcular_layout_alvo(
    screen_px: (i32, i32),
    tamanho_rotulo: Option<(i32, i32)>,
    monitor: MonitorRect,
    scale: f32,
) -> LayoutAlvo {
    let s = scale.max(1.0);
    let (cx, cy) = (coord(screen_px.0), coord(screen_px.1));
    let raio_max = (29.0 * s).ceil() as i32;
    let anel_bounds = retangulo_de_extremos(
        cx.saturating_sub(raio_max),
        cy.saturating_sub(raio_max),
        cx.saturating_add(raio_max),
        cy.saturating_add(raio_max),
    );

    let margem = px_i32(12.0, s);
    let rotulo = tamanho_rotulo.map(|(rw, rh)| {
        let rw = rw.clamp(1, monitor.largura().max(1));
        let rh = rh.clamp(1, monitor.altura().max(1));
        let min_x = monitor.left.saturating_add(margem);
        let max_x = monitor
            .right
            .saturating_sub(margem)
            .saturating_sub(rw)
            .max(min_x);
        let rx = cx.saturating_add(px_i32(30.0, s)).clamp(min_x, max_x);

        let min_y = monitor.top.saturating_add(margem);
        let max_y = monitor
            .bottom
            .saturating_sub(margem)
            .saturating_sub(rh)
            .max(min_y);
        let ry = cy
            .saturating_sub(px_i32(30.0, s))
            .saturating_sub(rh / 2)
            .clamp(min_y, max_y);

        RetanguloPx {
            x: rx,
            y: ry,
            largura: rw,
            altura: rh,
        }
    });

    let bounds = unir_retangulos(Some(anel_bounds), rotulo).unwrap_or(anel_bounds);
    LayoutAlvo {
        cx,
        cy,
        rotulo,
        bounds,
    }
}

// --------------------------------------------------------------------------- Fila de pedidos pura

/// Pedido enfileirado pelo motor para a thread da interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PedidoPuro {
    ShowScope {
        rect: (i32, i32, i32, i32),
        mostrar: bool,
    },
    ShowTarget {
        ponto: (i32, i32),
        label: String,
    },
    ShowHighlightBox {
        rect: (i32, i32, i32, i32),
        instruction: String,
    },
    Follow {
        x: i32,
        y: i32,
    },
    Ripple {
        x: i32,
        y: i32,
    },
    HideCursor,
    HideForCapture,
    RestoreAfterCapture,
    Clear,
}

#[derive(Default)]
struct SinalEspera {
    concluido: Mutex<bool>,
    cv: Condvar,
}

impl SinalEspera {
    fn concluir(&self) {
        let mut guard = self.concluido.lock().unwrap_or_else(|e| e.into_inner());
        *guard = true;
        self.cv.notify_all();
    }

    fn esperar(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut guard = self.concluido.lock().unwrap_or_else(|e| e.into_inner());
        while !*guard {
            let Some(restante) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (novo, res) = self
                .cv
                .wait_timeout(guard, restante)
                .unwrap_or_else(|e| e.into_inner());
            guard = novo;
            if res.timed_out() {
                break;
            }
        }
    }
}

struct ItemFila {
    pedido: PedidoPuro,
    sinal: Option<Arc<SinalEspera>>,
}

/// Fila pura com coalescência de `Follow`, descarte em `Clear` e controle de aviso único.
#[derive(Default)]
pub struct FilaPedidos {
    vivo: bool,
    aviso_pendente: bool,
    itens: VecDeque<ItemFila>,
}

impl FilaPedidos {
    pub fn nova() -> Self {
        Self {
            vivo: true,
            aviso_pendente: false,
            itens: VecDeque::new(),
        }
    }

    /// Enfileira um pedido. Retorna `true` se o chamador deve acordar a thread da interface.
    pub fn enfileirar(&mut self, pedido: PedidoPuro) -> bool {
        self.enfileirar_com_sinal(pedido, None)
    }

    fn enfileirar_com_sinal(
        &mut self,
        pedido: PedidoPuro,
        sinal: Option<Arc<SinalEspera>>,
    ) -> bool {
        if !self.vivo {
            if let Some(s) = sinal {
                s.concluir();
            }
            return false;
        }
        match pedido {
            PedidoPuro::Clear => {
                // Acorda qualquer espera de captura que seria descartada pelo `clear`.
                for item in self.itens.drain(..) {
                    if let Some(s) = item.sinal {
                        s.concluir();
                    }
                }
                self.itens.push_back(ItemFila {
                    pedido: PedidoPuro::Clear,
                    sinal,
                });
            }
            PedidoPuro::Follow { x, y } => {
                if let Some(ItemFila {
                    pedido: PedidoPuro::Follow { x: px, y: py },
                    ..
                }) = self.itens.back_mut()
                {
                    *px = x;
                    *py = y;
                } else {
                    self.itens.push_back(ItemFila {
                        pedido: PedidoPuro::Follow { x, y },
                        sinal: None,
                    });
                }
            }
            outro => {
                self.itens.push_back(ItemFila {
                    pedido: outro,
                    sinal,
                });
            }
        }
        if self.aviso_pendente {
            false
        } else {
            self.aviso_pendente = true;
            true
        }
    }

    /// O aviso não chegou à interface: o próximo pedido deve tentar de novo.
    pub fn aviso_falhou(&mut self) {
        self.aviso_pendente = false;
    }

    /// Drena todos os pedidos pendentes e libera o próximo aviso.
    pub fn drenar_puros(&mut self) -> Vec<PedidoPuro> {
        self.aviso_pendente = false;
        self.itens.drain(..).map(|i| i.pedido).collect()
    }

    fn drenar(&mut self) -> Vec<ItemFila> {
        self.aviso_pendente = false;
        self.itens.drain(..).collect()
    }

    /// Fecha a fila na destruição de [`Realces`], acordando qualquer thread esperando captura.
    pub fn fechar(&mut self) {
        self.vivo = false;
        self.aviso_pendente = false;
        for item in self.itens.drain(..) {
            if let Some(s) = item.sinal {
                s.concluir();
            }
        }
    }
}

// --------------------------------------------------------------------------- Texturas do Halo

/// Cor do anel no ângulo dado (0 = direita, sentido horário), como as fatias de `halo_frame`.
fn cor_flow(angulo_rad: f32) -> [f32; 3] {
    let a = (angulo_rad + FRAC_PI_2).rem_euclid(TAU);
    let place = a / TAU * FLOW.len() as f32;
    let idx = (place.floor() as usize) % FLOW.len();
    let prox = (idx + 1) % FLOW.len();
    let t = place - place.floor();
    let c0 = FLOW[idx];
    let c1 = FLOW[prox];
    [
        f32::from(c0[0]) + (f32::from(c1[0]) - f32::from(c0[0])) * t,
        f32::from(c0[1]) + (f32::from(c1[1]) - f32::from(c0[1])) * t,
        f32::from(c0[2]) + (f32::from(c1[2]) - f32::from(c0[2])) * t,
    ]
}

fn blur_separavel(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.1 || w == 0 || h == 0 {
        return src.to_vec();
    }
    let raio = (sigma * 3.0).ceil().max(1.0) as i32;
    let inv = 1.0 / (2.0 * sigma * sigma);
    let mut k = Vec::with_capacity((2 * raio + 1) as usize);
    let mut soma = 0.0f32;
    for i in -raio..=raio {
        let v = (-(i * i) as f32 * inv).exp();
        k.push(v);
        soma += v;
    }
    for v in &mut k {
        *v /= soma;
    }

    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0f32;
            for (ki, &peso) in k.iter().enumerate() {
                let sx = x as i32 + ki as i32 - raio;
                if sx >= 0 && sx < w as i32 {
                    acc += src[row + sx as usize] * peso;
                }
            }
            tmp[row + x] = acc;
        }
    }

    let mut out = vec![0.0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = 0.0f32;
            for (ki, &peso) in k.iter().enumerate() {
                let sy = y as i32 + ki as i32 - raio;
                if sy >= 0 && sy < h as i32 {
                    acc += tmp[sy as usize * w + x] * peso;
                }
            }
            out[y * w + x] = acc;
        }
    }
    out
}

/// Gera o anel estático do halo (igual a `halo_frame(size, None)` em `overlay.py`) em BGRA pré-multiplicado.
pub fn gerar_halo_estatico_bgra(size: u32) -> Vec<u8> {
    let n = size.max(1) as usize;
    let u = n as f32 / HALO_SIZE_LOGICO as f32;
    let mid = n as f32 * 0.5;

    // O PIL desenha o traço para dentro: 17 e 15 são os raios de fora.
    let glow_hw = (7.0 * u).max(1.0) * 0.5;
    let glow_r = 17.0 * u - glow_hw;
    let ring_hw = (2.2 * u).max(1.0) * 0.5;
    let ring_r = 15.0 * u - ring_hw;

    let mut glow_src = vec![0.0f32; n * n];
    let mut ring_alpha = vec![0.0f32; n * n];

    for y in 0..n {
        let dy = y as f32 + 0.5 - mid;
        for x in 0..n {
            let dx = x as f32 + 0.5 - mid;
            let dist = dx.hypot(dy);
            let dg = (dist - glow_r).abs() - glow_hw;
            let cg = (0.5 - dg).clamp(0.0, 1.0);
            glow_src[y * n + x] = cg * (90.0 / 255.0);

            let dr = (dist - ring_r).abs() - ring_hw;
            let cr = (0.5 - dr).clamp(0.0, 1.0);
            ring_alpha[y * n + x] = cr * (235.0 / 255.0);
        }
    }

    let glow = blur_separavel(&glow_src, n, n, 4.0 * u);
    let mut out = vec![0u8; n * n * 4];

    for y in 0..n {
        let dy = y as f32 + 0.5 - mid;
        for x in 0..n {
            let dx = x as f32 + 0.5 - mid;
            let idx = y * n + x;
            let g = glow[idx];
            let r = ring_alpha[idx];
            // Equivalente a `alpha.paste(glow); alpha.paste(255, mask=ring)`.
            let a = (g * (1.0 - r) + r).clamp(0.0, 1.0);
            if a <= 0.001 {
                continue;
            }
            let [cr, cg, cb] = cor_flow(dy.atan2(dx));
            let base = idx * 4;
            out[base] = (cb * a).round().clamp(0.0, 255.0) as u8;
            out[base + 1] = (cg * a).round().clamp(0.0, 255.0) as u8;
            out[base + 2] = (cr * a).round().clamp(0.0, 255.0) as u8;
            out[base + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

// --------------------------------------------------------------------------- Controle thread-safe

struct CanalRealces {
    fila: Mutex<FilaPedidos>,
    excluded_from_capture: AtomicBool,
    /// Valor do HWND que recebe os avisos; só vale enquanto `fila.vivo`.
    hwnd_aviso: isize,
    ui_thread_id: ThreadId,
}

impl CanalRealces {
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd_aviso as *mut c_void)
    }
}

/// Alça leve (`Clone + Send + Sync`) entregue ao motor para comandar os realces de qualquer thread.
#[derive(Clone)]
pub struct ControleRealces {
    canal: Arc<CanalRealces>,
}

impl ControleRealces {
    fn enviar(&self, pedido: PedidoPuro) {
        self.enfileirar_e_avisar(pedido, None);
    }

    /// Guarda o pedido e acorda a interface. Devolve `false` se os realces já foram destruídos.
    ///
    /// O aviso sai com a fila ainda travada: `Realces::drop` fecha a fila antes de destruir as
    /// janelas, então o HWND continua sendo o nosso. Se o Windows recusar o aviso, o próximo
    /// pedido tenta de novo, em vez de os realces pararem para sempre.
    fn enfileirar_e_avisar(&self, pedido: PedidoPuro, sinal: Option<Arc<SinalEspera>>) -> bool {
        let mut fila = self.canal.fila.lock().unwrap_or_else(|e| e.into_inner());
        if fila.enfileirar_com_sinal(pedido, sinal) {
            // SAFETY: `PostMessageW` aceita qualquer thread e não espera a dona da janela.
            let aviso = unsafe {
                PostMessageW(
                    Some(self.canal.hwnd()),
                    WM_APP_REALCES,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
            if aviso.is_err() {
                fila.aviso_falhou();
            }
        }
        fila.vivo
    }

    fn enviar_e_esperar_captura(&self, pedido: PedidoPuro) {
        if self.canal.excluded_from_capture.load(Ordering::Acquire) {
            return;
        }
        let sinal = Arc::new(SinalEspera::default());
        if !self.enfileirar_e_avisar(pedido, Some(Arc::clone(&sinal))) {
            return;
        }
        if std::thread::current().id() == self.canal.ui_thread_id {
            // SAFETY: mesma thread da interface; executa o dreno agora, sem esperar por si mesma.
            unsafe {
                SendMessageW(
                    self.canal.hwnd(),
                    WM_APP_REALCES,
                    Some(WPARAM(0)),
                    Some(LPARAM(0)),
                );
            }
            return;
        }
        sinal.esperar(Duration::from_millis(TIMEOUT_CAPTURA_MS));
    }

    /// Contorno discreto em volta da janela ou região em uso.
    pub fn show_scope(&self, screen_rect: (i32, i32, i32, i32), mode: &str) {
        self.enviar(PedidoPuro::ShowScope {
            rect: screen_rect,
            mostrar: mode == "mostrar",
        });
    }

    /// Anel pulsante com rótulo curto em `screen_px`.
    pub fn show_target(&self, screen_px: (i32, i32), label: &str, _mode: &str) {
        self.enviar(PedidoPuro::ShowTarget {
            ponto: screen_px,
            label: label.to_owned(),
        });
    }

    /// Caixa destacada com seta e instrução (modo Mostrar).
    pub fn show_highlight_box(&self, screen_rect: (i32, i32, i32, i32), instruction: &str) {
        self.enviar(PedidoPuro::ShowHighlightBox {
            rect: screen_rect,
            instruction: instruction.to_owned(),
        });
    }

    /// Leva o halo do cursor até `(x, y)` em pixels físicos de tela.
    pub fn follow(&self, x: i32, y: i32) {
        self.enviar(PedidoPuro::Follow { x, y });
    }

    /// Onda de clique em `(x, y)` em pixels físicos de tela.
    pub fn ripple(&self, x: i32, y: i32) {
        self.enviar(PedidoPuro::Ripple { x, y });
    }

    /// Esconde apenas o halo do cursor.
    pub fn hide_cursor(&self) {
        self.enviar(PedidoPuro::HideCursor);
    }

    /// Esconde antes da captura quando as janelas não estão excluídas dela.
    pub fn hide_for_capture(&self) {
        self.enviar_e_esperar_captura(PedidoPuro::HideForCapture);
    }

    /// Restaura o que `hide_for_capture` escondeu.
    pub fn restore_after_capture(&self) {
        self.enviar_e_esperar_captura(PedidoPuro::RestoreAfterCapture);
    }

    /// Apaga todos os destaques e o halo imediatamente.
    pub fn clear(&self) {
        self.enviar(PedidoPuro::Clear);
    }
}

// --------------------------------------------------------------------------- Janelas Win32 & Cena

fn cor_ui([r, g, b, a]: [u8; 4]) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}

fn cor_d2d([r, g, b, a]: [u8; 4]) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

/// Folga em volta da seta para o arredondado da base.
fn margem_seta(s: f32) -> f32 {
    (5.0 * s).ceil()
}

fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { x, y, z: 0.0 }
}

/// Consulta `SPI_GETCLIENTAREAANIMATION` no Windows: retorna `true` quando movimento reduzido está ativo.
pub fn movimento_reduzido_sistema() -> bool {
    let mut anim = BOOL(1);
    // SAFETY: consulta booleano do sistema sobre animações de área cliente.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut anim as *mut BOOL as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && !anim.as_bool()
}

fn obter_monitor_em_ponto(ponto: POINT) -> (MonitorRect, f32) {
    // SAFETY: `MONITOR_DEFAULTTONEAREST` sempre retorna um handle válido.
    let monitor = unsafe { MonitorFromPoint(ponto, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info.cbSize` preenchido corretamente.
    let rect = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcMonitor;
        MonitorRect {
            left,
            top,
            right,
            bottom,
        }
    } else {
        MonitorRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        }
    };

    let mut dpi_x = DPI_BASE;
    let mut dpi_y = DPI_BASE;
    // SAFETY: `monitor` é um `HMONITOR` válido.
    let scale = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x > 0
    {
        escala_de_dpi(dpi_x)
    } else {
        1.0
    };
    (rect, scale)
}

struct ClasseJanela {
    nome: PCWSTR,
    instancia: HINSTANCE,
}

impl ClasseJanela {
    fn registrar(nome: PCWSTR, instancia: HINSTANCE, wndproc: WNDPROC) -> Result<Self, Error> {
        let classe = WNDCLASSW {
            hInstance: instancia,
            lpszClassName: nome,
            lpfnWndProc: wndproc,
            ..Default::default()
        };
        // SAFETY: `classe` tem ponteiros estáticos válidos e wndproc com ABI system.
        let atom = unsafe { RegisterClassW(&classe) };
        if atom == 0 {
            return Err(Error::from_thread());
        }
        Ok(Self { nome, instancia })
    }
}

impl Drop for ClasseJanela {
    fn drop(&mut self) {
        // SAFETY: desregistra a classe após as janelas dela serem destruídas.
        let _ = unsafe { UnregisterClassW(self.nome, Some(self.instancia)) };
    }
}

struct JanelaWin32 {
    hwnd: HWND,
}

impl JanelaWin32 {
    fn criar(classe: PCWSTR, instancia: HINSTANCE, w: i32, h: i32) -> Result<Self, Error> {
        // SAFETY: cria janela popup invisível, click-through e sem ativação nesta thread.
        let hwnd = unsafe {
            CreateWindowExW(
                ESTILO_EX_REALCE,
                classe,
                w!("Noclip Realces"),
                WS_POPUP,
                -32000,
                -32000,
                w.max(1),
                h.max(1),
                None,
                None,
                Some(instancia),
                None,
            )
        }?;
        // SAFETY: inicializa `WS_EX_LAYERED` com opacidade total para aceitar `SetWindowDisplayAffinity`.
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        }
        Ok(Self { hwnd })
    }
}

impl Drop for JanelaWin32 {
    fn drop(&mut self) {
        // SAFETY: destrói a janela se ainda válida nesta thread.
        if unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            // SAFETY: `self.hwnd` pertence a esta thread.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

/// Metade direita ou esquerda da onda.
///
/// O contorno não aceita textura, só degradê reto. Em cada metade a altura identifica o ângulo,
/// então dois degradês verticais dão exatamente as cores em volta do anel.
struct MeiaOnda {
    visual: ShapeVisual,
    geo: CompositionEllipseGeometry,
    forma: CompositionSpriteShape,
    esquerda: bool,
}

impl MeiaOnda {
    fn criar(compositor: &Compositor, esquerda: bool) -> Result<Self, Error> {
        const PARADAS: usize = 24;
        let brush = compositor.CreateLinearGradientBrush()?;
        brush.SetStartPoint(v2(0.0, 0.0))?;
        brush.SetEndPoint(v2(0.0, 1.0))?;
        let stops = brush.ColorStops()?;
        for i in 0..=PARADAS {
            let volta = i as f32 / PARADAS as f32 * PI;
            let angulo = if esquerda { -volta } else { volta } - FRAC_PI_2;
            let [r, g, b] = cor_flow(angulo).map(|c| c.round() as u8);
            stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(
                (1.0 - volta.cos()) * 0.5,
                cor_ui([r, g, b, 255]),
            )?)?;
        }
        let geo = compositor.CreateEllipseGeometry()?;
        let forma = compositor.CreateSpriteShapeWithGeometry(&geo)?;
        forma.SetStrokeBrush(&brush)?;
        let visual = compositor.CreateShapeVisual()?;
        visual.Shapes()?.Append(&forma)?;
        Ok(Self {
            visual,
            geo,
            forma,
            esquerda,
        })
    }

    fn redimensionar(&self, compositor: &Compositor, lado: f32) -> Result<(), Error> {
        let meio = lado * 0.5;
        self.visual.SetSize(v2(lado, lado))?;
        self.geo.SetCenter(v2(meio, meio))?;
        let (corte_esq, corte_dir) = if self.esquerda {
            (0.0, meio)
        } else {
            (meio, 0.0)
        };
        self.visual
            .SetClip(&compositor.CreateInsetClipWithInsets(corte_esq, 0.0, corte_dir, 0.0)?)
    }

    fn parar(&self) -> Result<(), Error> {
        self.geo.StopAnimation(h!("Radius"))?;
        self.forma.StopAnimation(h!("StrokeThickness"))
    }
}

struct CenaHalo {
    raiz: ContainerVisual,
    anel_visual: SpriteVisual,
    anel_camada: CamadaSuperficie,
    onda_visual: ContainerVisual,
    ondas: [MeiaOnda; 2],
    lado_px: u32,
    escala: f32,
}

impl CenaHalo {
    fn criar(compositor: &Compositor, gfx: &MotorGrafico, escala: f32) -> Result<Self, Error> {
        let s = escala.max(1.0);
        let lado = (HALO_SIZE_LOGICO as f32 * s).round().max(16.0) as u32;
        let lf = lado as f32;

        let raiz = compositor.CreateContainerVisual()?;
        raiz.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;

        let anel_camada = CamadaSuperficie::criar(compositor, gfx, lado, lado, true)?;
        gfx.enviar_bgra(&anel_camada, lado, lado, &gerar_halo_estatico_bgra(lado))?;
        let anel_visual = compositor.CreateSpriteVisual()?;
        anel_visual.SetSize(v2(lf, lf))?;
        anel_visual.SetBrush(&anel_camada.brush)?;
        raiz.Children()?.InsertAtTop(&anel_visual)?;

        let onda_visual = compositor.CreateContainerVisual()?;
        onda_visual.SetOpacity(0.0)?;
        let ondas = [
            MeiaOnda::criar(compositor, false)?,
            MeiaOnda::criar(compositor, true)?,
        ];
        for meia in &ondas {
            meia.redimensionar(compositor, lf)?;
            onda_visual.Children()?.InsertAtTop(&meia.visual)?;
        }
        raiz.Children()?.InsertAtTop(&onda_visual)?;

        Ok(Self {
            raiz,
            anel_visual,
            anel_camada,
            onda_visual,
            ondas,
            lado_px: lado,
            escala: s,
        })
    }

    fn garantir_escala(
        &mut self,
        compositor: &Compositor,
        gfx: &MotorGrafico,
        escala: f32,
    ) -> Result<bool, Error> {
        let s = escala.max(1.0);
        let lado = (HALO_SIZE_LOGICO as f32 * s).round().max(16.0) as u32;
        if lado == self.lado_px {
            return Ok(false);
        }
        let lf = lado as f32;
        self.anel_camada.garantir_tamanho(gfx, lado, lado)?;
        gfx.enviar_bgra(
            &self.anel_camada,
            lado,
            lado,
            &gerar_halo_estatico_bgra(lado),
        )?;
        self.anel_visual.SetSize(v2(lf, lf))?;

        for meia in &self.ondas {
            meia.redimensionar(compositor, lf)?;
        }
        self.lado_px = lado;
        self.escala = s;
        Ok(true)
    }

    fn disparar_onda(&self, compositor: &Compositor, reduzido: bool) -> Result<(), Error> {
        self.parar_onda()?;
        if reduzido {
            return Ok(());
        }
        let s = self.escala;
        let dur = timespan_segundos(ONDA_SEGUNDOS);
        let linear = compositor.CreateLinearEasingFunction()?;
        // Ease-out cúbica `1 - (1 - p)^3`, idêntica a `overlay.py`.
        let ease_out =
            compositor.CreateCubicBezierEasingFunction(v2(1.0 / 3.0, 1.0), v2(2.0 / 3.0, 1.0))?;

        let raio_anim = compositor.CreateVector2KeyFrameAnimation()?;
        // Raios de fora 15 e 41, menos meia espessura do traço em cada ponta.
        let (de, ate) = ((15.0 - 1.75) * s, (41.0 - 0.5) * s);
        raio_anim.InsertKeyFrame(0.0, v2(de, de))?;
        raio_anim.InsertKeyFrameWithEasingFunction(1.0, v2(ate, ate), &ease_out)?;
        raio_anim.SetDuration(dur)?;

        let esp_anim = compositor.CreateScalarKeyFrameAnimation()?;
        esp_anim.InsertKeyFrame(0.0, 3.5 * s)?;
        esp_anim.InsertKeyFrameWithEasingFunction(1.0, 1.0 * s, &linear)?;
        esp_anim.SetDuration(dur)?;
        for meia in &self.ondas {
            meia.geo.StartAnimation(h!("Radius"), &raio_anim)?;
            meia.forma
                .StartAnimation(h!("StrokeThickness"), &esp_anim)?;
        }

        let op_anim = compositor.CreateScalarKeyFrameAnimation()?;
        op_anim.InsertKeyFrame(0.0, 220.0 / 255.0)?;
        op_anim.InsertKeyFrameWithEasingFunction(1.0, 0.0, &linear)?;
        op_anim.SetDuration(dur)?;
        self.onda_visual.StartAnimation(h!("Opacity"), &op_anim)?;
        Ok(())
    }

    fn parar_onda(&self) -> Result<(), Error> {
        self.onda_visual.StopAnimation(h!("Opacity"))?;
        for meia in &self.ondas {
            meia.parar()?;
        }
        self.onda_visual.SetOpacity(0.0)
    }
}

struct EscopoAtivo {
    rect: (i32, i32, i32, i32),
    mostrar: bool,
    escala: f32,
    bounds: RetanguloPx,
}

struct AlvoAtivo {
    layout: LayoutAlvo,
    escala: f32,
    pill_superficie: Option<(SpriteVisual, CamadaSuperficie)>,
}

struct CaixaAtiva {
    layout: LayoutCaixa,
    escala: f32,
    pill_superficie: Option<(SpriteVisual, CamadaSuperficie)>,
    seta: (SpriteVisual, CamadaSuperficie),
}

struct EstadoRealces {
    compositor: Compositor,
    gfx: MotorGrafico,
    canal: Arc<CanalRealces>,
    hwnd_halo: HWND,
    hwnd_destaques: HWND,
    /// `None` segue o Windows, inclusive se a pessoa mudar a opção com o Noclip aberto.
    movimento_reduzido: Cell<Option<bool>>,
    escala_forcada: Option<f32>,

    cena_halo: RefCell<CenaHalo>,
    halo_visivel: Cell<bool>,
    halo_quer_mostrar: Cell<bool>,
    halo_pos: Cell<Option<(i32, i32)>>,

    _raiz_destaques: ContainerVisual,
    camada_escopo: ContainerVisual,
    camada_caixa: ContainerVisual,
    camada_alvo: ContainerVisual,
    escopo: RefCell<Option<EscopoAtivo>>,
    alvo: RefCell<Option<AlvoAtivo>>,
    caixa: RefCell<Option<CaixaAtiva>>,
    destaques_visivel: Cell<bool>,
    destaques_rect: Cell<Option<RetanguloPx>>,
    escondido_captura: Cell<bool>,
}

impl EstadoRealces {
    fn reduzido(&self) -> bool {
        self.movimento_reduzido
            .get()
            .unwrap_or_else(movimento_reduzido_sistema)
    }

    fn escala_em(&self, ponto: POINT) -> (MonitorRect, f32) {
        let (mon, esc_mon) = obter_monitor_em_ponto(ponto);
        (mon, self.escala_forcada.unwrap_or(esc_mon).max(1.0))
    }

    fn processar_fila(&self) {
        let itens = {
            let mut fila = self.canal.fila.lock().unwrap_or_else(|e| e.into_inner());
            fila.drenar()
        };
        for item in itens {
            match item.pedido {
                PedidoPuro::ShowScope { rect, mostrar } => {
                    let _ = self.aplicar_escopo(rect, mostrar);
                }
                PedidoPuro::ShowTarget { ponto, label } => {
                    let _ = self.aplicar_alvo(ponto, &label);
                }
                PedidoPuro::ShowHighlightBox { rect, instruction } => {
                    let _ = self.aplicar_caixa(rect, &instruction);
                }
                PedidoPuro::Follow { x, y } => {
                    let _ = self.aplicar_halo(x, y, false);
                }
                PedidoPuro::Ripple { x, y } => {
                    let _ = self.aplicar_halo(x, y, true);
                }
                PedidoPuro::HideCursor => {
                    self.halo_quer_mostrar.set(false);
                    self.esconder_halo();
                }
                PedidoPuro::HideForCapture => {
                    // Se a exclusão foi ligada depois do pedido, ninguém virá restaurar.
                    if !self.canal.excluded_from_capture.load(Ordering::Acquire)
                        && self.esconder_para_captura()
                    {
                        // SAFETY: espera o quadro sem os realces chegar à tela antes da foto.
                        let _ = unsafe { DwmFlush() };
                    }
                }
                PedidoPuro::RestoreAfterCapture => {
                    self.restaurar_apos_captura();
                }
                PedidoPuro::Clear => {
                    self.limpar_tudo();
                }
            }
            if let Some(s) = item.sinal {
                s.concluir();
            }
        }
    }

    fn aplicar_halo(&self, x: i32, y: i32, onda: bool) -> Result<(), Error> {
        self.halo_pos.set(Some((x, y)));
        self.halo_quer_mostrar.set(true);
        if self.escondido_captura.get() {
            return Ok(());
        }
        let (_, scale) = self.escala_em(POINT { x, y });
        let Ok(mut cena) = self.cena_halo.try_borrow_mut() else {
            return Ok(());
        };
        let mudou_tamanho = cena.garantir_escala(&self.compositor, &self.gfx, scale)?;
        let lado = cena.lado_px as i32;
        let half = lado / 2;
        if onda {
            cena.disparar_onda(&self.compositor, self.reduzido())?;
        }
        drop(cena);

        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        if !mudou_tamanho && self.halo_visivel.get() {
            flags |= SWP_NOSIZE;
        }
        // SAFETY: reposiciona a janela do halo pertencente a esta thread sem ativá-la.
        let _ = unsafe {
            SetWindowPos(
                self.hwnd_halo,
                Some(HWND_TOPMOST),
                x.saturating_sub(half),
                y.saturating_sub(half),
                lado,
                lado,
                flags,
            )
        };
        self.halo_visivel.set(true);
        Ok(())
    }

    fn esconder_halo(&self) {
        if let Ok(cena) = self.cena_halo.try_borrow() {
            let _ = cena.parar_onda();
        }
        if self.halo_visivel.replace(false) {
            // SAFETY: esconde a janela do halo pertencente a esta thread.
            let _ = unsafe { ShowWindow(self.hwnd_halo, SW_HIDE) };
        }
    }

    fn aplicar_escopo(&self, rect: (i32, i32, i32, i32), mostrar: bool) -> Result<(), Error> {
        let rect = coord_retangulo(rect);
        let cx = rect.0.saturating_add(rect.2.saturating_sub(rect.0) / 2);
        let cy = rect.1.saturating_add(rect.3.saturating_sub(rect.1) / 2);
        let (_, scale) = self.escala_em(POINT { x: cx, y: cy });
        let novo = calcular_bounds_escopo(rect, scale).map(|bounds| EscopoAtivo {
            rect,
            mostrar,
            escala: scale,
            bounds,
        });
        // O motor repete o mesmo escopo a cada passo: só anima quando muda, para não piscar.
        let entrou = novo.is_some();
        let anterior = self.escopo.replace(novo);
        let entrou = entrou && anterior.is_none_or(|a| a.rect != rect);
        self.reconstruir_destaques(entrou, false, false)
    }

    fn aplicar_alvo(&self, ponto: (i32, i32), label: &str) -> Result<(), Error> {
        let (mon, scale) = self.escala_em(POINT {
            x: ponto.0,
            y: ponto.1,
        });
        let texto = cortar_texto(label, LIMITE_ROTULO_CHARS);
        let pill = if texto.is_empty() {
            None
        } else {
            Some(
                self.criar_pill_texto(&texto, 10.0, true, false, 10.0, 6.0, 12.0, 10_000.0, scale)?,
            )
        };
        let tamanho_rotulo = pill
            .as_ref()
            .map(|(_, c)| (c.largura as i32, c.altura as i32));
        let layout = calcular_layout_alvo(ponto, tamanho_rotulo, mon, scale);
        let anterior = self.alvo.replace(Some(AlvoAtivo {
            layout,
            escala: scale,
            pill_superficie: pill,
        }));
        let entrou = anterior.is_none_or(|a| (a.layout.cx, a.layout.cy) != (layout.cx, layout.cy));
        self.reconstruir_destaques(false, false, entrou)
    }

    fn aplicar_caixa(&self, rect: (i32, i32, i32, i32), instruction: &str) -> Result<(), Error> {
        let rect = coord_retangulo(rect);
        let cx = rect.0.saturating_add(rect.2.saturating_sub(rect.0) / 2);
        let cy = rect.1.saturating_add(rect.3.saturating_sub(rect.1) / 2);
        let (mon, scale) = self.escala_em(POINT { x: cx, y: cy });
        let texto = cortar_texto(instruction, LIMITE_INSTRUCAO_CHARS);
        let pill = if texto.is_empty() {
            None
        } else {
            Some(self.criar_pill_texto(
                &texto,
                11.0,
                false,
                true,
                16.0,
                10.0,
                16.0,
                LARGURA_MAX_FAIXA_LOGICA,
                scale,
            )?)
        };
        let tamanho_faixa = pill
            .as_ref()
            .map(|(_, c)| (c.largura as i32, c.altura as i32));
        let layout = calcular_layout_caixa(rect, tamanho_faixa, mon, scale);
        let seta = self.criar_seta(&layout, scale)?;
        let anterior = self.caixa.replace(Some(CaixaAtiva {
            layout,
            escala: scale,
            pill_superficie: pill,
            seta,
        }));
        let entrou = anterior.is_none_or(|a| a.layout.caixa != layout.caixa);
        self.reconstruir_destaques(false, entrou, false)
    }

    /// Cria uma superfície pequena só do tamanho da pill de texto (fundo arredondado + borda + texto).
    #[allow(clippy::too_many_arguments)]
    fn criar_pill_texto(
        &self,
        texto: &str,
        pt: f32,
        semibold: bool,
        centralizado: bool,
        pad_x_log: f32,
        pad_y_log: f32,
        raio_log: f32,
        max_w_log: f32,
        scale: f32,
    ) -> Result<(SpriteVisual, CamadaSuperficie), Error> {
        // Tk usa pontos tipográficos (1 pt = 4/3 px em 96 DPI).
        let dpx = pt * (96.0 / 72.0) * scale;
        let max_w = (max_w_log * scale).max(20.0);
        let fmt = if centralizado {
            criar_formato_texto_quebrado(&self.gfx.dwrite, dpx, semibold, true)?
        } else {
            criar_formato_texto(&self.gfx.dwrite, dpx, semibold)?
        };
        let (layout, met) = criar_layout_texto(&self.gfx.dwrite, &fmt, texto, max_w, 2000.0)?;
        let text_w = met.widthIncludingTrailingWhitespace.ceil().max(1.0);
        let text_h = met.height.ceil().max(1.0);
        let pad_x = (pad_x_log * scale).round();
        let pad_y = (pad_y_log * scale).round();
        let borda = scale.round().max(1.0);
        let w = (text_w + 2.0 * pad_x + 2.0 * borda).ceil() as u32;
        let h = (text_h + 2.0 * pad_y + 2.0 * borda).ceil() as u32;
        let r = (raio_log * scale).min(h as f32 * 0.5);

        let camada = CamadaSuperficie::criar(&self.compositor, &self.gfx, w, h, false)?;
        // Recria layout com largura exata `text_w` para centralizar várias linhas dentro da pill.
        let (layout_desenho, _) = if centralizado {
            criar_layout_texto(&self.gfx.dwrite, &fmt, texto, text_w, text_h + 4.0)?
        } else {
            (layout, met)
        };
        self.gfx.desenhar(&camada, |dc| {
            // SAFETY: desenha dentro do `BeginDraw` ativo de `dc`.
            unsafe {
                let bg = dc.CreateSolidColorBrush(&cor_d2d(COR_BANNER_BG), None)?;
                let edge = dc.CreateSolidColorBrush(&cor_d2d(COR_BANNER_EDGE), None)?;
                let fg = dc.CreateSolidColorBrush(&cor_d2d(COR_BANNER_FG), None)?;
                let meia = borda * 0.5;
                let rr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: meia,
                        top: meia,
                        right: w as f32 - meia,
                        bottom: h as f32 - meia,
                    },
                    radiusX: r,
                    radiusY: r,
                };
                dc.FillRoundedRectangle(&rr, &bg);
                dc.DrawRoundedRectangle(&rr, &edge, borda, None);
                dc.DrawTextLayout(
                    v2(pad_x + borda, pad_y + borda),
                    &layout_desenho,
                    &fg,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
            Ok(())
        })?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetSize(v2(w as f32, h as f32))?;
        visual.SetBrush(&camada.brush)?;
        Ok((visual, camada))
    }

    /// Seta de ponta cheia, com as medidas do `create_line(arrow="last")` de `overlay.py`.
    fn criar_seta(
        &self,
        layout: &LayoutCaixa,
        s: f32,
    ) -> Result<(SpriteVisual, CamadaSuperficie), Error> {
        let margem = margem_seta(s);
        let meia = (13.0 * s).ceil();
        let comprimento = (layout.seta_base_y - layout.seta_tip_y).unsigned_abs() as f32;
        let (w, h) = (2.0 * meia, comprimento + 2.0 * margem);
        // `dir` aponta da ponta para a base.
        let (ponta, dir) = if layout.seta_acima {
            (margem + comprimento, -1.0)
        } else {
            (margem, 1.0)
        };
        let camada =
            CamadaSuperficie::criar(&self.compositor, &self.gfx, w as u32, h as u32, false)?;
        self.gfx.desenhar(&camada, |dc| {
            for (cor, largura, (pescoco, fundo, aba)) in [
                (COR_BANNER_BG, 8.0 * s, (14.0 * s, 16.0 * s, 7.0 * s)),
                (COR_ACCENT, 4.0 * s, (12.0 * s, 14.0 * s, 6.0 * s)),
            ] {
                let lado = aba + largura * 0.5;
                // SAFETY: a geometria é fechada antes de ser usada, dentro do `BeginDraw` de `dc`.
                unsafe {
                    let pincel = dc.CreateSolidColorBrush(&cor_d2d(cor), None)?;
                    let forma = self.gfx.d2d_factory.CreatePathGeometry()?;
                    let sink = forma.Open()?;
                    sink.BeginFigure(v2(meia, ponta), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(v2(meia + lado, ponta + dir * fundo));
                    sink.AddLine(v2(meia, ponta + dir * pescoco));
                    sink.AddLine(v2(meia - lado, ponta + dir * fundo));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    dc.FillGeometry(&forma, &pincel, None);
                    let base = ponta + dir * comprimento;
                    dc.DrawLine(
                        v2(meia, base),
                        v2(meia, ponta + dir * pescoco),
                        &pincel,
                        largura,
                        None,
                    );
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: v2(meia, base),
                            radiusX: largura * 0.5,
                            radiusY: largura * 0.5,
                        },
                        &pincel,
                    );
                }
            }
            Ok(())
        })?;
        let visual = self.compositor.CreateSpriteVisual()?;
        visual.SetSize(v2(w, h))?;
        visual.SetBrush(&camada.brush)?;
        Ok((visual, camada))
    }

    fn reconstruir_destaques(
        &self,
        animar_escopo: bool,
        animar_caixa: bool,
        animar_alvo: bool,
    ) -> Result<(), Error> {
        let escopo = self.escopo.borrow();
        let caixa = self.caixa.borrow();
        let alvo = self.alvo.borrow();

        let total = unir_retangulos(
            unir_retangulos(
                escopo.as_ref().map(|e| e.bounds),
                caixa.as_ref().map(|c| c.layout.bounds),
            ),
            alvo.as_ref().map(|a| a.layout.bounds),
        );

        let Some(rect) = total else {
            self.camada_escopo.Children()?.RemoveAll()?;
            self.camada_caixa.Children()?.RemoveAll()?;
            self.camada_alvo.Children()?.RemoveAll()?;
            self.destaques_rect.set(None);
            if self.destaques_visivel.replace(false) {
                // SAFETY: esconde a janela de destaques pertencente a esta thread.
                let _ = unsafe { ShowWindow(self.hwnd_destaques, SW_HIDE) };
            }
            return Ok(());
        };

        let ox = rect.x as f32;
        let oy = rect.y as f32;
        let tam = v2(rect.largura as f32, rect.altura as f32);

        self.desenhar_camada_escopo(escopo.as_ref(), ox, oy, tam, animar_escopo)?;
        self.desenhar_camada_caixa(caixa.as_ref(), ox, oy, tam, animar_caixa)?;
        self.desenhar_camada_alvo(alvo.as_ref(), ox, oy, animar_alvo)?;

        self.destaques_rect.set(Some(rect));
        if self.escondido_captura.get() {
            return Ok(());
        }

        // SAFETY: posiciona e mostra a janela de destaques exatamente no bounding box ativo.
        let _ = unsafe {
            SetWindowPos(
                self.hwnd_destaques,
                Some(HWND_TOPMOST),
                rect.x,
                rect.y,
                rect.largura,
                rect.altura,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        };
        self.destaques_visivel.set(true);
        Ok(())
    }

    fn animar_entrada_camada(&self, camada: &ContainerVisual, animar: bool) -> Result<(), Error> {
        let vis: Visual = camada.cast()?;
        vis.StopAnimation(h!("Opacity"))?;
        if animar && !self.reduzido() {
            animar_opacidade(&self.compositor, &vis, 0.0, 1.0, ENTRADA_OPACIDADE_S, 0.0)?;
        } else {
            vis.SetOpacity(1.0)?;
        }
        Ok(())
    }

    fn desenhar_camada_escopo(
        &self,
        escopo: Option<&EscopoAtivo>,
        ox: f32,
        oy: f32,
        tam: Vector2,
        animar: bool,
    ) -> Result<(), Error> {
        self.camada_escopo.Children()?.RemoveAll()?;
        let Some(e) = escopo else {
            return Ok(());
        };
        let s = e.escala;
        let x0 = (e.rect.0 as f32 + s) - ox;
        let y0 = (e.rect.1 as f32 + s) - oy;
        let w = ((e.rect.2 - e.rect.0) as f32 - 2.0 * s).max(1.0);
        let h = ((e.rect.3 - e.rect.1) as f32 - 2.0 * s).max(1.0);
        let r = (12.0 * s).min(w * 0.5).min(h * 0.5);

        let shape_vis = self.compositor.CreateShapeVisual()?;
        shape_vis.SetSize(tam)?;

        let geo_bg = self.compositor.CreateRoundedRectangleGeometry()?;
        geo_bg.SetOffset(v2(x0, y0))?;
        geo_bg.SetSize(v2(w, h))?;
        geo_bg.SetCornerRadius(v2(r, r))?;
        let forma_bg = self.compositor.CreateSpriteShapeWithGeometry(&geo_bg)?;
        forma_bg.SetStrokeBrush(
            &self
                .compositor
                .CreateColorBrushWithColor(cor_ui(COR_BANNER_BG))?,
        )?;
        forma_bg.SetStrokeThickness(5.0 * s)?;
        shape_vis.Shapes()?.Append(&forma_bg)?;

        let geo_fg = self.compositor.CreateRoundedRectangleGeometry()?;
        geo_fg.SetOffset(v2(x0, y0))?;
        geo_fg.SetSize(v2(w, h))?;
        geo_fg.SetCornerRadius(v2(r, r))?;
        let forma_fg = self.compositor.CreateSpriteShapeWithGeometry(&geo_fg)?;
        forma_fg.SetStrokeBrush(
            &self
                .compositor
                .CreateColorBrushWithColor(cor_ui(COR_ACCENT))?,
        )?;
        forma_fg.SetStrokeThickness(2.0 * s)?;
        if e.mostrar {
            let dashes = forma_fg.StrokeDashArray()?;
            dashes.Append(8.0 * s)?;
            dashes.Append(4.0 * s)?;
        }
        shape_vis.Shapes()?.Append(&forma_fg)?;

        self.camada_escopo.Children()?.InsertAtTop(&shape_vis)?;
        self.animar_entrada_camada(&self.camada_escopo, animar)
    }

    fn desenhar_camada_caixa(
        &self,
        caixa: Option<&CaixaAtiva>,
        ox: f32,
        oy: f32,
        tam: Vector2,
        animar: bool,
    ) -> Result<(), Error> {
        self.camada_caixa.Children()?.RemoveAll()?;
        let Some(c) = caixa else {
            return Ok(());
        };
        let s = c.escala;
        let l = c.layout;
        let x0 = l.caixa.0 as f32 - ox;
        let y0 = l.caixa.1 as f32 - oy;
        let w = (l.caixa.2 - l.caixa.0) as f32;
        let h = (l.caixa.3 - l.caixa.1) as f32;
        let r = (12.0 * s).min(w * 0.5).min(h * 0.5);

        let shape_vis = self.compositor.CreateShapeVisual()?;
        shape_vis.SetSize(tam)?;

        let brush_bg = self
            .compositor
            .CreateColorBrushWithColor(cor_ui(COR_BANNER_BG))?;
        let brush_fg = self
            .compositor
            .CreateColorBrushWithColor(cor_ui(COR_ACCENT))?;

        // Contorno duplo da caixa.
        for (brush, esp) in [(&brush_bg, 6.0 * s), (&brush_fg, 3.0 * s)] {
            let geo = self.compositor.CreateRoundedRectangleGeometry()?;
            geo.SetOffset(v2(x0, y0))?;
            geo.SetSize(v2(w, h))?;
            geo.SetCornerRadius(v2(r, r))?;
            let forma = self.compositor.CreateSpriteShapeWithGeometry(&geo)?;
            forma.SetStrokeBrush(brush)?;
            forma.SetStrokeThickness(esp)?;
            shape_vis.Shapes()?.Append(&forma)?;
        }

        self.camada_caixa.Children()?.InsertAtTop(&shape_vis)?;

        let (seta, camada_seta) = &c.seta;
        seta.SetOffset(v3(
            l.seta_cx as f32 - ox - (camada_seta.largura / 2) as f32,
            l.seta_base_y.min(l.seta_tip_y) as f32 - oy - margem_seta(s),
        ))?;
        self.camada_caixa.Children()?.InsertAtTop(seta)?;

        if let (Some(faixa), Some((vis, _))) = (l.faixa, &c.pill_superficie) {
            vis.SetOffset(v3(faixa.x as f32 - ox, faixa.y as f32 - oy))?;
            self.camada_caixa.Children()?.InsertAtTop(vis)?;
        }

        self.animar_entrada_camada(&self.camada_caixa, animar)
    }

    fn desenhar_camada_alvo(
        &self,
        alvo: Option<&AlvoAtivo>,
        ox: f32,
        oy: f32,
        animar: bool,
    ) -> Result<(), Error> {
        self.camada_alvo.Children()?.RemoveAll()?;
        let Some(a) = alvo else {
            return Ok(());
        };
        let s = a.escala;
        // Só do tamanho do anel: o pulso redesenha este visual inteiro a cada quadro.
        let meio = (29.0 * s).ceil();
        let (cx, cy) = (meio, meio);
        let shape_vis = self.compositor.CreateShapeVisual()?;
        shape_vis.SetSize(v2(2.0 * meio, 2.0 * meio))?;
        shape_vis.SetOffset(v3(
            a.layout.cx as f32 - ox - meio,
            a.layout.cy as f32 - oy - meio,
        ))?;

        let brush_bg = self
            .compositor
            .CreateColorBrushWithColor(cor_ui(COR_BANNER_BG))?;
        let brush_fg = self
            .compositor
            .CreateColorBrushWithColor(cor_ui(COR_ACCENT))?;

        let r_min = 16.0 * s;
        let r_max = 25.0 * s;
        let suav = self
            .compositor
            .CreateCubicBezierEasingFunction(v2(0.42, 0.0), v2(0.58, 1.0))?;

        for (brush, esp) in [(&brush_bg, 5.0 * s), (&brush_fg, 3.0 * s)] {
            let geo = self.compositor.CreateEllipseGeometry()?;
            geo.SetCenter(v2(cx, cy))?;
            geo.SetRadius(v2(r_min, r_min))?;
            if !self.reduzido() {
                let pulso = self.compositor.CreateVector2KeyFrameAnimation()?;
                pulso.InsertKeyFrame(0.0, v2(r_min, r_min))?;
                pulso.InsertKeyFrameWithEasingFunction(0.5, v2(r_max, r_max), &suav)?;
                pulso.InsertKeyFrameWithEasingFunction(1.0, v2(r_min, r_min), &suav)?;
                pulso.SetDuration(timespan_segundos(0.88))?;
                pulso.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
                geo.StartAnimation(h!("Radius"), &pulso)?;
            }
            let forma = self.compositor.CreateSpriteShapeWithGeometry(&geo)?;
            forma.SetStrokeBrush(brush)?;
            forma.SetStrokeThickness(esp)?;
            shape_vis.Shapes()?.Append(&forma)?;
        }

        // Ponto central fixo (raio 4 lógico, preenchido com ACCENT e borda BANNER_BG).
        let centro = self.compositor.CreateEllipseGeometry()?;
        centro.SetCenter(v2(cx, cy))?;
        centro.SetRadius(v2(4.0 * s, 4.0 * s))?;
        let forma_centro = self.compositor.CreateSpriteShapeWithGeometry(&centro)?;
        forma_centro.SetFillBrush(&brush_fg)?;
        forma_centro.SetStrokeBrush(&brush_bg)?;
        forma_centro.SetStrokeThickness(1.0 * s)?;
        shape_vis.Shapes()?.Append(&forma_centro)?;

        self.camada_alvo.Children()?.InsertAtTop(&shape_vis)?;

        if let (Some(rot), Some((vis, _))) = (a.layout.rotulo, &a.pill_superficie) {
            vis.SetOffset(v3(rot.x as f32 - ox, rot.y as f32 - oy))?;
            self.camada_alvo.Children()?.InsertAtTop(vis)?;
        }

        self.animar_entrada_camada(&self.camada_alvo, animar)
    }

    /// Esconde tudo e diz se havia algo na tela.
    fn esconder_para_captura(&self) -> bool {
        self.escondido_captura.set(true);
        let havia = self.halo_visivel.get() || self.destaques_visivel.get();
        self.esconder_halo();
        if self.destaques_visivel.replace(false) {
            for camada in [&self.camada_escopo, &self.camada_caixa, &self.camada_alvo] {
                // Uma entrada interrompida no meio não pode voltar pela metade.
                let _ = camada.StopAnimation(h!("Opacity"));
                let _ = camada.SetOpacity(1.0);
            }
            // SAFETY: esconde imediatamente antes da captura.
            let _ = unsafe { ShowWindow(self.hwnd_destaques, SW_HIDE) };
        }
        havia
    }

    fn restaurar_apos_captura(&self) {
        if !self.escondido_captura.replace(false) {
            return;
        }
        if self.halo_quer_mostrar.get()
            && let Some((x, y)) = self.halo_pos.get()
        {
            let _ = self.aplicar_halo(x, y, false);
        }
        if let Some(rect) = self.destaques_rect.get() {
            // SAFETY: restaura a janela de destaques na última posição sem ativá-la.
            let _ = unsafe {
                SetWindowPos(
                    self.hwnd_destaques,
                    Some(HWND_TOPMOST),
                    rect.x,
                    rect.y,
                    rect.largura,
                    rect.altura,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            };
            self.destaques_visivel.set(true);
        }
    }

    fn limpar_tudo(&self) {
        self.escondido_captura.set(false);
        self.halo_quer_mostrar.set(false);
        self.esconder_halo();
        *self.escopo.borrow_mut() = None;
        *self.alvo.borrow_mut() = None;
        *self.caixa.borrow_mut() = None;
        let _ = self.camada_escopo.StopAnimation(h!("Opacity"));
        let _ = self.camada_caixa.StopAnimation(h!("Opacity"));
        let _ = self.camada_alvo.StopAnimation(h!("Opacity"));
        let _ = self.camada_escopo.Children().and_then(|c| c.RemoveAll());
        let _ = self.camada_caixa.Children().and_then(|c| c.RemoveAll());
        let _ = self.camada_alvo.Children().and_then(|c| c.RemoveAll());
        self.destaques_rect.set(None);
        if self.destaques_visivel.replace(false) {
            // SAFETY: esconde imediatamente ao limpar.
            let _ = unsafe { ShowWindow(self.hwnd_destaques, SW_HIDE) };
        }
    }
}

/// Realces na tela (halo do cursor + destaques). Deve ser criado e destruído na thread da interface.
///
/// A ordem dos campos garante que targets de composição e estado sejam liberados antes das janelas,
/// classes e dispatcher.
pub struct Realces {
    _alvo_halo: DesktopWindowTarget,
    _alvo_destaques: DesktopWindowTarget,
    estado: Box<EstadoRealces>,
    _compositor: Compositor,
    _janela_destaques: JanelaWin32,
    _janela_halo: JanelaWin32,
    _classe_destaques: ClasseJanela,
    _classe_halo: ClasseJanela,
    _dispatcher: Option<DispatcherQueueController>,
}

impl Realces {
    /// Troca a escolha da pessoa com o programa aberto; deixa de seguir a opção do Windows.
    pub fn definir_movimento_reduzido(&self, reduzido: bool) {
        self.estado.movimento_reduzido.set(Some(reduzido));
    }

    pub fn movimento_reduzido(&self) -> bool {
        self.estado.reduzido()
    }

    /// Cria `Realces` de forma autônoma (com dispatcher, compositor e `MotorGrafico` próprios).
    pub fn criar(opcoes: OpcoesRealces) -> Result<Self, Error> {
        let dispatcher = criar_dispatcher()?;
        let compositor = Compositor::new()?;
        let gfx = MotorGrafico::criar(&compositor)?;
        Self::criar_interno(Some(dispatcher), &compositor, &gfx, opcoes)
    }

    /// Cria `Realces` reaproveitando o mesmo `Compositor` e `MotorGrafico` da cápsula,
    /// sem criar outro dispositivo de vídeo.
    pub fn criar_com_motor(
        compositor: &Compositor,
        gfx: &MotorGrafico,
        opcoes: OpcoesRealces,
    ) -> Result<Self, Error> {
        Self::criar_interno(None, compositor, gfx, opcoes)
    }

    fn criar_interno(
        dispatcher: Option<DispatcherQueueController>,
        compositor: &Compositor,
        gfx: &MotorGrafico,
        opcoes: OpcoesRealces,
    ) -> Result<Self, Error> {
        let gfx = gfx.compartilhar();
        // SAFETY: obtém o HINSTANCE do executável atual.
        let instancia: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();

        let classe_halo = ClasseJanela::registrar(CLASSE_HALO, instancia, Some(wndproc_realce))?;
        let classe_destaques =
            ClasseJanela::registrar(CLASSE_DESTAQUES, instancia, Some(wndproc_realce))?;

        let escala_inicial = opcoes
            .escala_forcada
            .unwrap_or_else(|| obter_monitor_em_ponto(POINT { x: 0, y: 0 }).1)
            .max(1.0);
        let lado_halo = (HALO_SIZE_LOGICO as f32 * escala_inicial).round().max(16.0) as i32;

        let janela_halo = JanelaWin32::criar(CLASSE_HALO, instancia, lado_halo, lado_halo)?;
        let janela_destaques = JanelaWin32::criar(CLASSE_DESTAQUES, instancia, 64, 64)?;

        let excluded = aplicar_afinidade_captura(
            janela_halo.hwnd,
            janela_destaques.hwnd,
            opcoes.excluir_captura,
        );

        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: as janelas pertencem a esta thread com `DispatcherQueue` ativo.
        let alvo_halo = unsafe { interop.CreateDesktopWindowTarget(janela_halo.hwnd, true) }?;
        // SAFETY: a janela de destaques pertence a esta thread com `DispatcherQueue` ativo.
        let alvo_destaques =
            unsafe { interop.CreateDesktopWindowTarget(janela_destaques.hwnd, true) }?;

        let cena_halo = CenaHalo::criar(compositor, &gfx, escala_inicial)?;
        alvo_halo.SetRoot(&cena_halo.raiz)?;

        let raiz_destaques = compositor.CreateContainerVisual()?;
        raiz_destaques.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        let camada_escopo = compositor.CreateContainerVisual()?;
        let camada_caixa = compositor.CreateContainerVisual()?;
        let camada_alvo = compositor.CreateContainerVisual()?;
        raiz_destaques.Children()?.InsertAtTop(&camada_escopo)?;
        raiz_destaques.Children()?.InsertAtTop(&camada_caixa)?;
        raiz_destaques.Children()?.InsertAtTop(&camada_alvo)?;
        alvo_destaques.SetRoot(&raiz_destaques)?;

        let canal = Arc::new(CanalRealces {
            fila: Mutex::new(FilaPedidos::nova()),
            excluded_from_capture: AtomicBool::new(excluded),
            hwnd_aviso: janela_destaques.hwnd.0 as isize,
            ui_thread_id: std::thread::current().id(),
        });

        let estado = Box::new(EstadoRealces {
            compositor: compositor.clone(),
            gfx,
            canal,
            hwnd_halo: janela_halo.hwnd,
            hwnd_destaques: janela_destaques.hwnd,
            movimento_reduzido: Cell::new(opcoes.movimento_reduzido),
            escala_forcada: opcoes.escala_forcada,
            cena_halo: RefCell::new(cena_halo),
            halo_visivel: Cell::new(false),
            halo_quer_mostrar: Cell::new(false),
            halo_pos: Cell::new(None),
            _raiz_destaques: raiz_destaques,
            camada_escopo,
            camada_caixa,
            camada_alvo,
            escopo: RefCell::new(None),
            alvo: RefCell::new(None),
            caixa: RefCell::new(None),
            destaques_visivel: Cell::new(false),
            destaques_rect: Cell::new(None),
            escondido_captura: Cell::new(false),
        });

        let ptr: *const EstadoRealces = &*estado;
        // SAFETY: `Box<EstadoRealces>` tem endereço estável até `Realces::drop`, onde `GWLP_USERDATA` é zerado.
        unsafe {
            SetWindowLongPtrW(janela_halo.hwnd, GWLP_USERDATA, ptr as isize);
            SetWindowLongPtrW(janela_destaques.hwnd, GWLP_USERDATA, ptr as isize);
        }

        Ok(Self {
            _alvo_halo: alvo_halo,
            _alvo_destaques: alvo_destaques,
            estado,
            _compositor: compositor.clone(),
            _janela_destaques: janela_destaques,
            _janela_halo: janela_halo,
            _classe_destaques: classe_destaques,
            _classe_halo: classe_halo,
            _dispatcher: dispatcher,
        })
    }

    /// Entrega uma alça thread-safe (`Clone + Send + Sync`) para o motor.
    pub fn controle(&self) -> ControleRealces {
        ControleRealces {
            canal: Arc::clone(&self.estado.canal),
        }
    }

    /// Verdadeiro apenas se as duas janelas aceitaram `WDA_EXCLUDEFROMCAPTURE`.
    pub fn excluded_from_capture(&self) -> bool {
        self.estado
            .canal
            .excluded_from_capture
            .load(Ordering::Acquire)
    }

    /// Liga ou desliga `WDA_EXCLUDEFROMCAPTURE` nas duas janelas sem recriá-las.
    pub fn definir_excluir_captura(&self, excluir: bool) -> bool {
        let excluded =
            aplicar_afinidade_captura(self.estado.hwnd_halo, self.estado.hwnd_destaques, excluir);
        self.estado
            .canal
            .excluded_from_capture
            .store(excluded, Ordering::Release);
        if excluded {
            // A partir daqui `restore_after_capture` não faz nada: o que estava escondido volta já.
            self.estado.restaurar_apos_captura();
        }
        excluded
    }

    /// HWND da janela do halo.
    pub fn hwnd_halo(&self) -> HWND {
        self.estado.hwnd_halo
    }

    /// HWND da janela de destaques.
    pub fn hwnd_destaques(&self) -> HWND {
        self.estado.hwnd_destaques
    }

    /// Quantas superfícies os realces já desenharam (usado em provas de custo).
    pub fn desenhos(&self) -> u32 {
        self.estado.gfx.desenhos()
    }

    /// Processa imediatamente todos os pedidos pendentes na thread da interface.
    pub fn processar_pendentes(&self) {
        self.estado.processar_fila();
    }

    /// Executa o laço de mensagens do Windows até receber `WM_QUIT` (útil em exemplos autônomos).
    pub fn executar_laco(&self) {
        let mut msg = MSG::default();
        loop {
            // SAFETY: bloqueia sem espera ativa até chegar a próxima mensagem desta thread.
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break;
            }
            // SAFETY: `msg` preenchida por `GetMessageW` nesta thread.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Realces {
    fn drop(&mut self) {
        {
            let mut fila = self
                .estado
                .canal
                .fila
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            fila.fechar();
        }
        self.estado.limpar_tudo();
        // SAFETY: zera `GWLP_USERDATA` antes de destruir as janelas para o wndproc nunca ler memória liberada.
        unsafe {
            if IsWindow(Some(self.estado.hwnd_halo)).as_bool() {
                SetWindowLongPtrW(self.estado.hwnd_halo, GWLP_USERDATA, 0);
            }
            if IsWindow(Some(self.estado.hwnd_destaques)).as_bool() {
                SetWindowLongPtrW(self.estado.hwnd_destaques, GWLP_USERDATA, 0);
            }
        }
    }
}

fn aplicar_afinidade_captura(hwnd_halo: HWND, hwnd_destaques: HWND, excluir: bool) -> bool {
    let afinidade = if excluir {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: ambos os HWNDs pertencem a esta thread.
    let ok_halo = unsafe { SetWindowDisplayAffinity(hwnd_halo, afinidade) }.is_ok();
    // SAFETY: ambos os HWNDs pertencem a esta thread.
    let ok_destaques = unsafe { SetWindowDisplayAffinity(hwnd_destaques, afinidade) }.is_ok();
    excluir && ok_halo && ok_destaques
}

fn criar_dispatcher() -> Result<DispatcherQueueController, Error> {
    let opcoes = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_STA,
    };
    // SAFETY: `opcoes.dwSize` corresponde ao tamanho exato de `DispatcherQueueOptions`.
    unsafe { CreateDispatcherQueueController(opcoes) }
}

extern "system" fn wndproc_realce(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_APP_REALCES => {
            // SAFETY: lê `GWLP_USERDATA` na thread dona da janela.
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const EstadoRealces;
            if !ptr.is_null() {
                // SAFETY: enquanto `GWLP_USERDATA != 0`, o `Box<EstadoRealces>` está vivo nesta thread.
                let estado = unsafe { &*ptr };
                estado.processar_fila();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    // SAFETY: repassa mensagens não tratadas ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[test]
fn integracao_realces() {
    let c = crate::janela::Capsula::criar_com_opcoes(Default::default()).unwrap();
    let r = c.criar_realces(OpcoesRealces::default()).unwrap();
    for valor in [true, false, true] {
        r.definir_movimento_reduzido(valor);
        assert_eq!(r.estado.reduzido(), valor);
    }
}
