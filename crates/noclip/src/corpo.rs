//! Implementações reais de `Screen`, `Hands`, `Clock` e `Decider` para a thread do motor.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use noclip_core::cancelamento::Cancelamento;
use noclip_core::config::Config;
use noclip_core::contrato::{
    Action, Area, Axis, Check, Click, Clock, Decider, DiagError, FocusInfo, Frame, Hands, Pending,
    Picture, PointInfo, Question, Rect, Screen, TabInfo, UIElement, WindowInfo,
};
use noclip_core::controle::{Controle, Input};
use noclip_core::quadro;
use noclip_ui::realces::ControleRealces;
use noclip_win::abas::{Abas, DEFAULT_TAB_MAX_MS};
use noclip_win::agente::Central;
use noclip_win::captura::Capturer;
use noclip_win::entrada::{Entrada, Passagem, SistemaEntrada, TipoClique, WindowsEntrada};
use noclip_win::ganchos::{Aviso, InputGuard};
use noclip_win::imagem::Imagens;
use noclip_win::inspecao::{AFINIDADE_EXCLUIR_CAPTURA, afinidade_captura, janela_visivel};
use noclip_win::janelas::{
    self, DEFAULT_FOCUS_TIMEOUT, SistemaJanelas, WindowManager, WindowsReal,
};
use noclip_win::mudanca::{AvisoDeTela, Marca};
use noclip_win::programas::Programas;
use noclip_win::roteador::{
    Espera, FabricaHttp, FabricaWinHttp, Promessa, Relogio, RelogioSistema, Router,
};
use noclip_win::sistema::{self, ComMtaGuard};
use noclip_win::trabalhador::Corpo;
use noclip_win::uia::{self, RealUia, UIInspector, UiaBackend};

const MAX_MARCAS: usize = 64;
const SMALL_PICTURE_MAX: (u32, u32) = (896, 640);
const SMALL_PICTURE_QUALITY: u8 = 75;
const PREVIEW_MAX_HEIGHT: u32 = 1000;
const TARGET_LABEL_CHARS: usize = 48;
const PRAZO_LEITURAS_UIA: Duration = Duration::from_secs(1);

/// Dependências entregues pela casca para montar o [`Corpo`] dentro da thread do motor.
pub struct OpcoesCorpo {
    pub config: Arc<Config>,
    pub pasta_dados: PathBuf,
    pub realces: ControleRealces,
    pub janelas_noclip: Box<dyn Fn() -> Vec<isize> + Send>,
    /// Escolhas rápidas; `None` com elas desligadas.
    pub router: Option<Arc<Router>>,
    pub agentes: Central,
    /// Vira `true` se, ao soltar o corpo, sobrou leitura presa em outro programa.
    pub leitura_presa: Arc<AtomicBool>,
}

/// Recursos ligados ao COM na thread do motor, na ordem certa de liberação.
struct RecursosTela {
    abas: Abas<<RealUia as UiaBackend>::Element>,
    uia: UIInspector<RealUia>,
    imagens: Imagens,
    leitura_presa: Arc<AtomicBool>,
    _com: ComMtaGuard,
}

impl Drop for RecursosTela {
    fn drop(&mut self) {
        if !self.uia.esperar_leituras(PRAZO_LEITURAS_UIA) {
            self.leitura_presa.store(true, Ordering::Release);
        }
    }
}

/// Monta o [`Corpo`] real na thread do motor, preparando o COM dela antes de criar WIC e UIA.
pub fn criar(opcoes: OpcoesCorpo) -> Result<Corpo, DiagError> {
    let programas = Programas::new(opcoes.pasta_dados.clone());
    montar(opcoes, programas)
}

fn montar(opcoes: OpcoesCorpo, programas: Programas) -> Result<Corpo, DiagError> {
    let com = ComMtaGuard::iniciar()?;
    let imagens = Imagens::novo()
        .map_err(|_| DiagError::new("NOCLIP-E04", "capture", "Não foi possível iniciar o WIC."))?;
    let uia = UIInspector::new((*opcoes.config).clone());
    let recursos = Rc::new(RecursosTela {
        abas: Abas::new(),
        uia,
        imagens,
        leitura_presa: opcoes.leitura_presa,
        _com: com,
    });

    let janelas_noclip: Rc<dyn Fn() -> Vec<isize>> = Rc::new(opcoes.janelas_noclip);
    let programas = Rc::new(programas);
    let controle_atual: Arc<Mutex<Option<Controle>>> = Arc::new(Mutex::new(None));

    let router = opcoes.router;

    let screen = Tela::nova(
        Arc::clone(&opcoes.config),
        Rc::clone(&recursos),
        Rc::clone(&programas),
        opcoes.realces.clone(),
        Rc::clone(&janelas_noclip),
    );
    let hands = Maos::novas(
        Arc::clone(&opcoes.config),
        opcoes.realces,
        janelas_noclip,
        Arc::clone(&controle_atual),
    );
    let clock = RelogioReal::novo();
    let decider: Option<Box<dyn Decider>> = router
        .as_ref()
        .map(|r| Box::new(Escolhedor::novo(Arc::clone(r))) as Box<dyn Decider>);

    let controle_nova = Arc::clone(&controle_atual);
    let nova_tarefa = Box::new(move |controle: &Controle| {
        *controle_nova.lock().unwrap_or_else(PoisonError::into_inner) = Some(controle.clone());
    });

    let cfg_aquecer = Arc::clone(&opcoes.config);
    let prog_aquecer = Rc::clone(&programas);
    let rec_aquecer = Rc::clone(&recursos);
    let router_aquecer = router;
    let aquecer = Box::new(move |cancel: &Cancelamento| {
        if cancel.cancelado() {
            return;
        }
        prog_aquecer.load_apps();
        if cfg_aquecer.enable_local_shortcuts
            && cfg_aquecer.enable_decisions
            && let Some(r) = router_aquecer.as_ref()
        {
            let r = Arc::clone(r);
            let _ = std::thread::Builder::new()
                .name("NoclipTLS".to_owned())
                .spawn(move || r.warm());
        }
        if cfg_aquecer.enable_uia && !cancel.cancelado() {
            let _ = rec_aquecer.uia.inspect_focused(None);
        }
    });

    Ok(Corpo {
        screen: Box::new(screen),
        hands: Box::new(hands),
        clock: Box::new(clock),
        decider,
        agentes: Some(Box::new(opcoes.agentes)),
        nova_tarefa,
        aquecer,
    })
}

// --------------------------------------------------------------------------- Tela (Screen)

trait CapturaTela {
    fn grab(&mut self, region: Rect) -> Result<Frame, DiagError>;
}

impl CapturaTela for Capturer {
    fn grab(&mut self, region: Rect) -> Result<Frame, DiagError> {
        Capturer::grab(self, region)
            .map_err(|_| DiagError::new("NOCLIP-E04", "capture", "Falha ao capturar a tela."))
    }
}

trait RealcesTela {
    fn hide_for_capture(&self);
    fn restore_after_capture(&self);
}

impl RealcesTela for ControleRealces {
    fn hide_for_capture(&self) {
        ControleRealces::hide_for_capture(self);
    }

    fn restore_after_capture(&self) {
        ControleRealces::restore_after_capture(self);
    }
}

struct RestaurarRealces<'a, R: RealcesTela>(&'a R);

impl<R: RealcesTela> Drop for RestaurarRealces<'_, R> {
    fn drop(&mut self) {
        self.0.restore_after_capture();
    }
}

fn pintar_preto(frame: &mut Frame, regiao: Rect, janela: Rect) {
    let x0 = (regiao.left.max(janela.left) - regiao.left).clamp(0, frame.width as i32) as usize;
    let y0 = (regiao.top.max(janela.top) - regiao.top).clamp(0, frame.height as i32) as usize;
    let x1 = (regiao.right.min(janela.right) - regiao.left).clamp(0, frame.width as i32) as usize;
    let y1 = (regiao.bottom.min(janela.bottom) - regiao.top).clamp(0, frame.height as i32) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let stride = frame.width as usize;
    let preto = [0u8, 0, 0, 255];
    for y in y0..y1 {
        let linha = y * stride;
        for x in x0..x1 {
            let i = (linha + x) * 4;
            frame.bgrx[i..i + 4].copy_from_slice(&preto);
        }
    }
}

struct Tela<
    C: CapturaTela = Capturer,
    R: RealcesTela = ControleRealces,
    S: SistemaJanelas = WindowsReal,
> {
    config: Arc<Config>,
    recursos: Rc<RecursosTela>,
    wm: WindowManager<S>,
    programas: Rc<Programas>,
    capturer: C,
    realces: R,
    janelas_noclip: Rc<dyn Fn() -> Vec<isize>>,
    own_pid: u32,
    aviso: Option<AvisoDeTela>,
    prox_marca: u64,
    marcas: VecDeque<(u64, Marca)>,
}

impl Tela<Capturer, ControleRealces, WindowsReal> {
    fn nova(
        config: Arc<Config>,
        recursos: Rc<RecursosTela>,
        programas: Rc<Programas>,
        realces: ControleRealces,
        janelas_noclip: Rc<dyn Fn() -> Vec<isize>>,
    ) -> Self {
        Self {
            config,
            recursos,
            wm: WindowManager::new(),
            programas,
            capturer: Capturer::new(),
            realces,
            janelas_noclip,
            own_pid: std::process::id(),
            aviso: None,
            prox_marca: 1,
            marcas: VecDeque::with_capacity(MAX_MARCAS),
        }
    }
}

impl<C: CapturaTela, R: RealcesTela, S: SistemaJanelas> Tela<C, R, S> {
    fn excluir_janelas_noclip(&self) {
        for hwnd in (self.janelas_noclip)() {
            if hwnd != 0 {
                self.wm.exclude_hwnd(hwnd);
            }
        }
    }

