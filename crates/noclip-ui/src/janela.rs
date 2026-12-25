use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use noclip_core::{
    capsula::{Area, Machine, is_entry_view},
    contrato::View,
};
use windows::{
    Foundation::Numerics::Vector2,
    System::DispatcherQueueController,
    UI::Composition::{Compositor, Desktop::DesktopWindowTarget},
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HRGN,
            MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
            RGN_OR, SetWindowRgn,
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
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_F1,
            },
            WindowsAndMessaging::{
                CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
                GWLP_USERDATA, GetCursorPos, GetMessageW, GetWindowLongPtrW, HWND_TOPMOST,
                IDC_ARROW, IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IsWindow, KillTimer, LWA_ALPHA,
                LoadCursorW, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
                PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT,
                RegisterClassW, SPI_GETCLIENTAREAANIMATION, SW_HIDE, SW_SHOWNOACTIVATE,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                SetCursor, SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity,
                SetWindowLongPtrW, SetWindowPos, ShowWindow, SystemParametersInfoW,
                TranslateMessage, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
                WINDOW_DISPLAY_AFFINITY, WINDOW_EX_STYLE, WM_APP, WM_CAPTURECHANGED, WM_CLOSE,
                WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_GETOBJECT,
                WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP,
                WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER,
                WNDCLASSW, WNDPROC, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
            },
        },
    },
    core::{Error, Interface, PCWSTR, w},
};

use crate::{
    animacao::{MOLA_ALTURA_DAMPING, MOLA_LARGURA_DAMPING, MOLA_TAMANHO_RESPONSE, Spring},
    campo::Campo,
    cena::{CenaCapsula, SURFACE_H_LOGICO, SURFACE_W_LOGICO, TOP_LOGICO},
    leitor::{LeitorCapsula, Moldura, WM_APP_LEITOR_ACIONAR, pede_raiz, responder, tem_cliente},
    realces::{OpcoesRealces, Realces},
    vistas::{Disposicao, ENTRY_PLACEHOLDER, ENTRY_REPLY_PLACEHOLDER},
};

pub use crate::campo::EventoCampo;

/// Nome textual da classe da janela de desenho.
pub const NOME_CLASSE_DESENHO: &str = "Noclip_Desenho";
/// Nome textual da classe da janela de entrada.
pub const NOME_CLASSE_ENTRADA: &str = "Noclip_Entrada";

/// Classe da janela de desenho da cápsula.
pub const CLASSE_DESENHO: PCWSTR = w!("Noclip_Desenho");
/// Classe da janela invisível de entrada da cápsula.
pub const CLASSE_ENTRADA: PCWSTR = w!("Noclip_Entrada");

/// Bits de estilos estendidos esperados na janela de desenho.
pub const ESTILO_EX_DESENHO_BITS: u32 = WS_EX_NOREDIRECTIONBITMAP.0
    | WS_EX_LAYERED.0
    | WS_EX_TRANSPARENT.0
    | WS_EX_TOPMOST.0
    | WS_EX_TOOLWINDOW.0
    | WS_EX_NOACTIVATE.0;

/// Bits de estilos estendidos esperados na janela de entrada.
pub const ESTILO_EX_ENTRADA_BITS: u32 =
    WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0;

/// Estilos estendidos esperados na janela de desenho.
pub const ESTILO_EX_DESENHO: WINDOW_EX_STYLE = WINDOW_EX_STYLE(ESTILO_EX_DESENHO_BITS);

/// Estilos estendidos esperados na janela de entrada.
pub const ESTILO_EX_ENTRADA: WINDOW_EX_STYLE = WINDOW_EX_STYLE(ESTILO_EX_ENTRADA_BITS);

const DPI_BASE: u32 = 96;
const ID_TIMER_CALLBACK: usize = 101;
const ID_TIMER_CAMPO: usize = 103;
/// Intervalo de acompanhamento da mola até o campo ficar opaco.
const INTERVALO_MOLA_CAMPO_MS: u32 = 16;
const LIMIAR_ARRASTE_PX: i32 = 5;
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Retângulo em pixels físicos de tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetanguloPx {
    pub x: i32,
    pub y: i32,
    pub largura: i32,
    pub altura: i32,
}

/// Área útil de um monitor em pixels físicos.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaUtil {
    pub esquerda: i32,
    pub topo: i32,
    pub direita: i32,
    pub base: i32,
}

impl AreaUtil {
    pub const fn largura(self) -> i32 {
        self.direita - self.esquerda
    }

    pub const fn altura(self) -> i32 {
        self.base - self.topo
    }
}

/// Onde ficam as duas janelas. `entrada` é o lugar da ilha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeometriaCapsula {
    pub desenho: RetanguloPx,
    pub entrada: RetanguloPx,
}

/// Opções de criação da cápsula (usadas por exemplos e testes; `Capsula::criar` usa os padrões seguros).
#[derive(Debug, Clone)]
pub struct OpcoesCapsula {
    pub msg_mostrar: u32,
    pub id_atalho: i32,
    /// `true` por padrão (`WDA_EXCLUDEFROMCAPTURE`). Só pode ser desligado pelo exemplo `--em-prints`.
    pub excluir_captura: bool,
    pub dpi_forcado: Option<u32>,
    /// Âncora opcional, em pixels de tela: o meio da ilha e a altura que diz em que monitor ela fica.
    pub posicao_inicial: Option<(i32, i32)>,
    /// Se clicar em `Area::Entry` pede foco de verdade ao campo (`false` só em testes).
    pub foco_no_clique_campo: bool,
    /// O que mostrar ao abrir.
    pub maquina: Machine,
}

impl Default for OpcoesCapsula {
    fn default() -> Self {
        let mut maquina = Machine::default();
        maquina.connected = true;
        maquina.idle();
        Self {
            msg_mostrar: 0,
            id_atalho: 0,
            excluir_captura: true,
            dpi_forcado: None,
            posicao_inicial: None,
            foco_no_clique_campo: true,
            maquina,
        }
    }
}

/// O que o ponteiro fez na cápsula. A janela não guarda estado de vista: quem recebe muda
/// `hover`/`press` na `Machine` e chama `atualizar`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ponteiro {
    Sobre(Option<Area>),
    Apertou(Area),
    Soltou(Area),
    Clicou(Area),
    BotaoDireito,
}

/// Converte uma medida lógica em 96 DPI (100%) para pixels físicos no `dpi` informado.
pub const fn escalar_px(valor_96: i32, dpi: u32) -> i32 {
    let dpi_efetivo = if dpi == 0 { DPI_BASE } else { dpi };
    let produto = valor_96 as i64 * dpi_efetivo as i64;
    if produto >= 0 {
        ((produto + (DPI_BASE as i64 / 2)) / DPI_BASE as i64) as i32
    } else {
        ((produto - (DPI_BASE as i64 / 2)) / DPI_BASE as i64) as i32
    }
}

/// Encosta a ilha no topo da área útil, com o meio em `cx`. `sobra` é quanto o satélite do agente
/// passa da borda direita: ele também precisa caber na tela.
pub fn calcular_geometria(
    area: AreaUtil,
    dpi: u32,
    (w, h): (i32, i32),
    sobra: i32,
    cx: i32,
) -> GeometriaCapsula {
    let surf_w = escalar_px(SURFACE_W_LOGICO, dpi);
    let max_x = (area.direita - w - sobra).max(area.esquerda);
    let x = (cx - w / 2).clamp(area.esquerda, max_x);
    let y = area.topo;
    GeometriaCapsula {
        desenho: RetanguloPx {
            x: x - (surf_w - w) / 2,
            y: y - escalar_px(TOP_LOGICO, dpi),
            largura: surf_w,
            altura: escalar_px(SURFACE_H_LOGICO, dpi),
        },
        entrada: RetanguloPx {
            x,
            y,
            largura: w,
            altura: h,
        },
    }
}

