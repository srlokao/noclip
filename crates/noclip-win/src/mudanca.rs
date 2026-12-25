//! Aviso de mudança na tela via DXGI Desktop Duplication (sem copiar textura).
//!
//! Cria uma thread `NoclipTela` por monitor, só durante uma tarefa. Na dúvida (thread iniciando,
//! acesso perdido, monitor apagado, região fora dos monitores vigiados, histórico descartado), responde sempre
//! `None` ou `Some(true)`, nunca `Some(false)`.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::cancelamento::{Acordar, Cancelado, Cancelamento};
use noclip_core::contrato::Rect;
use windows::Win32::Foundation::{HANDLE, HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication,
};
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING, PowerSettingRegisterNotification,
};
use windows::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS;
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE};
use windows::core::Interface;

/// Capacidade fixa do histórico circular de retângulos sujos.
pub const CAPACIDADE_HISTORICO: usize = 8192;

/// Timeout curto do `AcquireNextFrame` para o `Drop` terminar bem abaixo de 150 ms.
const TIMEOUT_QUADRO_MS: u32 = 25;

/// Espera crescente ao perder acesso ou ter duplicação recusada (250 ms até 2 s).
const BACKOFF_INICIAL: Duration = Duration::from_millis(250);
const BACKOFF_MAXIMO: Duration = Duration::from_secs(2);

/// Posição no histórico de mudanças pega ANTES de fotografar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marca {
    seq: u64,
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Descrição de um monitor vigiado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoMonitor {
    pub rect: Rect,
    pub girado: bool,
}

/// Resultado de um passo de leitura em uma `FonteMonitor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventoQuadro {
    /// Prazo curto esgotado sem novo quadro.
    Silencio,
    /// Quadro adquirido com os retângulos alterados em coordenadas da tela virtual.
    /// Vetor vazio significa que só o cursor do mouse se moveu (não conta como mudança).
    Mudancas(Vec<Rect>),
    /// Acesso perdido ou duplicação recusada: deve soltar e tentar recriar com backoff.
    Perdido,
}

/// Fonte de quadros de um monitor, isolando o DXGI para testes com fonte falsa.
pub trait FonteMonitor: 'static {
    fn proximo(&mut self, timeout_ms: u32) -> EventoQuadro;
}

/// Fábrica que enumera monitores e cria a `FonteMonitor` de cada um.
pub trait FabricaMonitores: Send + Sync + 'static {
    type Fonte: FonteMonitor;

    fn listar(&self) -> Vec<InfoMonitor>;
    fn abrir(&self, indice: usize) -> Option<(InfoMonitor, Self::Fonte)>;
}

struct EstadoMonitor {
    rect: Rect,
    ativo: bool,
    invalido_ate_seq: u64,
}

struct EntradaHistorico {
    seq: u64,
    rect: Rect,
}

struct EstadoCompartilhado {
    seq: u64,
    descartado_ate_seq: u64,
    historico: VecDeque<EntradaHistorico>,
    monitores: Vec<EstadoMonitor>,
    parar: bool,
}

impl EstadoCompartilhado {
    fn novo(infos: &[InfoMonitor]) -> Self {
        let monitores = infos
            .iter()
            .map(|info| EstadoMonitor {
                rect: info.rect,
                ativo: false,
                invalido_ate_seq: 0,
            })
            .collect();
        Self {
            seq: 0,
            descartado_ate_seq: 0,
            historico: VecDeque::with_capacity(CAPACIDADE_HISTORICO),
            monitores,
            parar: false,
        }
    }

    fn marcar_ativo(&mut self, idx: usize, rect: Rect) {
        self.seq = self.seq.saturating_add(1);
        if let Some(m) = self.monitores.get_mut(idx) {
            m.rect = rect;
            m.ativo = true;
            m.invalido_ate_seq = self.seq;
        }
    }