    fn area_capsula(&self) -> Option<Rect> {
        for hwnd in (self.janelas_noclip)() {
            if hwnd != 0
                && janela_visivel(hwnd as usize)
                && let Some(rect) = self.wm.backend().frame_rect(hwnd)
            {
                return Some(rect);
            }
        }
        None
    }

    fn mascarar_janelas_noclip(&self, frame: &mut Frame, region: Rect) {
        for hwnd in (self.janelas_noclip)() {
            if hwnd == 0 || !janela_visivel(hwnd as usize) {
                continue;
            }
            if afinidade_captura(hwnd as usize).is_ok_and(|a| a == AFINIDADE_EXCLUIR_CAPTURA) {
                continue;
            }
            if let Some(rect) = self.wm.backend().frame_rect(hwnd) {
                pintar_preto(frame, region, rect);
            }
        }
    }

    fn preparar_imagem(
        &self,
        frame: &Frame,
        elements: &[UIElement],
        region: Rect,
        max_size: (u32, u32),
        png: bool,
        qualidade: u8,
    ) -> Result<Picture, DiagError> {
        let mut img = self
            .recursos
            .imagens
            .preview(frame, max_size)
            .map_err(|_| {
                DiagError::new(
                    "NOCLIP-E04",
                    "capture",
                    "Falha ao reduzir a imagem da tela.",
                )
            })?;
        if !elements.is_empty() {
            quadro::draw_som(
                &mut img,
                elements,
                (region.left, region.top),
                Some((frame.width, frame.height)),
            );
        }
        let (mime, bytes) = if png {
            let b = self.recursos.imagens.encode_png(&img).map_err(|_| {
                DiagError::new("NOCLIP-E04", "capture", "Falha ao codificar a imagem PNG.")
            })?;
            ("image/png", b)
        } else {
            let b = self
                .recursos
                .imagens
                .encode_jpeg(&img, qualidade)
                .map_err(|_| {
                    DiagError::new("NOCLIP-E04", "capture", "Falha ao codificar a imagem JPEG.")
                })?;
            ("image/jpeg", b)
        };
        Ok(Picture { mime, bytes })
    }
}

impl<C: CapturaTela, R: RealcesTela, S: SistemaJanelas> Screen for Tela<C, R, S> {
    fn monitor_rect(&mut self, hwnd: Option<isize>) -> Result<Rect, DiagError> {
        janelas::monitor_rect(hwnd)
    }

    fn frame_rect(&mut self, hwnd: isize) -> Option<Rect> {
        self.wm.backend().frame_rect(hwnd)
    }

    fn owner(&mut self, hwnd: isize) -> Option<isize> {
        janelas::owner(hwnd)
    }

    fn popups(&mut self, hwnd: isize) -> Vec<isize> {
        uia::popups_for(hwnd)
    }

    fn over_own_ui(&mut self, x: i32, y: i32) -> bool {
        let proprias = (self.janelas_noclip)();
        let hit = self.wm.backend().window_from_point(x, y);
        if hit != 0 {
            let raiz = match self.wm.backend().ancestor(hit, 2) {
                0 => hit,
                r => r,
            };
            if proprias.contains(&hit) || proprias.contains(&raiz) {
                return true;
            }
            let pid = self.wm.backend().pid(raiz);
            return pid != 0 && pid == self.own_pid;
        }
        proprias.into_iter().any(|h| {
            h != 0
                && self
                    .wm
                    .backend()
                    .frame_rect(h)
                    .is_some_and(|r| r.left <= x && x < r.right && r.top <= y && y < r.bottom)
        })
    }

    fn grab(&mut self, region: Rect) -> Result<Frame, DiagError> {
        self.realces.hide_for_capture();
        let _restaurar = RestaurarRealces(&self.realces);
        let mut frame = self.capturer.grab(region)?;
        self.mascarar_janelas_noclip(&mut frame, region);
        Ok(frame)
    }

    fn mark(&mut self) -> u64 {
        let aviso = self.aviso.get_or_insert_with(AvisoDeTela::iniciar);
        let marca = aviso.marca();
        let id = self.prox_marca;
        self.prox_marca = self.prox_marca.saturating_add(1);
        if self.marcas.len() >= MAX_MARCAS {
            self.marcas.pop_front();
        }
        self.marcas.push_back((id, marca));
        id
    }

    fn changed_since(&mut self, mark: u64, region: Rect) -> Option<bool> {
        let (_, marca) = self.marcas.iter().find(|&&(id, _)| id == mark)?;
        let aviso = self.aviso.as_ref()?;
        aviso.mudou(*marca, region, self.area_capsula())
    }

    fn picture(
        &mut self,
        frame: &Frame,
        elements: &[UIElement],
        region: Rect,
    ) -> Result<Picture, DiagError> {
        let max_w = self.config.preview_width.clamp(1, u32::MAX as i64) as u32;
        let png = self.config.capture_format == "png";
        let qualidade = self.config.capture_quality.clamp(1, 100) as u8;
        self.preparar_imagem(
            frame,
            elements,
            region,
            (max_w, PREVIEW_MAX_HEIGHT),
            png,
            qualidade,
        )
    }

    fn small_picture(
        &mut self,
        frame: &Frame,
        elements: &[UIElement],
        region: Rect,
    ) -> Result<Picture, DiagError> {
        self.preparar_imagem(
            frame,
            elements,
            region,
            SMALL_PICTURE_MAX,
            false,
            SMALL_PICTURE_QUALITY,
        )
    }

    fn zoom(&mut self, frame: &Frame, area: Area) -> Result<(Picture, Rect), DiagError> {
        let (bytes, rect) = self.recursos.imagens.crop_zoom(frame, area).map_err(|_| {
            DiagError::new(
                "NOCLIP-E04",
                "capture",
                "Falha ao recortar o zoom da imagem.",
            )
        })?;
        Ok((
            Picture {
                mime: "image/png",
                bytes,
            },
            rect,
        ))
    }

    fn foreground(&mut self) -> Option<WindowInfo> {
        self.excluir_janelas_noclip();
        self.wm.foreground()
    }

    fn windows(&mut self) -> Vec<WindowInfo> {
        self.excluir_janelas_noclip();
        self.wm.list_windows()
    }

    fn window(&mut self, id: u32) -> Option<WindowInfo> {
        self.wm.get(id)
    }

    fn window_at(&mut self, x: i32, y: i32) -> Option<WindowInfo> {
        self.excluir_janelas_noclip();
        self.wm.at(x, y)
    }

    fn focus(&mut self, hwnd: isize) -> bool {
        let uia = &self.recursos.uia;
        let uia_focus = |h: isize| uia.set_focus(h);
        self.wm.focus(hwnd, DEFAULT_FOCUS_TIMEOUT, Some(&uia_focus))
    }

    fn tabs(&mut self, refresh: bool) -> Vec<TabInfo> {
        self.excluir_janelas_noclip();
        self.recursos.abas.list_tabs(
            &self.wm,
            &self.recursos.uia,
            None,
            DEFAULT_TAB_MAX_MS,
            refresh,
        )
    }

    fn select_tab(&mut self, id: u32) -> bool {
        self.recursos
            .abas
            .select_tab(&self.wm, &self.recursos.uia, id)
    }

    fn tab_point(&mut self, id: u32) -> Option<(i32, i32)> {
        self.recursos
            .abas
            .tab_point(&self.wm, &self.recursos.uia, id)
    }

    fn app_names(&mut self, timeout: Duration) -> Vec<String> {
        self.programas.app_names(Some(timeout))
    }

    fn find_app(&mut self, name: &str) -> Option<String> {
        self.programas.find_app(name)
    }

    fn open_app(&mut self, name: &str) -> Option<String> {
        self.programas.open_app(name)
    }

    fn open_url(&mut self, url: &str) -> bool {
        self.programas.open_url(url)
    }

    fn elements(&mut self, hwnd: isize, region: Rect, popups: &[isize]) -> Vec<UIElement> {
        self.recursos
            .uia
            .inspect_area(hwnd, region, None, None, None, popups)
    }

    fn verify(&mut self, element_id: u32, hwnd: isize, region: Rect) -> Option<UIElement> {
        self.recursos
            .uia
            .resolve_and_verify(element_id, hwnd, region)
    }

    fn at_point(&mut self, x: i32, y: i32) -> PointInfo {
        self.recursos.uia.inspect_point(x, y)
    }

    fn focused(&mut self, hwnd: Option<isize>) -> FocusInfo {
        self.recursos.uia.inspect_focused(hwnd)
    }

    fn password_seen(&mut self) -> bool {
        self.recursos.uia.password_seen()
    }
}

// --------------------------------------------------------------------------- Maos (Hands)

trait VigiaAtiva {
    fn arm(&self, on: bool);
    fn last_input(&self) -> Option<Instant>;
    fn stop(&mut self);
}

impl VigiaAtiva for InputGuard {
    fn arm(&self, on: bool) {
        InputGuard::arm(self, on, None);
    }

    fn last_input(&self) -> Option<Instant> {
        InputGuard::last_input(self)
    }

    fn stop(&mut self) {
        InputGuard::stop(self);
    }
}

trait AmbienteMaos {
    type PassagemGuard;
    type Vigia: VigiaAtiva;

    fn abrir_passagem(&self, hwnds: &[isize]) -> Self::PassagemGuard;
    fn iniciar_vigia(
        &self,
        tolerancia: i32,
        aviso: Box<dyn Fn(Aviso) + Send + Sync>,
    ) -> Result<Self::Vigia, DiagError>;
    fn esc_pressionado(&self) -> bool;
    fn manter_acordado(&self, ativo: bool);
    fn follow(&self, x: i32, y: i32);
    fn ripple(&self, x: i32, y: i32);
    fn show_scope(&self, rect: (i32, i32, i32, i32), mode: &str);
    fn show_highlight_box(&self, rect: (i32, i32, i32, i32), text: &str);
    fn show_target(&self, at: (i32, i32), label: &str, mode: &str);
    fn hide_cursor(&self);
    fn clear(&self);
}