struct ClasseJanela {
    nome: PCWSTR,
    instancia: HINSTANCE,
}

impl ClasseJanela {
    fn registrar(nome: PCWSTR, instancia: HINSTANCE, wndproc: WNDPROC) -> Result<Self, Error> {
        let classe = WNDCLASSW {
            // Duplo clique no campo seleciona a palavra; nas outras áreas vale como mais um clique.
            style: CS_DBLCLKS,
            hInstance: instancia,
            lpszClassName: nome,
            lpfnWndProc: wndproc,
            ..Default::default()
        };
        // SAFETY: `classe` contém ponteiros válidos (`nome` estático e `wndproc` de ABI system).
        let atom = unsafe { RegisterClassW(&classe) };
        if atom == 0 {
            return Err(Error::from_thread());
        }
        Ok(Self { nome, instancia })
    }
}

impl Drop for ClasseJanela {
    fn drop(&mut self) {
        // SAFETY: a classe foi registrada por este struct e todas as janelas dela já foram destruídas.
        let _ = unsafe { UnregisterClassW(self.nome, Some(self.instancia)) };
    }
}

struct JanelaWin32 {
    hwnd: HWND,
}

impl JanelaWin32 {
    fn criar(
        classe: PCWSTR,
        instancia: HINSTANCE,
        estilo_ex: WINDOW_EX_STYLE,
        rect: RetanguloPx,
    ) -> Result<Self, Error> {
        // SAFETY: `classe` foi registrada previamente nesta instância; parâmetros Win32 válidos.
        let hwnd = unsafe {
            CreateWindowExW(
                estilo_ex,
                classe,
                w!("Noclip"),
                WS_POPUP,
                rect.x,
                rect.y,
                rect.largura,
                rect.altura,
                None,
                None,
                Some(instancia),
                None,
            )
        }?;
        Ok(Self { hwnd })
    }
}

impl Drop for JanelaWin32 {
    fn drop(&mut self) {
        // SAFETY: verifica se o HWND ainda existe antes de destruí-lo na mesma thread.
        if unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            // SAFETY: `self.hwnd` pertence a esta thread e ainda é válido.
            let _ = unsafe { DestroyWindow(self.hwnd) };
        }
    }
}

/// Botão esquerdo apertado sobre a cápsula.
#[derive(Debug, Clone, Copy)]
struct Aperto {
    area: Area,
    /// Ponto de tela onde apertou e a âncora naquele instante.
    inicio: POINT,
    ancora: (i32, i32),
    arrastou: bool,
}

type CallbackPonteiro = Box<dyn FnMut(&EstadoCapsula, Ponteiro)>;
type CallbackCampo = Box<dyn FnMut(&EstadoCapsula, EventoCampo)>;

const WM_APP_ACORDAR: u32 = WM_APP + 44;

/// Chama a thread da cápsula a partir de qualquer outra. Vários `acordar` seguidos viram um aviso.
#[derive(Clone)]
pub struct Acordador {
    hwnd: isize,
    pendente: Arc<AtomicBool>,
}

impl Acordador {
    pub fn acordar(&self) {
        if !self.pendente.swap(true, Ordering::AcqRel) {
            // SAFETY: mensagem sem ponteiros para a janela de entrada.
            if unsafe {
                PostMessageW(
                    Some(HWND(self.hwnd as _)),
                    WM_APP_ACORDAR,
                    WPARAM(0),
                    LPARAM(0),
                )
            }
            .is_err()
            {
                self.pendente.store(false, Ordering::Release);
            }
        }
    }
}

type CallbackTimer = Box<dyn FnMut(&EstadoCapsula)>;
type CallbackArrasto = Box<dyn FnMut(&EstadoCapsula, (i32, i32))>;
type CallbackSimples = Box<dyn FnMut(&EstadoCapsula)>;

pub struct EstadoCapsula {
    hwnd_desenho: HWND,
    hwnd_entrada: HWND,
    campo: Campo,
    msg_mostrar: u32,
    id_atalho: i32,
    foco_no_clique_campo: bool,
    dpi_forcado: Option<u32>,
    dpi_atual: Cell<u32>,
    visivel: Cell<bool>,
    geom: Cell<GeometriaCapsula>,
    /// O meio que a pessoa escolheu e a altura em que ela soltou, que diz qual é o monitor.
    ancora: Cell<(i32, i32)>,
    rastreando_saida: Cell<bool>,
    aperto: Cell<Option<Aperto>>,
    sob_o_ponteiro: Cell<Option<Area>>,
    cena: RefCell<CenaCapsula>,
    /// Onde está o satélite do agente, a partir do canto da ilha.
    satelite: Cell<Option<RetanguloPx>>,
    vista_mostrada: Cell<u64>,
    /// A pessoa já arrastou a cápsula: mudanças de tela mantêm o lugar escolhido.
    arrastada: Cell<bool>,
    foco_desejado: Cell<bool>,
    mola_largura: Cell<Spring>,
    mola_altura: Cell<Spring>,
    mola_instante: Cell<Instant>,
    timer_campo_ativo: Cell<bool>,
    fila: RefCell<VecDeque<Ponteiro>>,
    emitindo: Cell<bool>,
    on_ponteiro: RefCell<Option<CallbackPonteiro>>,
    fila_campo: RefCell<VecDeque<EventoCampo>>,
    emitindo_campo: Cell<bool>,
    on_campo: RefCell<Option<CallbackCampo>>,
    acordador: Acordador,
    /// Acordaram de novo durante o próprio atendimento.
    acordar_de_novo: Cell<bool>,
    on_acordar: RefCell<Option<CallbackTimer>>,
    on_timer: RefCell<Option<CallbackTimer>>,
    on_arrasto: RefCell<Option<CallbackArrasto>>,
    on_atalho: RefCell<Option<CallbackSimples>>,
    on_fechar: RefCell<Option<CallbackSimples>>,
    leitor: RefCell<LeitorCapsula>,
}

impl EstadoCapsula {
    /// Mostra o estado de `m`, movendo e redimensionando a janela de entrada se preciso.
    pub fn atualizar(&self, m: &Machine) {
        let Ok(mut cena) = self.cena.try_borrow_mut() else {
            return;
        };
        let mudou = cena.atualizar(m).unwrap_or(false);
        let satelite = cena.satelite_px();
        let alvo_logico = (cena.largura_logica() as f64, cena.altura_logica() as f64);
        let na_hora = cena.redimensionou_na_hora();
        drop(cena);

        if mudou {
            self.atualizar_molas_campo(alvo_logico, na_hora);
        }

        let satelite_mudou = self.satelite.replace(satelite) != satelite;
        if mudou || satelite_mudou {
            self.posicionar();
        } else {
            self.sincronizar_campo();
        }
        if self.vista_mostrada.replace(m.view_serial) != m.view_serial || mudou {
            self.rever_ponteiro();
        }
        self.atualizar_nome_campo(m.view);
        let avisar = tem_cliente();
        if avisar || self.leitor.try_borrow().is_ok_and(|l| l.em_uso()) {
            self.sincronizar_leitor(avisar);
        }
    }

    fn atualizar_nome_campo(&self, view: View) {
        if !is_entry_view(view) {
            return;
        }
        let nome = if view == View::Pergunta {
            ENTRY_REPLY_PLACEHOLDER.trim_end_matches('…')
        } else {
            ENTRY_PLACEHOLDER
        };
        self.campo.definir_nome_leitor(nome);
    }

    fn moldura_leitor(&self, disp: &Disposicao) -> Moldura {
        self.avancar_molas();
        let atual = if self.molas_perto() {
            (disp.largura, disp.altura)
        } else {
            (
                self.mola_largura.get().value as f32,
                self.mola_altura.get().value as f32,
            )
        };
        Moldura {
            entrada: self.geom.get().entrada,
            scale: self.dpi_atual.get() as f32 / DPI_BASE as f32,
            atual,
        }
    }