    fn marcar_perdido(&mut self, idx: usize) {
        self.seq = self.seq.saturating_add(1);
        if let Some(m) = self.monitores.get_mut(idx) {
            m.ativo = false;
            m.invalido_ate_seq = self.seq;
        }
    }

    fn registrar_mudancas(&mut self, rects: &[Rect]) {
        if rects.is_empty() {
            return;
        }
        self.seq = self.seq.saturating_add(1);
        let seq = self.seq;
        for &rect in rects {
            if rect.right <= rect.left || rect.bottom <= rect.top {
                continue;
            }
            if self.historico.len() == CAPACIDADE_HISTORICO
                && let Some(antigo) = self.historico.pop_front()
            {
                self.descartado_ate_seq = self.descartado_ate_seq.max(antigo.seq);
            }
            self.historico.push_back(EntradaHistorico { seq, rect });
        }
    }

    fn mudou(&self, marca: Marca, regiao: Rect, ignorar: Option<Rect>) -> Option<bool> {
        if regiao.right <= regiao.left || regiao.bottom <= regiao.top {
            return None;
        }
        // A região inteira precisa estar coberta por monitores atualmente ativos.
        let ativos: Vec<Rect> = self
            .monitores
            .iter()
            .filter(|m| m.ativo)
            .map(|m| m.rect)
            .collect();
        if !regiao_coberta(regiao, &ativos) {
            return None;
        }
        // Nenhum monitor que intersecciona a região pode ter reiniciado ou perdido acesso desde `marca`.
        for m in &self.monitores {
            if retangulos_tocam(m.rect, regiao) && marca.seq < m.invalido_ate_seq {
                return None;
            }
        }
        // Se algum evento posterior à `marca` foi descartado do histórico circular, não podemos dizer false.
        if marca.seq < self.descartado_ate_seq {
            return None;
        }
        for ev in self.historico.iter().rev() {
            if ev.seq <= marca.seq {
                break;
            }
            if afeta_fora_de_ignorar(ev.rect, regiao, ignorar) {
                return Some(true);
            }
        }
        Some(false)
    }
}

struct Compartilhado {
    estado: Mutex<EstadoCompartilhado>,
    cv_evento: Condvar,
    cv_parar: Condvar,
}

impl Compartilhado {
    /// Muda o estado e acorda quem espera uma mudança.
    fn avisar(&self, f: impl FnOnce(&mut EstadoCompartilhado)) {
        f(&mut travar(&self.estado));
        self.cv_evento.notify_all();
    }

    fn deve_parar(&self) -> bool {
        travar(&self.estado).parar
    }

    /// Espera `dur` ou o pedido de parar; devolve `true` se é para parar.
    fn esperar_parada(&self, dur: Duration) -> bool {
        let (g, _) = self
            .cv_parar
            .wait_timeout_while(travar(&self.estado), dur, |e| !e.parar)
            .unwrap_or_else(PoisonError::into_inner);
        g.parar
    }
}

impl Acordar for Compartilhado {
    fn acordar(&self) {
        // Com o estado travado, quem espera já dorme ou ainda vai conferir o cancelamento.
        let _estado = travar(&self.estado);
        self.cv_evento.notify_all();
    }
}

/// Vigia os monitores via DXGI Desktop Duplication e responde se uma região mudou desde `marca()`.
pub struct AvisoDeTela {
    comum: Arc<Compartilhado>,
    threads: Vec<JoinHandle<()>>,
}

impl AvisoDeTela {
    /// Inicia a vigilância em todos os monitores reais conectados ao desktop.
    pub fn iniciar() -> Self {
        Self::iniciar_com_fabrica_e_backoff(FabricaDxgi, BACKOFF_INICIAL, BACKOFF_MAXIMO)
    }