struct AmbienteMaosReal {
    realces: ControleRealces,
}

impl AmbienteMaos for AmbienteMaosReal {
    type PassagemGuard = Passagem;
    type Vigia = InputGuard;

    fn abrir_passagem(&self, hwnds: &[isize]) -> Passagem {
        Passagem::abrir(hwnds)
    }

    fn iniciar_vigia(
        &self,
        tolerancia: i32,
        aviso: Box<dyn Fn(Aviso) + Send + Sync>,
    ) -> Result<InputGuard, DiagError> {
        InputGuard::start(tolerancia, aviso)
    }

    fn esc_pressionado(&self) -> bool {
        sistema::esc_pressionado()
    }

    fn manter_acordado(&self, ativo: bool) {
        sistema::manter_acordado(ativo);
    }

    fn follow(&self, x: i32, y: i32) {
        self.realces.follow(x, y);
    }

    fn ripple(&self, x: i32, y: i32) {
        self.realces.ripple(x, y);
    }

    fn show_scope(&self, rect: (i32, i32, i32, i32), mode: &str) {
        self.realces.show_scope(rect, mode);
    }

    fn show_highlight_box(&self, rect: (i32, i32, i32, i32), text: &str) {
        self.realces.show_highlight_box(rect, text);
    }

    fn show_target(&self, at: (i32, i32), label: &str, mode: &str) {
        self.realces.show_target(at, label, mode);
    }

    fn hide_cursor(&self) {
        self.realces.hide_cursor();
    }

    fn clear(&self) {
        self.realces.clear();
    }
}

struct Maos<S: SistemaEntrada = WindowsEntrada, A: AmbienteMaos = AmbienteMaosReal> {
    config: Arc<Config>,
    entrada: Entrada<S>,
    ambiente: A,
    janelas_noclip: Rc<dyn Fn() -> Vec<isize>>,
    controle_atual: Arc<Mutex<Option<Controle>>>,
    vigia: Option<A::Vigia>,
    sem_gancho: bool,
    mantendo_acordado: bool,
}

impl Maos<WindowsEntrada, AmbienteMaosReal> {
    fn novas(
        config: Arc<Config>,
        realces: ControleRealces,
        janelas_noclip: Rc<dyn Fn() -> Vec<isize>>,
        controle_atual: Arc<Mutex<Option<Controle>>>,
    ) -> Self {
        Self {
            config,
            entrada: Entrada::new(),
            ambiente: AmbienteMaosReal { realces },
            janelas_noclip,
            controle_atual,
            vigia: None,
            sem_gancho: false,
            mantendo_acordado: false,
        }
    }
}

/// Sem o gancho do teclado, é a leitura direta do Esc que interrompe a tarefa.
fn conferir_esc<A: AmbienteMaos>(
    sem_gancho: bool,
    ambiente: &A,
    controle: &Mutex<Option<Controle>>,
) -> Result<(), DiagError> {
    if !sem_gancho || !ambiente.esc_pressionado() {
        return Ok(());
    }
    let atual = controle
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    if let Some(c) = atual {
        c.esc();
    }
    Err(DiagError::new(
        "NOCLIP-E01",
        "cancel",
        "Interrompido com Esc.",
    ))
}

impl<S: SistemaEntrada, A: AmbienteMaos> Maos<S, A> {
    fn conferir_esc(&self) -> Result<(), DiagError> {
        conferir_esc(self.sem_gancho, &self.ambiente, &self.controle_atual)
    }

    fn parar_vigia(&mut self) {
        if let Some(mut v) = self.vigia.take() {
            v.stop();
        }
        self.sem_gancho = false;
        if self.mantendo_acordado {
            self.ambiente.manter_acordado(false);
            self.mantendo_acordado = false;
        }
    }
}

impl<S: SistemaEntrada, A: AmbienteMaos> Drop for Maos<S, A> {
    fn drop(&mut self) {
        self.parar_vigia();
        self.entrada.release_held();
        self.ambiente.clear();
    }
}

impl<S: SistemaEntrada, A: AmbienteMaos> Hands for Maos<S, A> {
    fn click(
        &mut self,
        at: (i32, i32),
        kind: Click,
        glide_ms: u32,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        let tipo = match kind {
            Click::Left => TipoClique::Click,
            Click::Double => TipoClique::Double,
            Click::Right => TipoClique::Right,
            Click::Hover => TipoClique::Hover,
        };
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        let sem_gancho = self.sem_gancho;
        let overlay = self.config.enable_overlay;
        let ambiente = &self.ambiente;
        let controle = &self.controle_atual;
        let mut guard = || -> Result<(), DiagError> {
            conferir_esc(sem_gancho, ambiente, controle)?;
            check()
        };
        let mut on_move = |x: i32, y: i32| {
            if overlay {
                ambiente.follow(x, y);
            }
        };
        self.entrada.click_at(
            at.0,
            at.1,
            tipo,
            glide_ms,
            Some(&mut guard),
            Some(&mut on_move),
            before,
        )?;
        if kind != Click::Hover && overlay {
            ambiente.ripple(at.0, at.1);
        }
        Ok(())
    }

    fn drag(
        &mut self,
        from: (i32, i32),
        to: (i32, i32),
        glide_ms: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        let sem_gancho = self.sem_gancho;
        let overlay = self.config.enable_overlay;
        let ambiente = &self.ambiente;
        let controle = &self.controle_atual;
        let mut guard = || -> Result<(), DiagError> {
            conferir_esc(sem_gancho, ambiente, controle)?;
            check()
        };
        let mut on_move = |x: i32, y: i32| {
            if overlay {
                ambiente.follow(x, y);
            }
        };
        self.entrada
            .drag_between(from, to, glide_ms, Some(&mut guard), Some(&mut on_move))
    }

    fn scroll(
        &mut self,
        at: (i32, i32),
        amount: i32,
        axis: Axis,
        glide_ms: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        let sem_gancho = self.sem_gancho;
        let overlay = self.config.enable_overlay;
        let ambiente = &self.ambiente;
        let controle = &self.controle_atual;
        let mut guard = || -> Result<(), DiagError> {
            conferir_esc(sem_gancho, ambiente, controle)?;
            check()
        };
        let mut on_move = |x: i32, y: i32| {
            if overlay {
                ambiente.follow(x, y);
            }
        };
        self.entrada.scroll_at(
            at.0,
            at.1,
            amount,
            axis,
            glide_ms,
            Some(&mut guard),
            Some(&mut on_move),
        )
    }

    fn type_text(
        &mut self,
        text: &str,
        clear: bool,
        submit: bool,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        self.conferir_esc()?;
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        let sem_gancho = self.sem_gancho;
        let ambiente = &self.ambiente;
        let controle = &self.controle_atual;
        let mut guard = || -> Result<(), DiagError> {
            conferir_esc(sem_gancho, ambiente, controle)?;
            check()
        };
        self.entrada
            .type_text(text, clear, submit, Some(&mut guard))
    }

    fn press_key(&mut self, key: &str, check: Check<'_>) -> Result<(), DiagError> {
        self.conferir_esc()?;
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        self.entrada.press_key(key, Some(check))
    }

    fn press_hotkey(&mut self, keys: &str, check: Check<'_>) -> Result<(), DiagError> {
        self.conferir_esc()?;
        let hwnds = (self.janelas_noclip)();
        let _passagem = self.ambiente.abrir_passagem(&hwnds);
        self.entrada.press_hotkey(keys, Some(check))
    }

    fn watch(&mut self, on: bool) {
        self.parar_vigia();
        if !on {
            return;
        }
        self.ambiente.manter_acordado(true);
        self.mantendo_acordado = true;

        let controle_ref = Arc::clone(&self.controle_atual);
        let tolerancia = self.config.mouse_override_px.clamp(4, i32::MAX as i64) as i32;
        let aviso = Box::new(move |ev: Aviso| {
            // Clona e solta a trava antes de chamar `Controle`, evitando travas encadeadas.
            let atual = controle_ref
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let Some(c) = atual else {
                return;
            };
            match ev {
                Aviso::Esc => c.esc(),
                Aviso::Mouse => c.user_took_over(Input::Mouse),
                Aviso::Click => c.user_took_over(Input::Click),
                Aviso::Key => c.user_took_over(Input::Key),
            }
        });
        match self.ambiente.iniciar_vigia(tolerancia, aviso) {
            Ok(v) => {
                v.arm(true);
                self.vigia = Some(v);
                self.sem_gancho = false;
            }
            Err(_) => {
                self.vigia = None;
                self.sem_gancho = true;
            }
        }
    }

    fn arm(&mut self, on: bool) {
        if let Some(ref v) = self.vigia {
            v.arm(on);
        }
    }

    fn idle_for(&mut self) -> Option<Duration> {
        self.vigia.as_ref()?.last_input().map(|ts| ts.elapsed())
    }

    fn point_out(&mut self, scope: Rect, target: Option<Rect>, at: Option<(i32, i32)>, text: &str) {
        if !self.config.enable_overlay {
            return;
        }
        self.ambiente.show_scope(
            (scope.left, scope.top, scope.right, scope.bottom),
            "mostrar",
        );
        if let Some(r) = target {
            self.ambiente
                .show_highlight_box((r.left, r.top, r.right, r.bottom), text);
        }
        if let Some(pt) = at {
            let rotulo: String = text.chars().take(TARGET_LABEL_CHARS).collect();
            self.ambiente.show_target(pt, &rotulo, "mostrar");
        }
    }

    fn hide_cursor(&mut self) {
        self.ambiente.hide_cursor();
    }

    fn clear(&mut self) {
        self.ambiente.clear();
    }
}

// --------------------------------------------------------------------------- RelogioReal (Clock)

pub struct RelogioReal {
    inicio: Instant,
}

impl RelogioReal {
    pub fn novo() -> Self {
        Self {
            inicio: Instant::now(),
        }
    }
}

impl Clock for RelogioReal {
    fn now(&self) -> Duration {
        self.inicio.elapsed()
    }