    /// Os avisos saem com tudo devolvido: o Windows pode pedir a cápsula de novo na mesma hora.
    fn sincronizar_leitor(&self, avisar: bool) {
        let avisos = {
            let (Ok(cena), Ok(leitor)) = (self.cena.try_borrow(), self.leitor.try_borrow()) else {
                return;
            };
            let Some(m) = cena.maquina() else {
                return;
            };
            let disp = cena.disposicao();
            leitor.sincronizar(m, disp, self.moldura_leitor(disp), avisar)
        };
        avisos.enviar();
        if self.leitor_acompanha() {
            self.manter_timer_campo(true);
        }
    }

    /// Há um leitor de tela em uso e a ilha ainda está mudando de tamanho.
    fn leitor_acompanha(&self) -> bool {
        self.visivel.get()
            && !self.molas_perto()
            && self.leitor.try_borrow().is_ok_and(|l| l.em_uso())
    }

    fn mover_leitor(&self) {
        if let (Ok(cena), Ok(leitor)) = (self.cena.try_borrow(), self.leitor.try_borrow()) {
            leitor.mover(self.moldura_leitor(cena.disposicao()));
        }
    }

    fn ao_getobject_entrada(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if !pede_raiz(lparam) {
            return None;
        }
        self.sincronizar_leitor(false);
        let raiz = self.leitor.try_borrow().ok()?.raiz()?;
        Some(responder(self.hwnd_entrada, wparam, lparam, &raiz))
    }

    fn ao_getobject_desenho(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if !pede_raiz(lparam) {
            return None;
        }
        let desenho = self.leitor.try_borrow_mut().ok()?.desenho()?;
        Some(responder(self.hwnd_desenho, wparam, lparam, &desenho))
    }

    fn ao_acionar_leitor(&self, wparam: WPARAM, lparam: LPARAM) {
        let area = self
            .leitor
            .try_borrow()
            .ok()
            .and_then(|l| l.area_pedida(wparam, lparam));
        if area == Some(Area::Mic) {
            self.emitir(Ponteiro::Apertou(Area::Mic));
            self.emitir(Ponteiro::Soltou(Area::Mic));
        } else if let Some(area) = area {
            self.emitir(Ponteiro::Clicou(area));
        }
    }

    fn desconectar_leitor(&self) {
        if let Ok(mut leitor) = self.leitor.try_borrow_mut() {
            leitor.desconectar();
        }
    }

    pub fn texto_do_campo(&self) -> String {
        self.campo.texto()
    }

    pub fn definir_texto_do_campo(&self, valor: &str) {
        self.campo.definir_texto(valor);
    }

    pub fn limpar_campo(&self) {
        self.campo.limpar();
    }

    pub fn pedir_foco(&self) {
        self.foco_desejado.set(true);
        self.sincronizar_campo();
    }

    pub fn devolver_foco(&self) {
        self.foco_desejado.set(false);
        self.campo.devolver_foco();
    }

    pub fn campo_com_foco(&self) -> bool {
        self.campo.tem_foco()
    }

    /// Tira a cápsula dos prints ou a devolve a eles, sem recriar as janelas.
    ///
    /// Devolve `false` se o Windows recusar.
    pub fn definir_excluir_captura(&self, excluir: bool) -> bool {
        self.definir_excluir_captura_com(excluir, |hwnd, afinidade| {
            // SAFETY: todos os HWNDs pertencem a esta thread.
            unsafe { SetWindowDisplayAffinity(hwnd, afinidade) }
        })
    }