    /// Inicia com outra fábrica e outra espera entre tentativas (testes com fonte falsa).
    pub fn iniciar_com_fabrica_e_backoff<F: FabricaMonitores>(
        fabrica: F,
        backoff_inicial: Duration,
        backoff_maximo: Duration,
    ) -> Self {
        let fabrica = Arc::new(fabrica);
        let infos = fabrica.listar();
        let comum = Arc::new(Compartilhado {
            estado: Mutex::new(EstadoCompartilhado::novo(&infos)),
            cv_evento: Condvar::new(),
            cv_parar: Condvar::new(),
        });
        let threads = (0..infos.len())
            .filter_map(|idx| {
                let (fabrica, comum) = (Arc::clone(&fabrica), Arc::clone(&comum));
                thread::Builder::new()
                    .name("NoclipTela".to_owned())
                    .spawn(move || {
                        rodar_monitor(idx, &*fabrica, &comum, backoff_inicial, backoff_maximo);
                    })
                    .ok()
            })
            .collect();
        Self { comum, threads }
    }

    /// Pega uma marca do histórico ANTES de fotografar.
    pub fn marca(&self) -> Marca {
        Marca {
            seq: travar(&self.comum.estado).seq,
        }
    }

    /// Pergunta se `regiao` mudou desde `marca`, ignorando mudanças totalmente contidas em `ignorar`.
    /// `None` significa "não sei" (na dúvida, nunca retorna `Some(false)`).
    pub fn mudou(&self, marca: Marca, regiao: Rect, ignorar: Option<Rect>) -> Option<bool> {
        travar(&self.comum.estado).mudou(marca, regiao, ignorar)
    }