    fn sleep(&self, time: Duration, cancel: &Cancelamento) -> bool {
        cancel.esperar(time)
    }
}

// --------------------------------------------------------------------------- Escolhedor (Decider)

struct Pendente<T: Send + 'static> {
    promessa: Promessa<T>,
    cancel: Cancelamento,
    terminado: bool,
}

impl<T: Send + 'static> Pendente<T> {
    fn novo(promessa: Promessa<T>) -> Self {
        Self {
            promessa,
            cancel: Cancelamento::novo(),
            terminado: false,
        }
    }

    fn conferir(&mut self) -> Option<T> {
        if self.terminado {
            return None;
        }
        match self.promessa.esperar(Duration::ZERO, &self.cancel) {
            Espera::Pronto(valor) => {
                self.terminado = true;
                Some(valor)
            }
            Espera::Prazo | Espera::Cancelado => None,
        }
    }
}

impl<T: Send + 'static> Drop for Pendente<T> {
    fn drop(&mut self) {
        if !self.terminado {
            self.cancel.cancelar();
            let _ = self.promessa.esperar(Duration::ZERO, &self.cancel);
        }
    }
}

struct Escolhedor<F: FabricaHttp = FabricaWinHttp, R: Relogio = RelogioSistema> {
    router: Arc<Router<F, R>>,
}

impl<F: FabricaHttp, R: Relogio> Escolhedor<F, R> {
    fn novo(router: Arc<Router<F, R>>) -> Self {
        Self { router }
    }
}

impl<F: FabricaHttp, R: Relogio> Decider for Escolhedor<F, R> {
    fn available(&self) -> bool {
        self.router.available()
    }

    fn submit(&mut self, task: &str) -> Option<Pending<Option<Action>>> {
        let mut pendente = Pendente::novo(self.router.submit(task)?);
        Some(Box::new(move || pendente.conferir()))
    }

    fn choose(&mut self, question: Question<'_>) -> Option<Pending<Option<String>>> {
        let jpeg = question
            .picture
            .map(|p| quadro::base64(&p.bytes))
            .unwrap_or_default();
        let timeout_ms = u64::try_from(question.timeout.as_millis())
            .ok()
            .filter(|&ms| ms > 0);
        let mut pendente = Pendente::novo(self.router.choose(
            question.task,
            question.choices,
            question.instructions,
            &jpeg,
            timeout_ms,
        )?);
        Some(Box::new(move || pendente.conferir()))
    }
}