    /// Variante com injeção da chamada de afinidade (usada em testes para simular recusa do Windows).
    pub fn definir_excluir_captura_com(
        &self,
        excluir: bool,
        mut aplicar_afinidade: impl FnMut(HWND, WINDOW_DISPLAY_AFFINITY) -> Result<(), Error>,
    ) -> bool {
        let afinidade = if excluir {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        let mut ok = true;
        for hwnd in [self.hwnd_desenho, self.hwnd_entrada, self.campo.hwnd()] {
            ok &= aplicar_afinidade(hwnd, afinidade).is_ok();
        }
        ok
    }

    pub fn ancora(&self) -> (i32, i32) {
        self.ancora_atual()
    }

    pub fn esta_visivel(&self) -> bool {
        self.visivel.get()
    }

    pub fn agendar_timer(&self, intervalo_ms: u32) {
        let ms = intervalo_ms.max(1);
        // SAFETY: `hwnd_entrada` pertence a esta thread.
        unsafe {
            SetTimer(Some(self.hwnd_entrada), ID_TIMER_CALLBACK, ms, None);
        }
    }

    pub fn cancelar_timer(&self) {
        // SAFETY: `hwnd_entrada` pertence a esta thread.
        let _ = unsafe { KillTimer(Some(self.hwnd_entrada), ID_TIMER_CALLBACK) };
    }

    pub fn encerrar(&self) {
        // SAFETY: encerra o laço de mensagens da thread atual com código 0.
        unsafe { PostQuitMessage(0) };
    }

    pub fn mostrar(&self) {
        // SAFETY: ambos os HWNDs pertencem a esta thread; `SW_SHOWNOACTIVATE` nunca rouba o foco.
        unsafe {
            let _ = ShowWindow(self.hwnd_desenho, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(self.hwnd_entrada, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                self.hwnd_desenho,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = SetWindowPos(
                self.hwnd_entrada,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        self.visivel.set(true);
        self.sincronizar_campo();
    }

    fn esconder(&self) {
        self.manter_timer_campo(false);
        self.foco_desejado.set(false);
        self.campo.esconder();
        // SAFETY: ambos os HWNDs pertencem a esta thread.
        unsafe {
            let _ = ShowWindow(self.hwnd_entrada, SW_HIDE);
            let _ = ShowWindow(self.hwnd_desenho, SW_HIDE);
        }
        self.visivel.set(false);
    }

    pub fn alternar_visibilidade(&self) {
        if self.visivel.get() {
            self.esconder();
        } else {
            self.mostrar();
        }
    }

    /// Da âncora e do tamanho natural para a posição das duas janelas.
    fn posicionar(&self) {
        let (cx, topo) = self.ancora.get();
        let (area, dpi_monitor) = obter_monitor_em_ponto(POINT { x: cx, y: topo });
        let dpi = self.dpi_forcado.unwrap_or(dpi_monitor);
        if dpi != self.dpi_atual.get() {
            self.dpi_atual.set(dpi);
            if let Ok(mut cena) = self.cena.try_borrow_mut() {
                let _ = cena.atualizar_escala(dpi as f32 / DPI_BASE as f32);
            }
            self.campo.atualizar_escala(dpi);
        }
        let Ok((tamanho, satelite)) = self
            .cena
            .try_borrow()
            .map(|c| (c.tamanho_px(), c.satelite_px()))
        else {
            return;
        };
        let geom = geometria_ancorada(area, dpi, tamanho, satelite, cx);
        self.geom.set(geom);
        self.satelite.set(satelite);
        self.recortar_entrada(satelite);
        let mut entrada = geom.entrada;
        if let Some(s) = satelite {
            entrada.largura = s.x + s.largura;
            entrada.altura = entrada.altura.max(s.altura);
        }
        for (hwnd, r) in [
            (self.hwnd_desenho, geom.desenho),
            (self.hwnd_entrada, entrada),
        ] {
            // SAFETY: reposiciona uma janela desta thread sem ativá-la; nada está emprestado.
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    r.x,
                    r.y,
                    r.largura,
                    r.altura,
                    SWP_NOACTIVATE,
                )
            };
        }
        self.sincronizar_campo();
        self.mover_leitor();
    }

    /// Com o satélite, a janela de entrada vai até o fim dele, e o clique no vão entre as duas ilhas
    /// passa para quem estiver embaixo.
    fn recortar_entrada(&self, satelite: Option<RetanguloPx>) {
        let ilha = self.geom.get().entrada;
        // SAFETY: as regiões são criadas aqui; depois de `SetWindowRgn` a junta é do Windows, e a
        // outra é apagada.
        unsafe {
            let Some(s) = satelite else {
                SetWindowRgn(self.hwnd_entrada, None, false);
                return;
            };
            let junta: HRGN = CreateRectRgn(0, 0, ilha.largura, ilha.altura);
            let outra = CreateRectRgn(s.x, s.y, s.x + s.largura, s.y + s.altura);
            CombineRgn(Some(junta), Some(junta), Some(outra), RGN_OR);
            let _ = DeleteObject(outra.into());
            if SetWindowRgn(self.hwnd_entrada, Some(junta), false) == 0 {
                let _ = DeleteObject(junta.into());
            }
        }
    }

    /// A vista mudou embaixo do ponteiro parado: sem isto o realce só mudaria no próximo movimento.
    /// O aviso vai pela fila, porque quem chamou ainda pode estar com o estado emprestado.
    fn rever_ponteiro(&self) {
        if !self.rastreando_saida.get() || self.aperto.get().is_some() {
            return;
        }
        let entrada = self.geom.get().entrada;
        let mut p = POINT::default();
        // SAFETY: `p` é válido, e `hwnd_entrada` pertence a esta thread.
        unsafe {
            if GetCursorPos(&mut p).is_err() || self.area_na_tela(p).is_none() {
                return;
            }
            let (x, y) = ((p.x - entrada.x) as u16, (p.y - entrada.y) as u16);
            let onde = LPARAM((u32::from(y) << 16 | u32::from(x)) as isize);
            let _ = PostMessageW(Some(self.hwnd_entrada), WM_MOUSEMOVE, WPARAM(0), onde);
        }
    }

    fn atualizar_molas_campo(&self, (w, h): (f64, f64), na_hora: bool) {
        if na_hora {
            self.mola_largura.set(Spring::new(
                w,
                MOLA_TAMANHO_RESPONSE,
                f64::from(MOLA_LARGURA_DAMPING),
            ));
            self.mola_altura.set(Spring::new(
                h,
                MOLA_TAMANHO_RESPONSE,
                f64::from(MOLA_ALTURA_DAMPING),
            ));
            self.mola_instante.set(Instant::now());
            return;
        }
        self.avancar_molas();
        let mut mw = self.mola_largura.get();
        let mut mh = self.mola_altura.get();
        mw.target = w;
        mh.target = h;
        self.mola_largura.set(mw);
        self.mola_altura.set(mh);
    }

    /// Quem anima é o compositor, no tempo dele: aqui só se calcula onde a ilha está agora.
    fn avancar_molas(&self) {
        let agora = Instant::now();
        let dt = agora
            .duration_since(self.mola_instante.replace(agora))
            .as_secs_f64();
        let mut mw = self.mola_largura.get();
        let mut mh = self.mola_altura.get();
        mw.step(dt);
        mh.step(dt);
        self.mola_largura.set(mw);
        self.mola_altura.set(mh);
    }

    /// Equivalente a `Motion.near` em `noclip.py`: o resto do movimento já não se percebe.
    fn molas_perto(&self) -> bool {
        let mw = self.mola_largura.get();
        let mh = self.mola_altura.get();
        (mw.target - mw.value).abs() < 2.0
            && mw.velocity.abs() < 80.0
            && (mh.target - mh.value).abs() < 2.0
            && mh.velocity.abs() < 80.0
    }

    /// Ligado enquanto a ilha muda de tamanho e o campo ou o leitor de tela dependem disso.
    fn manter_timer_campo(&self, ligado: bool) {
        if self.timer_campo_ativo.replace(ligado) == ligado {
            return;
        }
        let hwnd = Some(self.hwnd_entrada);
        // SAFETY: `hwnd_entrada` pertence a esta thread.
        unsafe {
            if ligado {
                SetTimer(hwnd, ID_TIMER_CAMPO, INTERVALO_MOLA_CAMPO_MS, None);
            } else {
                let _ = KillTimer(hwnd, ID_TIMER_CAMPO);
            }
        }
    }

    fn caixa_campo_tela(&self) -> Option<RetanguloPx> {
        let rel = self.cena.try_borrow().ok()?.caixa_campo_px()?;
        let e = self.geom.get().entrada;
        Some(RetanguloPx {
            x: e.x + rel.x,
            y: e.y + rel.y,
            largura: rel.largura,
            altura: rel.altura,
        })
    }

    fn sincronizar_campo(&self) {
        let caixa = if self.visivel.get() {
            self.caixa_campo_tela()
        } else {
            None
        };
        self.avancar_molas();
        let Some(caixa) = caixa else {
            if self.campo.esta_visivel() {
                self.foco_desejado.set(false);
            }
            self.campo.esconder();
            self.manter_timer_campo(self.leitor_acompanha());
            return;
        };

        let perto = self.molas_perto();
        let opaco = perto || (self.campo.esta_opaco() && self.campo.caixa() == Some(caixa));
        self.campo.posicionar(caixa, opaco);
        self.manter_timer_campo(!opaco || self.leitor_acompanha());
        if self.foco_desejado.replace(false) {
            self.campo.pedir_foco();
        }
    }

    fn ao_timer_campo(&self) {
        self.sincronizar_campo();
        self.mover_leitor();
    }

    fn emitir_campo(&self, evento: EventoCampo) {
        self.fila_campo.borrow_mut().push_back(evento);
        if self.emitindo_campo.replace(true) {
            return;
        }
        loop {
            let Some(ev) = self.fila_campo.borrow_mut().pop_front() else {
                break;
            };
            let callback = self.on_campo.borrow_mut().take();
            if let Some(mut f) = callback {
                f(self, ev);
                self.on_campo.borrow_mut().get_or_insert(f);
            }
        }
        self.emitindo_campo.set(false);
    }

    /// A tela mudou (resolução, escala ou monitor): fica onde a pessoa deixou, ou volta ao centro.
    fn reposicionar(&self) {
        if !self.arrastada.get() {
            self.ancora.set(ancora_padrao());
        }
        self.posicionar();
    }

    fn area_na_tela(&self, ponto: POINT) -> Option<Area> {
        let entrada = self.geom.get().entrada;
        self.cena
            .try_borrow()
            .ok()?
            .area_em((ponto.x - entrada.x) as f32, (ponto.y - entrada.y) as f32)
    }

    fn ponto_de_tela(&self, lparam: LPARAM) -> POINT {
        let entrada = self.geom.get().entrada;
        POINT {
            x: entrada.x + i32::from((lparam.0 & 0xFFFF) as i16),
            y: entrada.y + i32::from(((lparam.0 >> 16) & 0xFFFF) as i16),
        }
    }

    /// Entrega o evento sem nada emprestado; o que nascer durante a chamada entra na fila.
    fn emitir(&self, evento: Ponteiro) {
        self.fila.borrow_mut().push_back(evento);
        if self.emitindo.replace(true) {
            return;
        }
        loop {
            let Some(evento) = self.fila.borrow_mut().pop_front() else {
                break;
            };
            let callback = self.on_ponteiro.borrow_mut().take();
            if let Some(mut f) = callback {
                f(self, evento);
                self.on_ponteiro.borrow_mut().get_or_insert(f);
            }
        }
        self.emitindo.set(false);
    }

    /// Cursor de `_sync_pointer`.
    fn mostrar_cursor(&self) {
        let view = self.cena.try_borrow().map_or(View::Parado, |c| c.view());
        let forma = if self.aperto.get().is_some_and(|a| a.arrastou) {
            IDC_SIZEALL
        } else {
            match self.sob_o_ponteiro.get() {
                None => IDC_ARROW,
                Some(Area::Entry) => IDC_IBEAM,
                Some(Area::Bar)
                    if !matches!(
                        view,
                        View::Desconectado
                            | View::Parado
                            | View::Agente
                            | View::Pronto
                            | View::Trabalhando
                    ) =>
                {
                    IDC_ARROW
                }
                Some(_) => IDC_HAND,
            }
        };
        // SAFETY: carrega um cursor do sistema e o aplica à thread atual.
        unsafe {
            if let Ok(cursor) = LoadCursorW(None, forma) {
                SetCursor(Some(cursor));
            }
        }
    }

    fn sobre(&self, area: Option<Area>) {
        self.sob_o_ponteiro.set(area);
        self.emitir(Ponteiro::Sobre(area));
        self.mostrar_cursor();
    }

    fn ao_mover_mouse(&self, lparam: LPARAM) {
        let ponto = self.ponto_de_tela(lparam);
        if let Some(mut aperto) = self.aperto.get() {
            let (dx, dy) = (ponto.x - aperto.inicio.x, ponto.y - aperto.inicio.y);
            if matches!(aperto.area, Area::Bar | Area::Login)
                && (aperto.arrastou || dx.abs() + dy.abs() >= LIMIAR_ARRASTE_PX)
            {
                aperto.arrastou = true;
                self.aperto.set(Some(aperto));
                self.arrastada.set(true);
                self.ancora
                    .set((aperto.ancora.0 + dx, aperto.ancora.1 + dy));
                self.posicionar();
                self.mostrar_cursor();
                return;
            }
        } else if !self.rastreando_saida.get() {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd_entrada,
                dwHoverTime: 0,
            };
            // SAFETY: `tme` tem `cbSize` válido e `hwnd_entrada` pertence a esta thread.
            if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                self.rastreando_saida.set(true);
            }
        }
        self.sobre(self.area_na_tela(ponto));
    }

    fn ao_sair_mouse(&self) {
        self.rastreando_saida.set(false);
        if self.aperto.get().is_none() {
            self.sobre(None);
        }
    }

    fn ao_pressionar_esquerdo(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) {
        let inicio = self.ponto_de_tela(lparam);
        let Some(area) = self.area_na_tela(inicio) else {
            return;
        };
        if area == Area::Entry {
            // O `EDIT` captura o mouse ao receber o aperto: arrastar e soltar já vão direto a ele.
            self.campo
                .apertar(msg, inicio, wparam, self.foco_no_clique_campo);
            return;
        }
        self.aperto.set(Some(Aperto {
            area,
            inicio,
            ancora: self.ancora_atual(),
            arrastou: false,
        }));
        // SAFETY: captura eventos do mouse para a janela de entrada até soltar o botão.
        unsafe {
            SetCapture(self.hwnd_entrada);
        }
        self.emitir(Ponteiro::Apertou(area));
    }

    /// Meio e topo de onde a ilha está agora, já dentro da área útil.
    fn ancora_atual(&self) -> (i32, i32) {
        let entrada = self.geom.get().entrada;
        (entrada.x + entrada.largura / 2, entrada.y)
    }

    fn ao_soltar_esquerdo(&self, lparam: LPARAM) {
        let ponto = self.ponto_de_tela(lparam);
        let Some(aperto) = self.aperto.take() else {
            return;
        };
        // SAFETY: libera a captura de mouse da thread atual.
        let _ = unsafe { ReleaseCapture() };
        // Soltar fora de onde apertou desiste do clique; o microfone só usa apertar e soltar.
        let clicou = !aperto.arrastou
            && !matches!(aperto.area, Area::Mic | Area::Entry)
            && self.area_na_tela(ponto) == Some(aperto.area);
        self.emitir(Ponteiro::Soltou(aperto.area));
        if aperto.arrastou {
            let ancora = self.ancora_atual();
            let cb = self.on_arrasto.borrow_mut().take();
            if let Some(mut f) = cb {
                f(self, ancora);
                self.on_arrasto.borrow_mut().get_or_insert(f);
            }
        } else if clicou {
            self.emitir(Ponteiro::Clicou(aperto.area));
        }
        self.sobre(self.area_na_tela(ponto));
    }

    fn ao_perder_captura(&self) {
        if let Some(aperto) = self.aperto.take() {
            self.emitir(Ponteiro::Soltou(aperto.area));
            self.sobre(None);
        }
    }

    fn ao_botao_direito(&self) {
        self.emitir(Ponteiro::BotaoDireito);
    }

    fn ao_atalho_global(&self) {
        let cb = self.on_atalho.borrow_mut().take();
        if let Some(mut f) = cb {
            f(self);
            self.on_atalho.borrow_mut().get_or_insert(f);
        } else {
            self.alternar_visibilidade();
        }
    }

    fn ao_fechar_janela(&self) {
        let cb = self.on_fechar.borrow_mut().take();
        if let Some(mut f) = cb {
            f(self);
            self.on_fechar.borrow_mut().get_or_insert(f);
        }
    }

    fn disparar_timer(&self) {
        let cb = self.on_timer.borrow_mut().take();
        if let Some(mut f) = cb {
            f(self);
            self.on_timer.borrow_mut().get_or_insert(f);
        }
    }
}

/// A ilha: janela de desenho, janela de entrada e composição.
///
/// A ordem dos campos define a ordem de `Drop`: primeiro solta a composição, depois destrói as
/// janelas, desregistra as classes e por fim libera o dispatcher.
pub struct Capsula {
    _alvo: DesktopWindowTarget,
    estado: Box<EstadoCapsula>,
    _compositor: Compositor,
    _janela_entrada: JanelaWin32,
    _janela_desenho: JanelaWin32,
    _classe_entrada: ClasseJanela,
    _classe_desenho: ClasseJanela,
    _dispatcher: DispatcherQueueController,
}

impl Capsula {
    /// Cria o dispatcher, o compositor e as duas janelas da cápsula (parada, excluída de capturas).
    pub fn criar(msg_mostrar: u32, id_atalho: i32) -> Result<Self, Error> {
        Self::criar_com_opcoes(OpcoesCapsula {
            msg_mostrar,
            id_atalho,
            ..Default::default()
        })
    }