    /// Espera até `prazo` que `regiao` mude (fora de `ignorar`), que o estado fique desconhecido
    /// (`None`) ou que `cancelar` seja acionado. Cancelar acorda imediatamente.
    pub fn esperar_mudanca(
        &self,
        marca: Marca,
        regiao: Rect,
        ignorar: Option<Rect>,
        prazo: Duration,
        cancelar: &Cancelamento,
    ) -> Result<Option<bool>, Cancelado> {
        cancelar.registrar(&self.comum);
        let inicio = Instant::now();
        let mut estado = travar(&self.comum.estado);
        loop {
            if cancelar.cancelado() {
                return Err(Cancelado);
            }
            let resposta = estado.mudou(marca, regiao, ignorar);
            let restante = prazo.saturating_sub(inicio.elapsed());
            if resposta != Some(false) || restante.is_zero() {
                return Ok(resposta);
            }
            (estado, _) = self
                .comum
                .cv_evento
                .wait_timeout(estado, restante)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for AvisoDeTela {
    fn drop(&mut self) {
        travar(&self.comum.estado).parar = true;
        self.comum.cv_parar.notify_all();
        for h in self.threads.drain(..) {
            let _ = h.join();
        }
    }
}

fn rodar_monitor<F: FabricaMonitores>(
    idx: usize,
    fabrica: &F,
    comum: &Compartilhado,
    backoff_inicial: Duration,
    backoff_maximo: Duration,
) {
    let mut backoff = backoff_inicial;
    while !comum.deve_parar() {
        if let Some((info, mut fonte)) = fabrica.abrir(idx) {
            backoff = backoff_inicial;
            comum.avisar(|e| e.marcar_ativo(idx, info.rect));
            loop {
                if comum.deve_parar() {
                    return;
                }
                match fonte.proximo(TIMEOUT_QUADRO_MS) {
                    EventoQuadro::Silencio => {}
                    EventoQuadro::Mudancas(rects) if rects.is_empty() => {}
                    EventoQuadro::Mudancas(_) if info.girado => {
                        comum.avisar(|e| e.registrar_mudancas(&[info.rect]));
                    }
                    EventoQuadro::Mudancas(rects) => {
                        comum.avisar(|e| e.registrar_mudancas(&rects));
                    }
                    EventoQuadro::Perdido => break,
                }
            }
        }
        comum.avisar(|e| e.marcar_perdido(idx));
        if comum.esperar_parada(backoff) {
            return;
        }
        backoff = (backoff * 2).min(backoff_maximo);
    }
}

// ---------------------------------------------------------------------------
// Geometria de retângulos
// ---------------------------------------------------------------------------

fn retangulos_tocam(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

fn intersecao(a: Rect, b: Rect) -> Option<Rect> {
    let left = a.left.max(b.left);
    let top = a.top.max(b.top);
    let right = a.right.min(b.right);
    let bottom = a.bottom.min(b.bottom);
    if left < right && top < bottom {
        Some(Rect {
            left,
            top,
            right,
            bottom,
        })
    } else {
        None
    }
}

fn afeta_fora_de_ignorar(mudado: Rect, regiao: Rect, ignorar: Option<Rect>) -> bool {
    let Some(inter) = intersecao(mudado, regiao) else {
        return false;
    };
    let Some(cap) = ignorar else {
        return true;
    };
    // Só ignora se a parte alterada dentro da região estiver 100% contida em `cap`.
    !(inter.left >= cap.left
        && inter.top >= cap.top
        && inter.right <= cap.right
        && inter.bottom <= cap.bottom)
}

/// Verifica se `regiao` está 100% coberta pela união dos retângulos em `coberturas`.
fn regiao_coberta(regiao: Rect, coberturas: &[Rect]) -> bool {
    let mut restante = vec![regiao];
    for &cob in coberturas {
        if restante.is_empty() {
            return true;
        }
        let mut proximo = Vec::new();
        for r in restante {
            subtrair_retangulo(r, cob, &mut proximo);
        }
        restante = proximo;
    }
    restante.is_empty()
}

fn subtrair_retangulo(r: Rect, corte: Rect, out: &mut Vec<Rect>) {
    let Some(inter) = intersecao(r, corte) else {
        out.push(r);
        return;
    };
    // Faixa acima
    if r.top < inter.top {
        out.push(Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: inter.top,
        });
    }
    // Faixa abaixo
    if inter.bottom < r.bottom {
        out.push(Rect {
            left: r.left,
            top: inter.bottom,
            right: r.right,
            bottom: r.bottom,
        });
    }
    // Faixa à esquerda
    if r.left < inter.left {
        out.push(Rect {
            left: r.left,
            top: inter.top,
            right: inter.left,
            bottom: inter.bottom,
        });
    }
    // Faixa à direita
    if inter.right < r.right {
        out.push(Rect {
            left: inter.right,
            top: inter.top,
            right: r.right,
            bottom: inter.bottom,
        });
    }
}

// ---------------------------------------------------------------------------
// Implementação DXGI real
// ---------------------------------------------------------------------------

struct FabricaDxgi;

struct SaidaDxgi {
    adapter_idx: u32,
    output_idx: u32,
    info: InfoMonitor,
}

fn enumerar_saidas_dxgi() -> Vec<SaidaDxgi> {
    let mut out = Vec::new();
    // SAFETY: `CreateDXGIFactory1` e enumeração de adaptadores/saídas são chamadas COM válidas.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return out;
        };
        let mut a_idx = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(a_idx) {
            let mut o_idx = 0u32;
            while let Ok(output) = adapter.EnumOutputs(o_idx) {
                if let Ok(desc) = output.GetDesc()
                    && desc.AttachedToDesktop.as_bool()
                {
                    let r = desc.DesktopCoordinates;
                    if r.right > r.left && r.bottom > r.top {
                        let girado = desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                            && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED;
                        out.push(SaidaDxgi {
                            adapter_idx: a_idx,
                            output_idx: o_idx,
                            info: InfoMonitor {
                                rect: Rect {
                                    left: r.left,
                                    top: r.top,
                                    right: r.right,
                                    bottom: r.bottom,
                                },
                                girado,
                            },
                        });
                    }
                }
                o_idx += 1;
            }
            a_idx += 1;
        }
    }
    out
}

struct FonteDxgi {
    _device: ID3D11Device,
    dupl: IDXGIOutputDuplication,
    info: InfoMonitor,
    move_buf: Vec<DXGI_OUTDUPL_MOVE_RECT>,
    dirty_buf: Vec<RECT>,
}

/// `None` enquanto o Windows não responde; aí a tela conta como apagada.
static TELA_LIGADA: Mutex<Option<bool>> = Mutex::new(None);
static TELA_RESPONDEU: Condvar = Condvar::new();

/// O primeiro aviso chega cerca de 1 ms depois do registro.
const PRAZO_PRIMEIRO_AVISO: Duration = Duration::from_millis(100);

unsafe extern "system" fn ao_mudar_energia(
    _contexto: *const c_void,
    tipo: u32,
    dados: *const c_void,
) -> u32 {
    if tipo == PBT_POWERSETTINGCHANGE && !dados.is_null() {
        // SAFETY: neste aviso `dados` aponta para `POWERBROADCAST_SETTING` durante a chamada, e o
        // valor desta configuração é um `u32` que começa em `Data`.
        let valor = unsafe {
            let ajuste = dados.cast::<POWERBROADCAST_SETTING>();
            (&raw const (*ajuste).Data).cast::<u32>().read_unaligned()
        };
        *travar(&TELA_LIGADA) = Some(valor != 0);
        TELA_RESPONDEU.notify_all();
    }
    0
}

/// Com o monitor apagado o DXGI fica em silêncio, mas as janelas continuam mudando e a foto vê.
pub fn tela_ligada() -> bool {
    static REGISTRO: Once = Once::new();
    REGISTRO.call_once(|| {
        // Vale até o programa acabar, por isso nada é desfeito.
        let pedido = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(ao_mudar_energia),
            Context: std::ptr::null_mut(),
        }));
        let mut registro = std::ptr::null_mut();
        // SAFETY: `pedido` e a função vivem até o fim do programa, e `registro` é gravável.
        let _ = unsafe {
            PowerSettingRegisterNotification(
                &GUID_SESSION_DISPLAY_STATUS,
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(std::ptr::from_mut(pedido).cast()),
                &mut registro,
            )
        };
        let _ = TELA_RESPONDEU.wait_timeout_while(
            travar(&TELA_LIGADA),
            PRAZO_PRIMEIRO_AVISO,
            |ligada| ligada.is_none(),
        );
    });
    *travar(&TELA_LIGADA) == Some(true)
}