// --------------------------------------------------------------------------- Testes

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{OnceLock, mpsc};
    use std::thread;

    use noclip_core::contrato::Do;
    use noclip_ui::realces::{OpcoesRealces, Realces};
    use noclip_win::chave::Chave;
    use noclip_win::entrada::EventoEntrada;
    use noclip_win::internet::{Destino, ErroRede, Resposta};
    use noclip_win::mudanca::{
        EventoQuadro, FabricaMonitores, FonteMonitor, InfoMonitor, tela_ligada,
    };
    use noclip_win::roteador::{ConexaoHttp, Endpoint};
    use windows::Win32::Foundation::{
        COLORREF, CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
        PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, SetWindowDisplayAffinity, ShowWindow,
        TranslateMessage, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WNDCLASSW,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::PCWSTR;

    static CLASSE_SEQ: AtomicUsize = AtomicUsize::new(1);
    static REALCES_TESTE: OnceLock<ControleRealces> = OnceLock::new();

    /// Repete só este teste em outro processo e devolve `true` nele. Contar threads e alças aqui
    /// somaria as dos testes que rodam ao mesmo tempo.
    fn em_processo_proprio(teste: &str) -> bool {
        const FILHO: &str = "NOCLIP_TESTE_FILHO";
        if std::env::var_os(FILHO).is_some() {
            return true;
        }
        let saida = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("corpo::tests::{teste}"),
                "--nocapture",
                "--test-threads=1",
            ])
            .env(FILHO, "1")
            .output()
            .unwrap();
        let texto = String::from_utf8_lossy(&saida.stdout);
        let erros = String::from_utf8_lossy(&saida.stderr);
        eprintln!("{erros}");
        assert!(
            saida.status.success() && texto.contains("1 passed"),
            "{texto}\n{erros}"
        );
        false
    }

    fn realces_teste() -> ControleRealces {
        REALCES_TESTE
            .get_or_init(|| {
                thread::spawn(|| {
                    let r = Realces::criar(OpcoesRealces::default()).unwrap();
                    r.controle()
                })
                .join()
                .unwrap()
            })
            .clone()
    }

    struct JanelaTeste {
        hwnd: HWND,
        classe: Vec<u16>,
        hinst: HINSTANCE,
        brush: HBRUSH,
    }

    unsafe extern "system" fn wnd_proc_teste(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: encaminha mensagens padrão da janela temporária de teste para o Windows.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    impl JanelaTeste {
        fn criar(rect: Rect, excluir_captura: bool) -> Self {
            let id = CLASSE_SEQ.fetch_add(1, Ordering::Relaxed);
            let nome = format!("NoclipCorpoTeste_{}_{id}\0", std::process::id());
            let classe: Vec<u16> = nome.encode_utf16().collect();
            // SAFETY: `GetModuleHandleW(None)` devolve o módulo do processo atual.
            let hinst: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap().into() };
            // SAFETY: cria pincel sólido vermelho opaco, liberado no `Drop`.
            let brush = unsafe { CreateSolidBrush(COLORREF(0x0000_00FF)) };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc_teste),
                hInstance: hinst,
                hbrBackground: brush,
                lpszClassName: PCWSTR(classe.as_ptr()),
                ..Default::default()
            };
            // SAFETY: `wc` tem campos válidos e nome de classe único.
            let atom = unsafe { RegisterClassW(&wc) };
            assert_ne!(atom, 0, "RegisterClassW falhou");

            let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            // SAFETY: cria janela opaca própria sem ativar nem roubar foco.
            let hwnd = unsafe {
                CreateWindowExW(
                    ex,
                    PCWSTR(classe.as_ptr()),
                    PCWSTR::null(),
                    WS_POPUP,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    None,
                    None,
                    Some(hinst),
                    None,
                )
            }
            .expect("CreateWindowExW falhou");

            let aff = if excluir_captura {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            // SAFETY: `hwnd` é janela válida do próprio processo.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, aff) };
            // SAFETY: `SW_SHOWNOACTIVATE` exibe sem ativar nem alterar o foco da pessoa.
            let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
            Self::drenar_mensagens();
            Self {
                hwnd,
                classe,
                hinst,
                brush,
            }
        }

        fn definir_excluir_captura(&self, excluir: bool) {
            let aff = if excluir {
                WDA_EXCLUDEFROMCAPTURE
            } else {
                WDA_NONE
            };
            // SAFETY: `self.hwnd` é janela válida do próprio processo.
            let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, aff) };
            Self::drenar_mensagens();
        }

        fn drenar_mensagens() {
            let mut msg = MSG::default();
            // SAFETY: drena mensagens pendentes apenas da fila desta thread de teste.
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() } {
                // SAFETY: `msg` foi preenchido por `PeekMessageW`.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    let _ = DispatchMessageW(&msg);
                }
            }
        }

        fn raw(&self) -> isize {
            self.hwnd.0 as isize
        }
    }

    impl Drop for JanelaTeste {
        fn drop(&mut self) {
            // SAFETY: destrói a janela, remove a classe e libera o pincel criados em `criar`.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                let _ = UnregisterClassW(PCWSTR(self.classe.as_ptr()), Some(self.hinst));
                let _ = DeleteObject(self.brush.into());
            }
        }
    }

    fn contar_handles() -> u32 {
        let mut n = 0u32;
        // SAFETY: `GetCurrentProcess` retorna o pseudo-handle do processo atual.
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n).unwrap() };
        n
    }

    fn contar_threads() -> usize {
        let pid = std::process::id();
        // SAFETY: snapshot de threads do sistema, fechado com `CloseHandle`.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap() };
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut count = 0usize;
        // SAFETY: `entry.dwSize` preenchido corretamente.
        if unsafe { Thread32First(snap, &mut entry).is_ok() } {
            loop {
                if entry.th32OwnerProcessID == pid {
                    count += 1;
                }
                // SAFETY: continua iteração do snapshot aberto.
                if unsafe { Thread32Next(snap, &mut entry).is_err() } {
                    break;
                }
            }
        }
        // SAFETY: fecha o snapshot aberto acima.
        let _ = unsafe { CloseHandle(snap) };
        count
    }

    fn recursos_teste(cfg: &Config) -> Rc<RecursosTela> {
        let com = ComMtaGuard::iniciar().unwrap();
        let imagens = Imagens::novo().unwrap();
        let uia = UIInspector::new(cfg.clone());
        Rc::new(RecursosTela {
            abas: Abas::new(),
            uia,
            imagens,
            leitura_presa: Arc::default(),
            _com: com,
        })
    }

    fn pasta_temp(nome: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "noclip_corpo_{nome}_{}_{}",
            std::process::id(),
            CLASSE_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn quadro_solido(w: u32, h: u32, bgrx_px: [u8; 4]) -> Frame {
        let mut bgrx = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            bgrx.extend_from_slice(&bgrx_px);
        }
        Frame {
            width: w,
            height: h,
            bgrx,
        }
    }

    // --- Prova 1: grab restaura desenhos (sucesso e erro) e mascara de preto só quando entra na captura

    struct CapturerFalso {
        falhar: bool,
        cor: [u8; 4],
    }

    impl CapturaTela for CapturerFalso {
        fn grab(&mut self, region: Rect) -> Result<Frame, DiagError> {
            if self.falhar || region.right <= region.left || region.bottom <= region.top {
                return Err(DiagError::new("NOCLIP-E04", "capture", "erro simulado"));
            }
            let w = (region.right - region.left) as u32;
            let h = (region.bottom - region.top) as u32;
            Ok(quadro_solido(w, h, self.cor))
        }
    }

    #[derive(Default)]
    struct RealcesLog {
        eventos: RefCell<Vec<&'static str>>,
    }

    impl RealcesTela for RealcesLog {
        fn hide_for_capture(&self) {
            self.eventos.borrow_mut().push("hide");
        }

        fn restore_after_capture(&self) {
            self.eventos.borrow_mut().push("restore");
        }
    }

    #[test]
    fn prova_1_grab_restaura_e_mascara_preta() {
        let cfg = Arc::new(Config::default());
        let dir = pasta_temp("p1");
        let janela_rect = Rect {
            left: 40,
            top: 40,
            right: 140,
            bottom: 120,
        };
        let regiao = Rect {
            left: 20,
            top: 20,
            right: 200,
            bottom: 160,
        };
        let janela = JanelaTeste::criar(janela_rect, true);
        let hwnd = janela.raw();

        let mut tela = Tela {
            config: Arc::clone(&cfg),
            recursos: recursos_teste(&cfg),
            wm: WindowManager::new(),
            programas: Rc::new(Programas::new(dir.clone())),
            capturer: CapturerFalso {
                falhar: false,
                cor: [200, 180, 160, 255],
            },
            realces: RealcesLog::default(),
            janelas_noclip: Rc::new(move || vec![hwnd]),
            own_pid: std::process::id(),
            aviso: None,
            prox_marca: 1,
            marcas: VecDeque::new(),
        };

        // 1) Sucesso + excluída da captura -> restaura e não pinta preto
        let f_excluida = tela.grab(regiao).unwrap();
        assert_eq!(*tela.realces.eventos.borrow(), vec!["hide", "restore"]);
        let idx_dentro = ((50 - regiao.top) as usize * f_excluida.width as usize
            + (50 - regiao.left) as usize)
            * 4;
        assert_eq!(
            &f_excluida.bgrx[idx_dentro..idx_dentro + 3],
            &[200, 180, 160]
        );

        // 2) Aparecer em prints (WDA_NONE) -> área da janela sai preta, fora fica intacto
        janela.definir_excluir_captura(false);
        let f_visivel = tela.grab(regiao).unwrap();
        assert_eq!(
            *tela.realces.eventos.borrow(),
            vec!["hide", "restore", "hide", "restore"]
        );
        assert_eq!(&f_visivel.bgrx[idx_dentro..idx_dentro + 3], &[0, 0, 0]);
        let idx_fora = ((25 - regiao.top) as usize * f_visivel.width as usize
            + (25 - regiao.left) as usize)
            * 4;
        assert_eq!(&f_visivel.bgrx[idx_fora..idx_fora + 3], &[200, 180, 160]);

        // 3) Erro na captura -> restaura do mesmo jeito
        tela.capturer.falhar = true;
        assert!(tela.grab(regiao).is_err());
        assert_eq!(
            *tela.realces.eventos.borrow(),
            vec!["hide", "restore", "hide", "restore", "hide", "restore"]
        );

        // 4) Captura real só da área da janela (depende da tela ligada para ter cor)
        let mut cap_real = Capturer::new();
        let f_real = cap_real.grab(janela_rect);
        if tela_ligada() {
            let f = f_real.expect("captura real falhou com monitor ligado");
            assert_eq!(f.width, 100);
            assert_eq!(f.height, 80);
        } else {
            eprintln!(
                "[prova_1] monitor apagado (tela_ligada() == false): captura real da janela não exige cor."
            );
        }

        drop(janela);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Prova 2: mark / changed_since (sem mudança, com mudança, marca velha, monitor apagado)

    struct FabricaFalsa {
        mon: InfoMonitor,
        ativo: Arc<AtomicBool>,
        eventos: Arc<Mutex<VecDeque<EventoQuadro>>>,
    }

    struct FonteFalsa {
        ativo: Arc<AtomicBool>,
        eventos: Arc<Mutex<VecDeque<EventoQuadro>>>,
    }

    impl FonteMonitor for FonteFalsa {
        fn proximo(&mut self, _timeout_ms: u32) -> EventoQuadro {
            if !self.ativo.load(Ordering::Acquire) {
                return EventoQuadro::Perdido;
            }
            if let Some(ev) = self.eventos.lock().unwrap().pop_front() {
                return ev;
            }
            thread::sleep(Duration::from_millis(5));
            EventoQuadro::Silencio
        }
    }

    impl FabricaMonitores for FabricaFalsa {
        type Fonte = FonteFalsa;

        fn listar(&self) -> Vec<InfoMonitor> {
            vec![self.mon]
        }

        fn abrir(&self, _indice: usize) -> Option<(InfoMonitor, Self::Fonte)> {
            if !self.ativo.load(Ordering::Acquire) {
                return None;
            }
            Some((
                self.mon,
                FonteFalsa {
                    ativo: Arc::clone(&self.ativo),
                    eventos: Arc::clone(&self.eventos),
                },
            ))
        }
    }

    #[test]
    fn prova_2_mark_e_changed_since() {
        let cfg = Arc::new(Config::default());
        let dir = pasta_temp("p2");
        let mon_rect = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let ativo = Arc::new(AtomicBool::new(true));
        let eventos = Arc::new(Mutex::new(VecDeque::new()));
        let aviso = AvisoDeTela::iniciar_com_fabrica_e_backoff(
            FabricaFalsa {
                mon: InfoMonitor {
                    rect: mon_rect,
                    girado: false,
                },
                ativo: Arc::clone(&ativo),
                eventos: Arc::clone(&eventos),
            },
            Duration::from_millis(10),
            Duration::from_millis(20),
        );

        let capsula_rect = Rect {
            left: 50,
            top: 50,
            right: 150,
            bottom: 100,
        };
        let capsula = JanelaTeste::criar(capsula_rect, true);
        let cap_hwnd = capsula.raw();

        let mut tela = Tela {
            config: Arc::clone(&cfg),
            recursos: recursos_teste(&cfg),
            wm: WindowManager::new(),
            programas: Rc::new(Programas::new(dir.clone())),
            capturer: CapturerFalso {
                falhar: false,
                cor: [0, 0, 0, 255],
            },
            realces: RealcesLog::default(),
            janelas_noclip: Rc::new(move || vec![cap_hwnd]),
            own_pid: std::process::id(),
            aviso: Some(aviso),
            prox_marca: 1,
            marcas: VecDeque::new(),
        };

        // Espera o monitor falso ficar ativo
        let regiao = Rect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 500,
        };
        let mut m0 = tela.mark();
        for _ in 0..40 {
            m0 = tela.mark();
            if tela.changed_since(m0, regiao) == Some(false) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(tela.changed_since(m0, regiao), Some(false));

        // Mudança só dentro da área da cápsula -> ignorada (Some(false))
        eventos
            .lock()
            .unwrap()
            .push_back(EventoQuadro::Mudancas(vec![Rect {
                left: 60,
                top: 60,
                right: 120,
                bottom: 90,
            }]));
        thread::sleep(Duration::from_millis(25));
        assert_eq!(tela.changed_since(m0, regiao), Some(false));

        // Mudança fora da cápsula -> Some(true)
        eventos
            .lock()
            .unwrap()
            .push_back(EventoQuadro::Mudancas(vec![Rect {
                left: 200,
                top: 200,
                right: 260,
                bottom: 260,
            }]));
        let mut mudou = None;
        for _ in 0..40 {
            mudou = tela.changed_since(m0, regiao);
            if mudou == Some(true) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(mudou, Some(true));

        // Marca velha esquecida -> None
        let antiga = tela.mark();
        for _ in 0..(MAX_MARCAS + 5) {
            let _ = tela.mark();
        }
        assert_eq!(tela.changed_since(antiga, regiao), None);

        // Monitor apagado / perdido -> None
        let m_antes_apagar = tela.mark();
        ativo.store(false, Ordering::Release);
        let mut apagou = Some(false);
        for _ in 0..40 {
            apagou = tela.changed_since(m_antes_apagar, regiao);
            if apagou.is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(apagou, None);

        drop(capsula);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Prova 3: picture, small_picture e zoom

    #[test]
    fn prova_3_picture_e_small_picture() {
        let mut cfg = Config::default();
        cfg.preview_width = 1280;
        cfg.capture_format = "webp".to_owned(); // WebP vira JPEG
        cfg.capture_quality = 82;
        let cfg = Arc::new(cfg);
        let dir = pasta_temp("p3");
        let rec = recursos_teste(&cfg);

        let mut tela = Tela {
            config: Arc::clone(&cfg),
            recursos: Rc::clone(&rec),
            wm: WindowManager::new(),
            programas: Rc::new(Programas::new(dir.clone())),
            capturer: CapturerFalso {
                falhar: false,
                cor: [0, 0, 0, 255],
            },
            realces: RealcesLog::default(),
            janelas_noclip: Rc::new(Vec::new),
            own_pid: std::process::id(),
            aviso: None,
            prox_marca: 1,
            marcas: VecDeque::new(),
        };

        // Imagem grande (2000x1200) -> reduzida para caber em (1280, 1000) e (896, 640)
        let grande = quadro_solido(2000, 1200, [30, 120, 210, 255]);
        let regiao = Rect {
            left: 0,
            top: 0,
            right: 2000,
            bottom: 1200,
        };
        let pic = tela.picture(&grande, &[], regiao).unwrap();
        assert_eq!(pic.mime, "image/jpeg");
        let prev_direto = rec.imagens.preview(&grande, (1280, 1000)).unwrap();
        assert!(prev_direto.width <= 1280 && prev_direto.height <= 1000);
        let bytes_direto = rec.imagens.encode_jpeg(&prev_direto, 82).unwrap();
        assert_eq!(pic.bytes, bytes_direto);

        let small = tela.small_picture(&grande, &[], regiao).unwrap();
        assert_eq!(small.mime, "image/jpeg");
        let prev_small = rec.imagens.preview(&grande, (896, 640)).unwrap();
        assert!(prev_small.width <= 896 && prev_small.height <= 640);
        assert_eq!(
            small.bytes,
            rec.imagens.encode_jpeg(&prev_small, 75).unwrap()
        );

        // Imagem pequena (200x100) não cresce
        let pequena = quadro_solido(200, 100, [50, 90, 140, 255]);
        let reg_peq = Rect {
            left: 0,
            top: 0,
            right: 200,
            bottom: 100,
        };
        let pic_peq = tela.picture(&pequena, &[], reg_peq).unwrap();
        assert_eq!(
            pic_peq.bytes,
            rec.imagens.encode_jpeg(&pequena, 82).unwrap()
        );
        let small_peq = tela.small_picture(&pequena, &[], reg_peq).unwrap();
        assert_eq!(
            small_peq.bytes,
            rec.imagens.encode_jpeg(&pequena, 75).unwrap()
        );

        // Zoom devolve PNG igual a crop_zoom
        let area = Area {
            x1: 100,
            y1: 100,
            x2: 500,
            y2: 500,
        };
        let (zpic, zrect) = tela.zoom(&grande, area).unwrap();
        let (zbytes, zrect2) = rec.imagens.crop_zoom(&grande, area).unwrap();
        assert_eq!(zpic.mime, "image/png");
        assert_eq!(zpic.bytes, zbytes);
        assert_eq!(zrect, zrect2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Prova 4: over_own_ui com janela nossa e ponto fora dela

    #[test]
    fn prova_4_over_own_ui() {
        let cfg = Arc::new(Config::default());
        let dir = pasta_temp("p4");
        let rect = Rect {
            left: 240,
            top: 60,
            right: 360,
            bottom: 180,
        };
        let janela = JanelaTeste::criar(rect, true);
        let hwnd = janela.raw();

        let mut tela = Tela {
            config: Arc::clone(&cfg),
            recursos: recursos_teste(&cfg),
            wm: WindowManager::new(),
            programas: Rc::new(Programas::new(dir.clone())),
            capturer: CapturerFalso {
                falhar: false,
                cor: [0, 0, 0, 255],
            },
            realces: RealcesLog::default(),
            janelas_noclip: Rc::new(move || vec![hwnd]),
            own_pid: std::process::id(),
            aviso: None,
            prox_marca: 1,
            marcas: VecDeque::new(),
        };

        assert!(tela.over_own_ui(300, 120));
        assert!(!tela.over_own_ui(520, 320));
        // Janela do nosso processo que não está na lista também é nossa.
        tela.janelas_noclip = Rc::new(Vec::new);
        assert!(tela.over_own_ui(300, 120));
        let mon = tela.monitor_rect(Some(hwnd)).unwrap();
        assert!(mon.right > mon.left && mon.bottom > mon.top);
        assert_eq!(tela.owner(hwnd), None);

        drop(janela);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // --- Prova 5: ordem do clique e falhas de check/before em cada chamada

    struct SistemaEntradaLog {
        pos: (i32, i32),
        tempo: f64,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl SistemaEntrada for SistemaEntradaLog {
        fn ler_cursor(&mut self) -> Option<(i32, i32)> {
            Some(self.pos)
        }

        fn por_cursor(&mut self, x: i32, y: i32) -> bool {
            self.pos = (x, y);
            self.log.borrow_mut().push(format!("move:{x},{y}"));
            true
        }

        fn enviar(&mut self, eventos: &[EventoEntrada]) -> usize {
            self.log
                .borrow_mut()
                .push(format!("send:{}", eventos.len()));
            eventos.len()
        }

        fn janela_primeiro_plano(&mut self) -> isize {
            100
        }

        fn tela_virtual(&mut self) -> (i32, i32, i32, i32) {
            (0, 0, 1920, 1080)
        }

        fn agora(&mut self) -> f64 {
            self.tempo
        }

        fn dormir(&mut self, segundos: f64) {
            self.tempo += segundos;
        }

        fn anotar_injetado(&mut self, _x: i32, _y: i32) {}
    }

    struct PassagemLog(Rc<RefCell<Vec<String>>>);

    impl Drop for PassagemLog {
        fn drop(&mut self) {
            self.0.borrow_mut().push("passagem:fecha".to_owned());
        }
    }

    struct VigiaFalsa {
        armada: Cell<bool>,
        parada: Cell<bool>,
    }

    impl VigiaAtiva for VigiaFalsa {
        fn arm(&self, on: bool) {
            self.armada.set(on);
        }

        fn last_input(&self) -> Option<Instant> {
            None
        }

        fn stop(&mut self) {
            self.parada.set(true);
        }
    }

    type AvisoFn = Arc<dyn Fn(Aviso) + Send + Sync>;

    struct AmbienteFalso {
        log: Rc<RefCell<Vec<String>>>,
        recusar_vigia: Cell<bool>,
        esc_ativo: Cell<bool>,
        ultimo_aviso: RefCell<Option<AvisoFn>>,
    }

    impl AmbienteFalso {
        fn novo(log: Rc<RefCell<Vec<String>>>) -> Self {
            Self {
                log,
                recusar_vigia: Cell::new(false),
                esc_ativo: Cell::new(false),
                ultimo_aviso: RefCell::new(None),
            }
        }
    }

    impl AmbienteMaos for AmbienteFalso {
        type PassagemGuard = PassagemLog;
        type Vigia = VigiaFalsa;

        fn abrir_passagem(&self, _hwnds: &[isize]) -> PassagemLog {
            self.log.borrow_mut().push("passagem:abre".to_owned());
            PassagemLog(Rc::clone(&self.log))
        }

        fn iniciar_vigia(
            &self,
            _tolerancia: i32,
            aviso: Box<dyn Fn(Aviso) + Send + Sync>,
        ) -> Result<VigiaFalsa, DiagError> {
            if self.recusar_vigia.get() {
                return Err(DiagError::new("NOCLIP-E08", "input_guard", "recusado"));
            }
            let aviso: Arc<dyn Fn(Aviso) + Send + Sync> = Arc::from(aviso);
            *self.ultimo_aviso.borrow_mut() = Some(aviso);
            Ok(VigiaFalsa {
                armada: Cell::new(false),
                parada: Cell::new(false),
            })
        }

        fn esc_pressionado(&self) -> bool {
            self.esc_ativo.get()
        }

        fn manter_acordado(&self, ativo: bool) {
            self.log.borrow_mut().push(format!("acordado:{ativo}"));
        }

        fn follow(&self, x: i32, y: i32) {
            self.log.borrow_mut().push(format!("follow:{x},{y}"));
        }

        fn ripple(&self, x: i32, y: i32) {
            self.log.borrow_mut().push(format!("ripple:{x},{y}"));
        }

        fn show_scope(&self, _rect: (i32, i32, i32, i32), _mode: &str) {
            self.log.borrow_mut().push("scope".to_owned());
        }
        fn show_highlight_box(&self, _rect: (i32, i32, i32, i32), text: &str) {
            self.log
                .borrow_mut()
                .push(format!("box:{}", text.chars().count()));
        }
        fn show_target(&self, _at: (i32, i32), label: &str, _mode: &str) {
            self.log
                .borrow_mut()
                .push(format!("target:{}", label.chars().count()));
        }
        fn hide_cursor(&self) {}
        fn clear(&self) {
            self.log.borrow_mut().push("clear".to_owned());
        }
    }

    fn maos_falsas(log: Rc<RefCell<Vec<String>>>) -> Maos<SistemaEntradaLog, AmbienteFalso> {
        Maos {
            config: Arc::new(Config::default()),
            entrada: Entrada::com_sistema(SistemaEntradaLog {
                pos: (10, 10),
                tempo: 0.0,
                log: Rc::clone(&log),
            }),
            ambiente: AmbienteFalso::novo(log),
            janelas_noclip: Rc::new(|| vec![1234]),
            controle_atual: Arc::new(Mutex::new(None)),
            vigia: None,
            sem_gancho: false,
            mantendo_acordado: false,
        }
    }

    #[test]
    fn prova_5_ordem_clique_e_falhas_de_check_e_before() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut maos = maos_falsas(Rc::clone(&log));

        let log_before = Rc::clone(&log);
        let mut check_calls = 0usize;
        let mut check = || {
            check_calls += 1;
            Ok(())
        };
        let mut before = || {
            log_before.borrow_mut().push("before".to_owned());
            Ok(())
        };
        maos.click((120, 80), Click::Left, 30, &mut check, Some(&mut before))
            .unwrap();

        let evs = log.borrow().clone();
        assert_eq!(evs.first().map(String::as_str), Some("passagem:abre"));
        assert_eq!(evs.last().map(String::as_str), Some("passagem:fecha"));
        let idx_move = evs.iter().position(|e| e.starts_with("move:")).unwrap();
        let idx_follow = evs.iter().position(|e| e.starts_with("follow:")).unwrap();
        let idx_before = evs.iter().position(|e| e == "before").unwrap();
        let idx_send = evs.iter().position(|e| e.starts_with("send:")).unwrap();
        let idx_ripple = evs.iter().position(|e| e == "ripple:120,80").unwrap();
        let idx_fecha = evs.iter().position(|e| e == "passagem:fecha").unwrap();
        assert!(0 < idx_move && idx_move < idx_follow);
        assert!(idx_follow < idx_before && idx_before < idx_send);
        assert!(idx_send < idx_ripple && idx_ripple < idx_fecha);
        assert!(!maos.entrada.presas().tem_alguma());

        // Falhar `check` em cada chamada de 1 até check_calls: nada aperta, nada preso, passagem fecha
        for falha_na in 1..=check_calls {
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut maos = maos_falsas(Rc::clone(&log));
            let mut n = 0usize;
            let mut chk = || {
                n += 1;
                if n == falha_na {
                    Err(DiagError::new("NOCLIP-E05", "override", "parou"))
                } else {
                    Ok(())
                }
            };
            let mut bf = || Ok(());
            assert!(
                maos.click((120, 80), Click::Left, 30, &mut chk, Some(&mut bf))
                    .is_err()
            );
            let evs = log.borrow();
            assert!(!evs.iter().any(|e| e.starts_with("send:")));
            assert!(!evs.iter().any(|e| e.starts_with("ripple:")));
            assert_eq!(evs.last().map(String::as_str), Some("passagem:fecha"));
            assert!(!maos.entrada.presas().tem_alguma());
        }

        // Falhar `before`: nada aperta, nada preso, passagem fecha
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut maos = maos_falsas(Rc::clone(&log));
        let mut chk = || Ok(());
        let mut bf = || Err(DiagError::new("NOCLIP-E07", "target", "mudou"));
        assert!(
            maos.click((120, 80), Click::Left, 30, &mut chk, Some(&mut bf))
                .is_err()
        );
        let evs = log.borrow();
        assert!(!evs.iter().any(|e| e.starts_with("send:")));
        assert!(!evs.iter().any(|e| e.starts_with("ripple:")));
        assert_eq!(evs.last().map(String::as_str), Some("passagem:fecha"));
        assert!(!maos.entrada.presas().tem_alguma());

        // point_out corta o rótulo do alvo em 48 caracteres
        let log_pt = Rc::new(RefCell::new(Vec::new()));
        let mut maos_pt = maos_falsas(Rc::clone(&log_pt));
        let texto_longo = "a".repeat(70);
        let r = Rect {
            left: 0,
            top: 0,
            right: 100,
            bottom: 100,
        };
        maos_pt.point_out(r, Some(r), Some((50, 50)), &texto_longo);
        assert_eq!(*log_pt.borrow(), vec!["scope", "box:70", "target:48"]);
    }

    /// Faz o gesto `i` da lista, para as provas que valem para todos.
    fn gesto(
        maos: &mut Maos<SistemaEntradaLog, AmbienteFalso>,
        i: usize,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        match i {
            0 => maos.click((120, 80), Click::Double, 0, check, None),
            1 => maos.drag((20, 20), (90, 90), 0, check),
            2 => maos.scroll((120, 80), -3, Axis::Vertical, 0, check),
            3 => maos.type_text("oi", false, false, check),
            4 => maos.press_key("enter", check),
            _ => maos.press_hotkey("ctrl+c", check),
        }
    }

    #[test]
    fn todo_gesto_fecha_a_passagem_e_nao_deixa_nada_preso() {
        for i in 0..6 {
            // `falha_na == 0` não falha nunca e conta as conferências do gesto.
            let mut total = 0usize;
            let mut falha_na = 0usize;
            loop {
                let log = Rc::new(RefCell::new(Vec::new()));
                let mut maos = maos_falsas(Rc::clone(&log));
                let mut n = 0usize;
                let r = gesto(&mut maos, i, &mut || {
                    n += 1;
                    if n == falha_na {
                        return Err(DiagError::new("NOCLIP-E05", "override", "parou"));
                    }
                    Ok(())
                });
                assert_eq!(r.is_ok(), falha_na == 0, "gesto {i}, falha {falha_na}");
                let evs = log.borrow();
                assert_eq!(evs[0], "passagem:abre", "gesto {i}, falha {falha_na}");
                let passagens = evs.iter().filter(|e| e.starts_with("passagem:")).count();
                assert_eq!(passagens, 2, "gesto {i}, falha {falha_na}");
                assert_eq!(evs[evs.len() - 1], "passagem:fecha", "gesto {i}");
                assert!(!maos.entrada.presas().tem_alguma(), "gesto {i}");
                if falha_na == 1 {
                    assert!(!evs.iter().any(|e| e.starts_with("send:")), "gesto {i}");
                }
                if falha_na == 0 {
                    total = n;
                    assert!(total > 0, "gesto {i} não conferiu nada");
                    assert!(evs.iter().any(|e| e.starts_with("send:")), "gesto {i}");
                }
                falha_na += 1;
                if falha_na > total {
                    break;
                }
            }
        }
    }

    #[test]
    fn sem_gancho_o_esc_interrompe_qualquer_gesto_antes_de_agir() {
        for i in 0..6 {
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut maos = maos_falsas(Rc::clone(&log));
            let c = Controle::default();
            let _ = c.begin_task();
            *maos.controle_atual.lock().unwrap() = Some(c.clone());
            maos.ambiente.recusar_vigia.set(true);
            maos.watch(true);
            assert!(gesto(&mut maos, i, &mut || Ok(())).is_ok(), "gesto {i}");
            log.borrow_mut().clear();
            maos.ambiente.esc_ativo.set(true);
            assert!(gesto(&mut maos, i, &mut || Ok(())).is_err(), "gesto {i}");
            assert!(c.reason().is_some(), "gesto {i}");
            assert!(!log.borrow().iter().any(|e| e.starts_with("send:")));

            // Com o gancho de volta, quem cuida do Esc é ele.
            maos.ambiente.recusar_vigia.set(false);
            maos.watch(true);
            assert!(gesto(&mut maos, i, &mut || Ok(())).is_ok(), "gesto {i}");
        }
    }

    #[test]
    fn vigia_nasce_armada_e_mantem_o_pc_acordado_ate_soltar() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut maos = maos_falsas(Rc::clone(&log));
        maos.watch(true);
        assert!(maos.vigia.as_ref().unwrap().armada.get());
        maos.arm(false);
        assert!(!maos.vigia.as_ref().unwrap().armada.get());
        assert_eq!(*log.borrow(), vec!["acordado:true"]);
        maos.watch(false);
        assert_eq!(*log.borrow(), vec!["acordado:true", "acordado:false"]);
        assert!(maos.vigia.is_none());

        // Soltar no meio da tarefa também devolve o PC ao normal e apaga os desenhos.
        log.borrow_mut().clear();
        maos.watch(true);
        drop(maos);
        assert_eq!(
            *log.borrow(),
            vec!["acordado:true", "acordado:false", "clear"]
        );
    }

    #[test]
    fn sem_desenhos_ligados_as_maos_nao_desenham() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut maos = maos_falsas(Rc::clone(&log));
        let mut cfg = Config::default();
        cfg.enable_overlay = false;
        maos.config = Arc::new(cfg);
        gesto(&mut maos, 0, &mut || Ok(())).unwrap();
        let r = Rect {
            left: 0,
            top: 0,
            right: 10,
            bottom: 10,
        };
        maos.point_out(r, Some(r), Some((5, 5)), "aqui");
        assert!(log.borrow().iter().all(|e| {
            e.starts_with("passagem:") || e.starts_with("move:") || e.starts_with("send:")
        }));
    }

    // --- Prova 6: watch 50x sem vazar thread nem gancho + nova_tarefa troca destinatário

    #[test]
    fn prova_6_nova_tarefa_troca_o_avisado_e_esc_de_reserva() {
        // Parte A: troca de Controle com avisador falso (sem tecla real)
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut maos = maos_falsas(log);
        let c1 = Controle::default();
        let _ = c1.begin_task();
        let c2 = Controle::default();
        let _ = c2.begin_task();

        *maos.controle_atual.lock().unwrap() = Some(c1.clone());
        maos.watch(true);
        let avisar = maos.ambiente.ultimo_aviso.borrow().clone().unwrap();
        avisar(Aviso::Mouse);
        assert!(c1.paused());
        assert!(!c2.paused());

        *maos.controle_atual.lock().unwrap() = Some(c2.clone());
        avisar(Aviso::Esc);
        assert!(c2.reason().is_some());
        assert!(c1.reason().is_none());
        maos.watch(false);

        // Parte B: sem gancho, fallback de Esc cancela
        maos.ambiente.recusar_vigia.set(true);
        maos.ambiente.esc_ativo.set(true);
        let c3 = Controle::default();
        let _ = c3.begin_task();
        *maos.controle_atual.lock().unwrap() = Some(c3.clone());
        maos.watch(true);
        let mut ok_chk = || Ok(());
        assert!(
            maos.click((50, 50), Click::Left, 0, &mut ok_chk, None)
                .is_err()
        );
        assert!(c3.reason().is_some());
        maos.watch(false);
    }

    #[test]
    fn ganchos_reais_50x_sem_sobrar_thread() {
        if !em_processo_proprio("ganchos_reais_50x_sem_sobrar_thread") {
            return;
        }
        let mut maos_reais = Maos::novas(
            Arc::new(Config::default()),
            realces_teste(),
            Rc::new(Vec::new),
            Arc::new(Mutex::new(None)),
        );
        // Aquecimento de 1 ciclo antes de contar threads
        maos_reais.watch(true);
        maos_reais.watch(false);
        thread::sleep(Duration::from_millis(30));
        let threads_antes = contar_threads();
        let t0 = Instant::now();
        for _ in 0..50 {
            maos_reais.watch(true);
            maos_reais.watch(false);
        }
        let dur = t0.elapsed();
        assert!(
            dur <= Duration::from_secs(2),
            "50 ciclos de watch levaram {dur:?}"
        );
        thread::sleep(Duration::from_millis(50));
        let threads_depois = contar_threads();
        assert!(
            threads_depois <= threads_antes + 1,
            "sobraram threads após 50 ciclos: antes={threads_antes}, depois={threads_depois}"
        );
    }

    // --- Prova 7: Escolhedor com Router de mentira

    struct FabricaHttpFalsa {
        rx_liberar: Arc<Mutex<mpsc::Receiver<Resposta>>>,
        cancelado: Arc<AtomicBool>,
        enviado: Arc<Mutex<String>>,
    }

    struct ConnFalsa {
        rx_liberar: Arc<Mutex<mpsc::Receiver<Resposta>>>,
        cancelado: Arc<AtomicBool>,
        enviado: Arc<Mutex<String>>,
    }

    impl ConexaoHttp for ConnFalsa {
        fn preparar(&mut self, _prazo: Duration, _cancelar: &Cancelamento) -> Result<(), ErroRede> {
            Ok(())
        }

        fn post_json(
            &mut self,
            _caminho: &str,
            _cabecalhos: &[(&str, &str)],
            corpo: &[u8],
            prazo: Duration,
            cancelar: &Cancelamento,
        ) -> Result<Resposta, ErroRede> {
            *self.enviado.lock().unwrap() = String::from_utf8_lossy(corpo).into_owned();
            let fim = Instant::now() + prazo;
            while Instant::now() < fim {
                if cancelar.cancelado() {
                    self.cancelado.store(true, Ordering::Release);
                    return Err(ErroRede::Cancelado);
                }
                if let Ok(resp) = self
                    .rx_liberar
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_millis(5))
                {
                    return Ok(resp);
                }
            }
            Err(ErroRede::Prazo)
        }
    }

    impl FabricaHttp for FabricaHttpFalsa {
        type Conn = ConnFalsa;

        fn conectar(&self, _destino: &Destino) -> Result<ConnFalsa, ErroRede> {
            Ok(ConnFalsa {
                rx_liberar: Arc::clone(&self.rx_liberar),
                cancelado: Arc::clone(&self.cancelado),
                enviado: Arc::clone(&self.enviado),
            })
        }
    }

    struct RelogioFixo;
    impl Relogio for RelogioFixo {
        fn agora(&self) -> f64 {
            100.0
        }
    }

    #[test]
    fn prova_7_escolhedor_com_router_falso() {
        let ep = Some(Endpoint {
            destino: Destino::https("127.0.0.1"),
            caminho: "/v1/decisions".to_owned(),
            nome: "Falso".to_owned(),
        });

        // 1) Sem chave -> indisponível
        let (tx0, rx0) = mpsc::channel();
        drop(tx0);
        let r_sem_chave = Arc::new(Router::com_dependencias(
            "openrouter",
            ep.clone(),
            FabricaHttpFalsa {
                rx_liberar: Arc::new(Mutex::new(rx0)),
                cancelado: Arc::new(AtomicBool::new(false)),
                enviado: Arc::default(),
            },
            RelogioFixo,
            Arc::new(|_| None),
        ));
        let mut esc_sem = Escolhedor::novo(r_sem_chave);
        assert!(!esc_sem.available());
        assert!(esc_sem.submit("abre o chrome").is_none());

        // 2) Com chave: ainda não, ocupado, pronto
        let (tx, rx) = mpsc::channel();
        let cancelado = Arc::new(AtomicBool::new(false));
        let enviado: Arc<Mutex<String>> = Arc::default();
        let router = Arc::new(Router::com_dependencias(
            "openrouter",
            ep,
            FabricaHttpFalsa {
                rx_liberar: Arc::new(Mutex::new(rx)),
                cancelado: Arc::clone(&cancelado),
                enviado: Arc::clone(&enviado),
            },
            RelogioFixo,
            Arc::new(|_| Some(Chave::nova("chave-teste".to_owned()))),
        ));
        let mut esc = Escolhedor::novo(Arc::clone(&router));
        assert!(esc.available());

        let mut pend = esc
            .submit("muda para a proxima aba")
            .expect("deveria aceitar");
        assert!(pend().is_none(), "ainda não respondeu");
        assert!(!esc.available(), "ocupado durante o pedido");
        assert!(esc.submit("abre uma nova aba").is_none(), "ocupado recusa");

        let corpo =
            br#"{"answers":{"navigation":{"type":"choice","choice":"next","confidence":0.99}}}"#
                .to_vec();
        tx.send(Resposta { status: 200, corpo }).unwrap();

        let mut resposta = None;
        for _ in 0..50 {
            if let Some(r) = pend() {
                resposta = Some(r);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            resposta.flatten().map(|a| a.what),
            Some(Do::Hotkey("ctrl+tab".to_owned()))
        );

        // Espera liberar o slot ocupado
        for _ in 0..40 {
            if esc.available() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(esc.available());

        // 3) choose com imagem e opções
        let opcoes = vec![("a".to_owned(), "Botão A".to_owned())];
        let pic = Picture {
            mime: "image/jpeg",
            bytes: vec![0xFF, 0xD8, 0xFF],
        };
        let mut pend3 = esc
            .choose(Question {
                task: "clica no A",
                choices: &opcoes,
                instructions: "escolha",
                picture: Some(&pic),
                timeout: Duration::from_millis(500),
            })
            .expect("choose deveria aceitar");
        let corpo_choose =
            br#"{"answers":{"navigation":{"type":"choice","choice":"a","confidence":0.99}}}"#
                .to_vec();
        tx.send(Resposta {
            status: 200,
            corpo: corpo_choose,
        })
        .unwrap();
        let mut escolhido = None;
        for _ in 0..50 {
            if let Some(r) = pend3() {
                escolhido = Some(r);
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(escolhido, Some(Some("a".to_owned())));
        assert!(
            enviado
                .lock()
                .unwrap()
                .contains(&quadro::base64(&pic.bytes))
        );

        for _ in 0..40 {
            if esc.available() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(esc.available());

        // 4) Solto antes da hora -> cancela o pedido em andamento
        let pend2 = esc.submit("abre uma nova aba").expect("deveria aceitar");
        drop(pend2);
        for _ in 0..60 {
            if cancelado.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            cancelado.load(Ordering::Acquire),
            "soltar Pending deve cancelar o Router"
        );
        router.close();
    }

    // --- Prova 8: RelogioReal::sleep cancela em até 20 ms

    #[test]
    fn prova_8_relogio_sleep_cancela_rapido() {
        let relogio = RelogioReal::novo();
        let cancel = Cancelamento::novo();
        assert!(relogio.sleep(Duration::from_millis(5), &cancel));

        let c2 = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let th = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            let momento = Instant::now();
            c2.cancelar();
            let _ = tx.send(momento);
        });
        let terminou_no_prazo = relogio.sleep(Duration::from_secs(5), &cancel);
        let acordou = Instant::now();
        let momento_cancel = rx.recv().unwrap();
        th.join().unwrap();

        assert!(!terminou_no_prazo);
        let atraso = acordou.saturating_duration_since(momento_cancel);
        assert!(
            atraso <= Duration::from_millis(20),
            "atraso de cancelamento: {atraso:?}"
        );
    }

    // --- Prova 9: criar e soltar 20x com enable_uia ligado e desligado

    #[test]
    fn prova_9_criar_usar_e_soltar_sem_vazar() {
        if !em_processo_proprio("prova_9_criar_usar_e_soltar_sem_vazar") {
            return;
        }
        const AQUECIMENTO: usize = 3;
        const MEDIDOS: usize = 20;
        let realces = realces_teste();
        let dir = pasta_temp("p9");

        for uia_on in [false, true] {
            let mut cfg = Config::default();
            cfg.enable_uia = uia_on;
            cfg.enable_decisions = false;
            let cfg = Arc::new(cfg);
            let novo = {
                let (realces, dir) = (realces.clone(), dir.clone());
                move || {
                    let t = Instant::now();
                    let opcoes = OpcoesCorpo {
                        config: Arc::clone(&cfg),
                        pasta_dados: dir.clone(),
                        realces: realces.clone(),
                        janelas_noclip: Box::new(Vec::new),
                        router: None,
                        agentes: Central::nova(
                            noclip_win::agente::OpcoesAgentes::reais(dir.clone(), None),
                            Box::new(|_| {}),
                        ),
                        leitura_presa: Arc::default(),
                    };
                    // A pasta de aplicativos do Windows abre dezenas de threads de reserva e
                    // esconderia um vazamento nosso: aqui o catálogo é de mentira.
                    let programas = Programas::with_hooks(
                        dir.clone(),
                        Vec::new(),
                        Arc::new(Vec::new),
                        Arc::new(|_| panic!("a prova não abre programa")),
                    );
                    let corpo = montar(opcoes, programas).unwrap();
                    (corpo, t.elapsed())
                }
            };

            // Na própria thread, como a do motor.
            let (antes, depois, pior_criar, pior_aquecer) = thread::spawn(move || {
                let mut pior_criar = Duration::ZERO;
                let mut pior_aquecer = Duration::ZERO;
                let mut ciclos = |n: usize| {
                    for _ in 0..n {
                        let (mut corpo, tempo) = novo();
                        pior_criar = pior_criar.max(tempo);
                        let t = Instant::now();
                        (corpo.aquecer)(&Cancelamento::novo());
                        pior_aquecer = pior_aquecer.max(t.elapsed());
                        let _ = corpo.screen.mark();
                        let _ = corpo.screen.app_names(Duration::from_secs(5));
                        if !uia_on {
                            let area = Rect {
                                left: 0,
                                top: 0,
                                right: 10,
                                bottom: 10,
                            };
                            assert!(!corpo.screen.focused(None).available);
                            assert!(!corpo.screen.at_point(10, 10).available);
                            assert!(corpo.screen.elements(0, area, &[]).is_empty());
                        }
                    }
                    thread::sleep(Duration::from_millis(300));
                    (contar_handles() as usize, contar_threads())
                };
                let antes = ciclos(AQUECIMENTO);
                let depois = ciclos(MEDIDOS);
                (antes, depois, pior_criar, pior_aquecer)
            })
            .join()
            .unwrap();

            eprintln!(
                "[prova_9 uia={uia_on}] pior criar={pior_criar:?} | pior aquecer={pior_aquecer:?} | (alças, threads) {antes:?} -> {depois:?}"
            );
            assert!(
                // 400 ms é o prazo da leitura do foco quando o programa da frente não responde.
                pior_aquecer <= Duration::from_millis(600),
                "aquecer levou {pior_aquecer:?} (uia={uia_on})"
            );
            assert!(
                depois.0 < antes.0 + MEDIDOS / 2 && depois.1 < antes.1 + MEDIDOS / 4,
                "sobraram alças ou threads (uia={uia_on}): {antes:?} -> {depois:?}"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