    /// Cria a cápsula com opções explícitas (vista inicial, escala forçada, posição etc.).
    pub fn criar_com_opcoes(opcoes: OpcoesCapsula) -> Result<Self, Error> {
        let dispatcher = criar_dispatcher()?;
        let compositor = Compositor::new()?;

        // SAFETY: `GetModuleHandleW(None)` retorna o módulo do executável atual.
        let instancia: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();

        let classe_desenho =
            ClasseJanela::registrar(CLASSE_DESENHO, instancia, Some(wndproc_desenho))?;
        let classe_entrada =
            ClasseJanela::registrar(CLASSE_ENTRADA, instancia, Some(wndproc_entrada))?;

        let ancora = opcoes.posicao_inicial.unwrap_or_else(ancora_padrao);
        let (area, dpi_mon) = obter_monitor_em_ponto(POINT {
            x: ancora.0,
            y: ancora.1,
        });
        let dpi = opcoes.dpi_forcado.unwrap_or(dpi_mon);
        let scale = dpi as f32 / DPI_BASE as f32;
        // A árvore do compositor nasce antes das janelas: elas já saem do tamanho certo.
        let raiz = compositor.CreateContainerVisual()?;
        raiz.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
        let cena = CenaCapsula::criar(&compositor, &raiz, &opcoes.maquina, scale)?;
        let satelite = cena.satelite_px();
        let geom = geometria_ancorada(area, dpi, cena.tamanho_px(), satelite, ancora.0);

        let janela_desenho =
            JanelaWin32::criar(CLASSE_DESENHO, instancia, ESTILO_EX_DESENHO, geom.desenho)?;
        let janela_entrada =
            JanelaWin32::criar(CLASSE_ENTRADA, instancia, ESTILO_EX_ENTRADA, geom.entrada)?;

        let mut excluido = opcoes.excluir_captura;
        // SAFETY: inicializa `WS_EX_LAYERED` com opacidade total para o Windows aceitar
        // `SetWindowDisplayAffinity` na janela de desenho, e exclui ambas as janelas da captura.
        unsafe {
            SetLayeredWindowAttributes(janela_desenho.hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            if opcoes.excluir_captura
                && (SetWindowDisplayAffinity(janela_desenho.hwnd, WDA_EXCLUDEFROMCAPTURE).is_err()
                    || SetWindowDisplayAffinity(janela_entrada.hwnd, WDA_EXCLUDEFROMCAPTURE)
                        .is_err())
            {
                excluido = false;
            }
        }

        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: `janela_desenho.hwnd` pertence a esta thread com `DispatcherQueue` ativo.
        let alvo = unsafe { interop.CreateDesktopWindowTarget(janela_desenho.hwnd, true) }?;

        alvo.SetRoot(&raiz)?;

        let campo = Campo::criar(Some(janela_entrada.hwnd), dpi, excluido)?;
        let mola_largura = Spring::new(
            cena.largura_logica() as f64,
            MOLA_TAMANHO_RESPONSE,
            f64::from(MOLA_LARGURA_DAMPING),
        );
        let mola_altura = Spring::new(
            cena.altura_logica() as f64,
            MOLA_TAMANHO_RESPONSE,
            f64::from(MOLA_ALTURA_DAMPING),
        );

        let estado = Box::new(EstadoCapsula {
            hwnd_desenho: janela_desenho.hwnd,
            hwnd_entrada: janela_entrada.hwnd,
            campo,
            msg_mostrar: opcoes.msg_mostrar,
            id_atalho: opcoes.id_atalho,
            foco_no_clique_campo: opcoes.foco_no_clique_campo,
            dpi_forcado: opcoes.dpi_forcado,
            dpi_atual: Cell::new(dpi),
            visivel: Cell::new(false),
            geom: Cell::new(geom),
            ancora: Cell::new(ancora),
            rastreando_saida: Cell::new(false),
            aperto: Cell::new(None),
            sob_o_ponteiro: Cell::new(None),
            cena: RefCell::new(cena),
            satelite: Cell::new(None),
            vista_mostrada: Cell::new(opcoes.maquina.view_serial),
            arrastada: Cell::new(opcoes.posicao_inicial.is_some()),
            foco_desejado: Cell::new(false),
            mola_largura: Cell::new(mola_largura),
            mola_altura: Cell::new(mola_altura),
            mola_instante: Cell::new(Instant::now()),
            timer_campo_ativo: Cell::new(false),
            fila: RefCell::new(VecDeque::new()),
            emitindo: Cell::new(false),
            on_ponteiro: RefCell::new(None),
            fila_campo: RefCell::new(VecDeque::new()),
            emitindo_campo: Cell::new(false),
            on_campo: RefCell::new(None),
            acordador: Acordador {
                hwnd: janela_entrada.hwnd.0 as isize,
                pendente: Arc::default(),
            },
            acordar_de_novo: Cell::new(false),
            on_acordar: RefCell::new(None),
            on_timer: RefCell::new(None),
            on_arrasto: RefCell::new(None),
            on_atalho: RefCell::new(None),
            on_fechar: RefCell::new(None),
            leitor: RefCell::new(LeitorCapsula::novo(
                janela_desenho.hwnd,
                janela_entrada.hwnd,
            )),
        });
        estado.atualizar_nome_campo(opcoes.maquina.view);
        if satelite.is_some() {
            estado.posicionar();
        }

        let ptr_estado: *const EstadoCapsula = &*estado;
        let ptr_raw = ptr_estado as usize;
        estado.campo.ao_evento(move |ev| {
            // SAFETY: `estado` permanece vivo enquanto `campo` existir; o callback é limpo em
            // `Capsula::drop` antes da liberação do `Box<EstadoCapsula>`.
            let est = unsafe { &*(ptr_raw as *const EstadoCapsula) };
            est.emitir_campo(ev);
        });
        // SAFETY: `estado` está alocado em `Box` com endereço estável até `Capsula::drop`,
        // onde `GWLP_USERDATA` é zerado antes da liberação.
        unsafe {
            SetWindowLongPtrW(janela_desenho.hwnd, GWLP_USERDATA, ptr_estado as isize);
            SetWindowLongPtrW(janela_entrada.hwnd, GWLP_USERDATA, ptr_estado as isize);
        }

        Ok(Self {
            _alvo: alvo,
            estado,
            _compositor: compositor,
            _janela_entrada: janela_entrada,
            _janela_desenho: janela_desenho,
            _classe_entrada: classe_entrada,
            _classe_desenho: classe_desenho,
            _dispatcher: dispatcher,
        })
    }

    /// Retorna o HWND da janela de entrada (usado para vincular o atalho global).
    pub fn hwnd_entrada(&self) -> HWND {
        self.estado.hwnd_entrada
    }

    /// Retorna o HWND da janela de desenho.
    pub fn hwnd_desenho(&self) -> HWND {
        self.estado.hwnd_desenho
    }

    /// Retorna a geometria atual das duas janelas em pixels físicos.
    pub fn geometria(&self) -> GeometriaCapsula {
        self.estado.geom.get()
    }

    /// Exibe a cápsula sem ativar nem roubar o foco.
    pub fn mostrar(&self) {
        self.estado.mostrar();
    }

    /// Esconde a cápsula.
    pub fn esconder(&self) {
        self.estado.esconder();
    }

    /// Mostra o estado de `m`.
    pub fn atualizar(&self, m: &Machine) {
        self.estado.atualizar(m);
    }

    /// Quantas superfícies a cena já desenhou.
    pub fn desenhos(&self) -> u32 {
        self.estado.cena.try_borrow().map_or(0, |c| c.desenhos())
    }

    /// Registra quem recebe o que o ponteiro faz.
    pub fn ao_ponteiro(&self, cb: impl FnMut(&EstadoCapsula, Ponteiro) + 'static) {
        if let Ok(mut slot) = self.estado.on_ponteiro.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    /// Registra quem recebe os eventos do campo de texto.
    pub fn ao_campo(&self, cb: impl FnMut(&EstadoCapsula, EventoCampo) + 'static) {
        if let Ok(mut slot) = self.estado.on_campo.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    /// Registra quem recebe a nova âncora ao soltar um arrasto.
    pub fn ao_soltar_arrasto(&self, cb: impl FnMut(&EstadoCapsula, (i32, i32)) + 'static) {
        if let Ok(mut slot) = self.estado.on_arrasto.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    /// Registra quem trata o atalho global (`WM_HOTKEY`).
    pub fn ao_atalho(&self, cb: impl FnMut(&EstadoCapsula) + 'static) {
        if let Ok(mut slot) = self.estado.on_atalho.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    /// Registra quem é avisado antes de encerrar por `WM_CLOSE` ou `WM_ENDSESSION`.
    pub fn ao_fechar(&self, cb: impl FnMut(&EstadoCapsula) + 'static) {
        if let Ok(mut slot) = self.estado.on_fechar.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    pub fn acordador(&self) -> Acordador {
        self.estado.acordador.clone()
    }

    /// Registra quem atende o [`Acordador`]. Registre antes de entregá-lo a outra thread.
    pub fn ao_acordar(&self, cb: impl FnMut(&EstadoCapsula) + 'static) {
        self.estado.on_acordar.replace(Some(Box::new(cb)));
    }

    /// Desenho, entrada e campo, nesta ordem.
    pub fn janelas(&self) -> Vec<isize> {
        vec![
            self.hwnd_desenho().0 as isize,
            self.hwnd_entrada().0 as isize,
            self.hwnd_campo().0 as isize,
        ]
    }

    /// Cria os realces na thread da cápsula, com o compositor e o motor gráfico dela.
    pub fn criar_realces(&self, opcoes: OpcoesRealces) -> Result<Realces, Error> {
        Realces::criar_com_motor(&self._compositor, self.estado.cena.borrow().gfx(), opcoes)
    }

    /// Segue atendendo mensagens até `pronto` ou o prazo; devolve se ficou pronto. Quem muda o que
    /// `pronto` lê, de outra thread, precisa chamar `acordar` em seguida.
    pub fn atender_ate(&self, prazo: Duration, pronto: impl Fn() -> bool) -> bool {
        let inicio = Instant::now();
        loop {
            if pronto() {
                return true;
            }
            if inicio.elapsed() >= prazo {
                return false;
            }
            let mut msg = MSG::default();
            // SAFETY: a fila pertence à thread atual e msg é gravável.
            if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message != WM_QUIT {
                    // SAFETY: mensagem retirada da fila desta thread.
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                continue;
            }
            // PeekMessageW também pode ter atendido SendMessageW.
            if pronto() {
                return true;
            }
            let restante = prazo.saturating_sub(inicio.elapsed());
            let ms = restante
                .as_nanos()
                .div_ceil(1_000_000)
                .min(u128::from(u32::MAX - 1)) as u32;
            // SAFETY: espera apenas pela fila da thread, sem handles externos.
            unsafe {
                let _ = MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }

    /// Registra o callback do timer de prazos (sem iniciar o timer ainda).
    pub fn ao_timer(&self, cb: impl FnMut(&EstadoCapsula) + 'static) {
        if let Ok(mut slot) = self.estado.on_timer.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
    }

    pub fn definir_excluir_captura(&self, excluir: bool) -> bool {
        self.estado.definir_excluir_captura(excluir)
    }

    pub fn definir_excluir_captura_com(
        &self,
        excluir: bool,
        aplicar: impl FnMut(HWND, WINDOW_DISPLAY_AFFINITY) -> Result<(), Error>,
    ) -> bool {
        self.estado.definir_excluir_captura_com(excluir, aplicar)
    }

    pub fn ancora(&self) -> (i32, i32) {
        self.estado.ancora()
    }

    pub fn texto_do_campo(&self) -> String {
        self.estado.texto_do_campo()
    }

    pub fn definir_texto_do_campo(&self, valor: &str) {
        self.estado.definir_texto_do_campo(valor);
    }

    pub fn limpar_campo(&self) {
        self.estado.limpar_campo();
    }

    pub fn pedir_foco(&self) {
        self.estado.pedir_foco();
    }

    pub fn devolver_foco(&self) {
        self.estado.devolver_foco();
    }

    pub fn campo_com_foco(&self) -> bool {
        self.estado.campo_com_foco()
    }

    pub fn campo(&self) -> &Campo {
        &self.estado.campo
    }

    pub fn hwnd_campo(&self) -> HWND {
        self.estado.campo.hwnd()
    }

    pub fn caixa_campo(&self) -> Option<RetanguloPx> {
        self.estado.caixa_campo_tela()
    }

    /// Registra um timer periódico na janela de entrada (usado pelo exemplo de demonstração).
    pub fn iniciar_timer(&self, intervalo_ms: u32, cb: impl FnMut(&EstadoCapsula) + 'static) {
        if let Ok(mut slot) = self.estado.on_timer.try_borrow_mut() {
            *slot = Some(Box::new(cb));
        }
        // SAFETY: `hwnd_entrada` pertence a esta thread; instala `WM_TIMER` com ID fixo.
        unsafe {
            SetTimer(
                Some(self.estado.hwnd_entrada),
                ID_TIMER_CALLBACK,
                intervalo_ms,
                None,
            );
        }
    }

    /// Executa o laço único de mensagens do Windows até receber `WM_QUIT`.
    pub fn executar_laco(&self) {
        let mut msg = MSG::default();
        loop {
            // SAFETY: `GetMessageW` bloqueia sem espera ativa até chegar a próxima mensagem da thread.
            let ret = unsafe { GetMessageW(&mut msg, None, 0, 0) };
            if ret.0 <= 0 {
                break;
            }
            // SAFETY: `msg` foi preenchida por `GetMessageW` nesta thread.
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Capsula {
    fn drop(&mut self) {
        self.estado.on_acordar.take();
        self.estado.campo.limpar_callback();
        if let Ok(mut slot) = self.estado.on_ponteiro.try_borrow_mut() {
            *slot = None;
        }
        if let Ok(mut slot) = self.estado.on_campo.try_borrow_mut() {
            *slot = None;
        }
        if let Ok(mut slot) = self.estado.on_timer.try_borrow_mut() {
            *slot = None;
        }
        if let Ok(mut slot) = self.estado.on_arrasto.try_borrow_mut() {
            *slot = None;
        }
        if let Ok(mut slot) = self.estado.on_atalho.try_borrow_mut() {
            *slot = None;
        }
        if let Ok(mut slot) = self.estado.on_fechar.try_borrow_mut() {
            *slot = None;
        }
        self.estado.campo.esconder();
        self.estado.desconectar_leitor();
        // SAFETY: remove timer e zera `GWLP_USERDATA` antes de qualquer destruição de janela
        // para que os wndprocs nunca acessem `self.estado` durante ou após o `Drop`.
        unsafe {
            if IsWindow(Some(self.estado.hwnd_entrada)).as_bool() {
                let _ = KillTimer(Some(self.estado.hwnd_entrada), ID_TIMER_CALLBACK);
                let _ = KillTimer(Some(self.estado.hwnd_entrada), ID_TIMER_CAMPO);
                SetWindowLongPtrW(self.estado.hwnd_entrada, GWLP_USERDATA, 0);
            }
            if IsWindow(Some(self.estado.hwnd_desenho)).as_bool() {
                SetWindowLongPtrW(self.estado.hwnd_desenho, GWLP_USERDATA, 0);
            }
        }
    }
}

/// Consulta no Windows (`SPI_GETCLIENTAREAANIMATION`) se as animações estão ativadas.
pub fn animacoes_ativadas() -> bool {
    let mut ativo = windows::core::BOOL(1);
    // SAFETY: `ativo` é um `BOOL` válido na pilha para `SPI_GETCLIENTAREAANIMATION`.
    let res = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut ativo as *mut windows::core::BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    if res.is_ok() { ativo.as_bool() } else { true }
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

/// Meio e topo do monitor principal.
fn ancora_padrao() -> (i32, i32) {
    let (area, _) = obter_monitor_principal();
    ((area.esquerda + area.direita) / 2, area.topo)
}

fn geometria_ancorada(
    area: AreaUtil,
    dpi: u32,
    (w, h): (u32, u32),
    satelite: Option<RetanguloPx>,
    cx: i32,
) -> GeometriaCapsula {
    let (w, h) = (w as i32, h as i32);
    let sobra = satelite.map_or(0, |s| (s.x + s.largura - w).max(0));
    calcular_geometria(area, dpi, (w, h), sobra, cx)
}

fn obter_monitor_principal() -> (AreaUtil, u32) {
    obter_monitor_em_ponto(POINT { x: 0, y: 0 })
}

fn obter_monitor_em_ponto(ponto: POINT) -> (AreaUtil, u32) {
    let flags = if ponto.x == 0 && ponto.y == 0 {
        MONITOR_DEFAULTTOPRIMARY
    } else {
        MONITOR_DEFAULTTONEAREST
    };
    // SAFETY: `MonitorFromPoint` com `MONITOR_DEFAULTTOPRIMARY`/`MONITOR_DEFAULTTONEAREST` sempre retorna um handle válido.
    let monitor = unsafe { MonitorFromPoint(ponto, flags) };

    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info.cbSize` está preenchido corretamente para `GetMonitorInfoW`.
    let area = if unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() } {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = info.rcWork;
        AreaUtil {
            esquerda: left,
            topo: top,
            direita: right,
            base: bottom,
        }
    } else {
        AreaUtil {
            esquerda: 0,
            topo: 0,
            direita: 1920,
            base: 1080,
        }
    };

    let mut dpi_x = DPI_BASE;
    let mut dpi_y = DPI_BASE;
    // SAFETY: `monitor` é um `HMONITOR` válido e os ponteiros de saída são válidos.
    let dpi = if unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x > 0
    {
        dpi_x
    } else {
        DPI_BASE
    };

    (area, dpi)
}

unsafe fn obter_estado<'a>(hwnd: HWND) -> Option<&'a EstadoCapsula> {
    // SAFETY: `GetWindowLongPtrW` lê o ponteiro armazenado em `GWLP_USERDATA` desta janela.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const EstadoCapsula;
    if ptr.is_null() {
        None
    } else {
        // SAFETY: enquanto `GWLP_USERDATA != 0`, o `Box<EstadoCapsula>` está vivo e só é acessado
        // por referências compartilhadas na mesma thread da interface.
        Some(unsafe { &*ptr })
    }
}

extern "system" fn wndproc_desenho(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: estamos na thread da janela; `obter_estado` retorna `None` após o `Drop` zerar o ponteiro.
    let estado = unsafe { obter_estado(hwnd) };

    if let Some(est) = estado {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_GETOBJECT => {
                if let Some(res) = est.ao_getobject_desenho(wparam, lparam) {
                    return res;
                }
            }
            WM_CLOSE | WM_DESTROY => {
                if msg == WM_CLOSE {
                    est.ao_fechar_janela();
                } else {
                    est.desconectar_leitor();
                }
                // SAFETY: encerra o laço de mensagens da thread atual com código 0.
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    est.ao_fechar_janela();
                    // SAFETY: a sessão está encerrando; sai do laço para liberar recursos no `Drop`.
                    unsafe { PostQuitMessage(0) };
                }
                return LRESULT(0);
            }
            _ => {}
        }
    } else if msg == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }

    // SAFETY: repassa mensagens não tratadas ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn wndproc_entrada(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: estamos na thread da janela; `obter_estado` retorna `None` após o `Drop` zerar o ponteiro.
    let estado = unsafe { obter_estado(hwnd) };

    if let Some(est) = estado {
        if est.msg_mostrar != 0 && msg == est.msg_mostrar {
            est.mostrar();
            return LRESULT(0);
        }

        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_GETOBJECT => {
                if let Some(res) = est.ao_getobject_entrada(wparam, lparam) {
                    return res;
                }
            }
            WM_APP_ACORDAR => {
                // Baixa a marca antes de atender: o que chegar daqui em diante manda outro aviso.
                est.acordador.pendente.swap(false, Ordering::AcqRel);
                est.acordar_de_novo.set(true);
                let cb = est.on_acordar.take();
                if let Some(mut f) = cb {
                    // O tratamento pode atender mensagens; um aviso que caia ali não se perde.
                    while est.acordar_de_novo.replace(false) {
                        f(est);
                    }
                    est.on_acordar.borrow_mut().get_or_insert(f);
                }
                return LRESULT(0);
            }
            WM_APP_LEITOR_ACIONAR => {
                est.ao_acionar_leitor(wparam, lparam);
                return LRESULT(0);
            }
            WM_HOTKEY if wparam.0 as i32 == est.id_atalho => {
                est.ao_atalho_global();
                return LRESULT(0);
            }
            WM_KEYDOWN if wparam.0 == usize::from(VK_F1.0) => {
                est.emitir_campo(EventoCampo::Diagnostico);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                est.ao_mover_mouse(lparam);
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                est.ao_sair_mouse();
                return LRESULT(0);
            }
            WM_SETCURSOR => {
                est.mostrar_cursor();
                return LRESULT(1);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                est.ao_pressionar_esquerdo(msg, wparam, lparam);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                est.ao_soltar_esquerdo(lparam);
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                est.ao_perder_captura();
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                est.ao_botao_direito();
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_TIMER_CAMPO => {
                est.ao_timer_campo();
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_TIMER_CALLBACK => {
                est.disparar_timer();
                return LRESULT(0);
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                est.reposicionar();
                return LRESULT(0);
            }
            WM_CLOSE | WM_DESTROY => {
                if msg == WM_CLOSE {
                    est.ao_fechar_janela();
                } else {
                    est.desconectar_leitor();
                }
                // SAFETY: encerra o laço de mensagens da thread atual com código 0.
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    est.ao_fechar_janela();
                    // SAFETY: a sessão está encerrando; sai do laço para liberar recursos no `Drop`.
                    unsafe { PostQuitMessage(0) };
                }
                return LRESULT(0);
            }
            _ => {}
        }
    } else if matches!(msg, WM_MOUSEACTIVATE) {
        return LRESULT(MA_NOACTIVATE as isize);
    }

    // SAFETY: repassa mensagens não tratadas ao procedimento padrão do Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::{AreaUtil, RetanguloPx, calcular_geometria, escalar_px};

    #[test]
    fn escala_100_por_cento_mantem_valores() {
        assert_eq!(escalar_px(128, 96), 128);
        assert_eq!(escalar_px(36, 96), 36);
        assert_eq!(escalar_px(10, 96), 10);
    }

    #[test]
    fn escala_125_e_150_e_200_por_cento() {
        assert_eq!(escalar_px(128, 120), 160);
        assert_eq!(escalar_px(36, 120), 45);
        assert_eq!(escalar_px(10, 120), 13);

        assert_eq!(escalar_px(128, 144), 192);
        assert_eq!(escalar_px(36, 144), 54);
        assert_eq!(escalar_px(10, 144), 15);

        assert_eq!(escalar_px(128, 192), 256);
        assert_eq!(escalar_px(36, 192), 72);
        assert_eq!(escalar_px(10, 192), 20);
    }

    #[test]
    fn escala_com_dpi_zero_usa_96() {
        assert_eq!(escalar_px(128, 0), 128);
    }

    #[test]
    fn ilha_encosta_no_topo_e_fica_no_meio() {
        let area = AreaUtil {
            esquerda: 0,
            topo: 0,
            direita: 1600,
            base: 860,
        };
        let g = calcular_geometria(area, 96, (78, 28), 0, 800);
        let entrada = RetanguloPx {
            x: 761,
            y: 0,
            largura: 78,
            altura: 28,
        };
        assert_eq!(g.entrada, entrada);
        // A superfície tem sempre o mesmo tamanho, com a ilha no meio dela.
        let desenho = RetanguloPx {
            x: 800 - 776 / 2,
            y: 0,
            largura: 776,
            altura: 440,
        };
        assert_eq!(g.desenho, desenho);
    }

    #[test]
    fn ilha_e_satelite_nao_saem_da_area_util() {
        let area = AreaUtil {
            esquerda: 60,
            topo: 40,
            direita: 1920,
            base: 1080,
        };
        let x = |sobra, cx| {
            let g = calcular_geometria(area, 144, (300, 63), sobra, cx);
            assert_eq!(g.entrada.y, 40);
            assert_eq!((g.desenho.largura, g.desenho.altura), (1164, 660));
            g.entrada.x
        };
        assert_eq!(x(0, -100), 60);
        assert_eq!(x(0, 5000), 1920 - 300);
        assert_eq!(x(400, 5000), 1920 - 700);
        assert_eq!(x(400, 1000), 850);
        // Tela menor que o conteúdo: vale a borda esquerda.
        assert_eq!(x(4000, 1000), 60);
    }
}