impl FabricaMonitores for FabricaDxgi {
    type Fonte = FonteDxgi;

    fn listar(&self) -> Vec<InfoMonitor> {
        enumerar_saidas_dxgi().into_iter().map(|s| s.info).collect()
    }

    fn abrir(&self, indice: usize) -> Option<(InfoMonitor, Self::Fonte)> {
        if !tela_ligada() {
            return None;
        }
        let saidas = enumerar_saidas_dxgi();
        let alvo = saidas.get(indice)?;
        // SAFETY: cria dispositivo D3D11 próprio na thread do monitor e duplica a saída selecionada.
        unsafe {
            let factory = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapters1(alvo.adapter_idx).ok()?;
            let output = adapter.EnumOutputs(alvo.output_idx).ok()?;
            let desc = output.GetDesc().ok()?;
            let r = desc.DesktopCoordinates;
            if !desc.AttachedToDesktop.as_bool() || r.right <= r.left || r.bottom <= r.top {
                return None;
            }
            let info = InfoMonitor {
                rect: Rect {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                girado: desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                    && desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED,
            };

            let mut device: Option<ID3D11Device> = None;
            let levels = [D3D_FEATURE_LEVEL_11_0];
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )
            .ok()?;
            let device = device?;
            let output1: IDXGIOutput1 = output.cast().ok()?;
            let dupl = output1.DuplicateOutput(&device).ok()?;
            Some((
                info,
                FonteDxgi {
                    _device: device,
                    dupl,
                    info,
                    move_buf: vec![DXGI_OUTDUPL_MOVE_RECT::default(); 64],
                    dirty_buf: vec![RECT::default(); 256],
                },
            ))
        }
    }
}

impl FonteDxgi {
    /// Retângulos do quadro adquirido. `None` se o Windows não os entregou.
    fn retangulos(&mut self, bytes_metadados: usize) -> Option<Vec<Rect>> {
        let (ox, oy) = (self.info.rect.left, self.info.rect.top);
        let na_tela = |r: RECT| Rect {
            left: ox + r.left,
            top: oy + r.top,
            right: ox + r.right,
            bottom: oy + r.bottom,
        };
        let mut rects = Vec::new();

        let n = bytes_metadados.div_ceil(size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        if n > self.move_buf.len() {
            self.move_buf.resize(n, DXGI_OUTDUPL_MOVE_RECT::default());
        }
        let mut bytes = 0u32;
        // SAFETY: o tamanho passado é o de `move_buf`, e o quadro está adquirido.
        unsafe {
            self.dupl.GetFrameMoveRects(
                size_of_val(&self.move_buf[..]) as u32,
                self.move_buf.as_mut_ptr(),
                &mut bytes,
            )
        }
        .ok()?;
        for m in &self.move_buf[..bytes as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()] {
            let (de, para) = (m.SourcePoint, m.DestinationRect);
            rects.push(na_tela(RECT {
                left: de.x,
                top: de.y,
                right: de.x + para.right - para.left,
                bottom: de.y + para.bottom - para.top,
            }));
            rects.push(na_tela(para));
        }

        let n = bytes_metadados.div_ceil(size_of::<RECT>());
        if n > self.dirty_buf.len() {
            self.dirty_buf.resize(n, RECT::default());
        }
        // SAFETY: o tamanho passado é o de `dirty_buf`, e o quadro está adquirido.
        unsafe {
            self.dupl.GetFrameDirtyRects(
                size_of_val(&self.dirty_buf[..]) as u32,
                self.dirty_buf.as_mut_ptr(),
                &mut bytes,
            )
        }
        .ok()?;
        let sujos = &self.dirty_buf[..bytes as usize / size_of::<RECT>()];
        rects.extend(sujos.iter().map(|&r| na_tela(r)));
        Some(rects)
    }
}

impl FonteMonitor for FonteDxgi {
    fn proximo(&mut self, timeout_ms: u32) -> EventoQuadro {
        if !tela_ligada() {
            return EventoQuadro::Perdido;
        }
        let mut frame_info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource = None;
        // SAFETY: `self.dupl` é válido e `ReleaseFrame` é sempre chamado quando `AcquireNextFrame` retorna `Ok`.
        let hr = unsafe {
            self.dupl
                .AcquireNextFrame(timeout_ms, &mut frame_info, &mut resource)
        };
        match hr {
            Ok(()) => {
                // Solta a textura imediatamente sem copiá-la.
                drop(resource);
                // `LastPresentTime == 0` indica apenas atualização do ponteiro do mouse.
                let rects = if frame_info.LastPresentTime == 0 {
                    Vec::new()
                } else {
                    // Sem a lista do que mudou, conta o monitor inteiro.
                    self.retangulos(frame_info.TotalMetadataBufferSize as usize)
                        .filter(|r| !r.is_empty())
                        .unwrap_or_else(|| vec![self.info.rect])
                };
                // SAFETY: corresponde ao `AcquireNextFrame` bem-sucedido acima.
                if unsafe { self.dupl.ReleaseFrame() }.is_err() {
                    return EventoQuadro::Perdido;
                }
                EventoQuadro::Mudancas(rects)
            }
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => EventoQuadro::Silencio,
            Err(_) => EventoQuadro::Perdido,
        }
    }
}
