use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::sync::{Once, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::config::Config;
use noclip_core::contrato::{FocusInfo, Pattern, PointInfo, Rect, UIElement};
use noclip_core::elementos::{
    ArvoreControle, BUSY_COOLDOWN_MS, CachedControl, DOCUMENT_TYPE, EstadoVarredura, MAX_DEPTH,
    MIN_TIMEOUT_MS, TAB_ITEM_TYPE, TAB_MAX_VISITED, TIMEOUT_HRESULT, clean_name, compact_list,
    control_type_name, floor_div2, is_editable_role, rect_intersection, rect_intersects,
    varrer_subarvore,
};
use windows::Win32::Foundation::{
    HWND, LPARAM, POINT, RECT, RPC_E_CHANGED_MODE, S_FALSE, S_OK, VARIANT_BOOL,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
    CoInitializeEx, CoUninitialize, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetDim, SafeArrayGetElemsize, SafeArrayGetLBound,
    SafeArrayGetUBound, SafeArrayGetVartype, SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{VARENUM, VARIANT, VT_ARRAY, VT_BOOL, VT_I4, VT_R8, VT_UI4};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation2, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationSelectionItemPattern, TreeScope_Children, TreeScope_Subtree,
    UIA_BoundingRectanglePropertyId, UIA_ClickablePointPropertyId, UIA_ControlTypePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_IsEnabledPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId, UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_IsPasswordPropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId, UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId, UIA_NamePropertyId, UIA_NativeWindowHandlePropertyId,
    UIA_PROPERTY_ID, UIA_RuntimeIdPropertyId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemPatternId, UIA_ToggleToggleStatePropertyId, UIA_ValueIsReadOnlyPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOT, GW_OWNER, GetAncestor, GetClassNameW,
    GetForegroundWindow, GetWindow, GetWindowRect, GetWindowThreadProcessId, IsChild, IsIconic,
    IsWindowVisible, WindowFromPoint,
};
use windows::core::{BOOL, HRESULT, Interface};

const DEFAULT_UIA_TIMEOUT_MS: u32 = 1000;
/// Prazo total das conferências de um controle só, feitas logo antes de agir.
const CONFERENCIA: Duration = Duration::from_millis(400);
/// Quanto tempo uma janela que falhou inteira é lida só pela página embutida.
const SO_PAGINA: Duration = Duration::from_secs(300);
const MAX_RUNTIME_ID_LEN: usize = 64;

const AREA_PROPERTIES: &[UIA_PROPERTY_ID] = &[
    UIA_BoundingRectanglePropertyId,
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_RuntimeIdPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_ClickablePointPropertyId,
];

const TAB_PROPERTIES: &[UIA_PROPERTY_ID] = &[
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_RuntimeIdPropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
];

/// Aba encontrada na árvore UIA, com a referência ao elemento para seleção ou ponto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabElement<E = IUIAutomationElement> {
    pub element: E,
    pub name: String,
    pub selected: bool,
    pub runtime_id: Vec<i32>,
}

/// O que conferir antes de agir.
pub enum Alvo<'a, E> {
    /// O controle com o foco do teclado.
    Foco,
    /// O controle neste ponto da tela.
    Ponto(i32, i32),
    /// Um controle já lido, da janela dada.
    Controle(&'a E, isize),
}

/// Como está agora um controle só. Nunca traz o valor de um campo; em senha, nem o nome.
pub struct Leitura {
    /// Sem resposta, vale como senha: na dúvida, não mostra.
    pub is_password: bool,
    pub offscreen: bool,
    pub enabled: Option<bool>,
    pub control_type: Option<i32>,
    pub name: String,
    pub native_hwnd: isize,
    pub rect: Option<Rect>,
    pub clickable: Option<(i32, i32)>,
    pub runtime_id: Vec<i32>,
    pub patterns: Vec<Pattern>,
}

impl Leitura {
    /// Nome curto para mostrar; vazio em senha, venha o que vier.
    fn nome(&self) -> String {
        if self.is_password {
            return String::new();
        }
        clean_name(&self.name, 80)
    }
}

/// Leitura que passou do prazo: o que era e em qual janela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Presa {
    Janela(isize),
    Foco(isize),
    Ponto(isize),
    Controle(isize),
}

/// Erro simplificado das chamadas à UI Automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiaError {
    Timeout,
    Other,
}

fn classificar_erro(err: &windows::core::Error) -> UiaError {
    if (err.code().0 as u32) == TIMEOUT_HRESULT {
        UiaError::Timeout
    } else {
        UiaError::Other
    }
}

#[inline]
fn to_hwnd(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}

#[inline]
fn rect_valido(r: RECT) -> Option<Rect> {
    if r.right > r.left && r.bottom > r.top {
        Some(Rect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    } else {
        None
    }
}

fn toggle_state_from_i32(st: i32) -> Option<bool> {
    match st {
        1 => Some(true),
        0 => Some(false),
        _ => None,
    }
}

fn expand_open_from_i32(ec: i32) -> bool {
    matches!(ec, 1 | 2)
}

#[inline]
fn var_vt(v: &VARIANT) -> VARENUM {
    // SAFETY: `vt` é o discriminante válido de qualquer `VARIANT` inicializado pelo COM.
    unsafe { v.Anonymous.Anonymous.vt }
}

fn var_bool(v: &VARIANT) -> bool {
    if var_vt(v) != VT_BOOL {
        return false;
    }
    // SAFETY: `vt == VT_BOOL`, portanto `boolVal` é o campo ativo da união.
    unsafe { v.Anonymous.Anonymous.Anonymous.boolVal != VARIANT_BOOL(0) }
}

fn var_i32(v: &VARIANT) -> Option<i32> {
    match var_vt(v) {
        VT_I4 => {
            // SAFETY: `vt == VT_I4`, portanto `lVal` é o campo ativo da união.
            Some(unsafe { v.Anonymous.Anonymous.Anonymous.lVal })
        }
        VT_UI4 => {
            // SAFETY: `vt == VT_UI4`, portanto `ulVal` é o campo ativo da união.
            Some(unsafe { v.Anonymous.Anonymous.Anonymous.ulVal } as i32)
        }
        _ => None,
    }
}

/// Garante `SafeArrayUnaccessData` em qualquer caminho de saída.
struct SafeArrayLock<'a> {
    sa: *mut SAFEARRAY,
    _lifetime: PhantomData<&'a SAFEARRAY>,
}

impl Drop for SafeArrayLock<'_> {
    fn drop(&mut self) {
        // SAFETY: `self.sa` foi travado por `SafeArrayAccessData` na criação deste guard.
        let _ = unsafe { SafeArrayUnaccessData(self.sa) };
    }
}

/// Lê um `SAFEARRAY` 1D de `i32` validando dimensão, tipo, tamanho de elemento e limites.
fn read_safearray_i32(psa: *mut SAFEARRAY) -> Vec<i32> {
    if psa.is_null() {
        return Vec::new();
    }
    // SAFETY: `psa` não é nulo; consultas de metadados são somente leitura sobre o SAFEARRAY.
    unsafe {
        if SafeArrayGetDim(psa) != 1 {
            return Vec::new();
        }
        if SafeArrayGetVartype(psa).ok() != Some(VT_I4) {
            return Vec::new();
        }
        if SafeArrayGetElemsize(psa) as usize != std::mem::size_of::<i32>() {
            return Vec::new();
        }
        let Ok(lb) = SafeArrayGetLBound(psa, 1) else {
            return Vec::new();
        };
        let Ok(ub) = SafeArrayGetUBound(psa, 1) else {
            return Vec::new();
        };
        if ub < lb {
            return Vec::new();
        }
        let count = i64::from(ub) - i64::from(lb) + 1;
        let Ok(len) = usize::try_from(count) else {
            return Vec::new();
        };
        if len == 0 || len > MAX_RUNTIME_ID_LEN {
            return Vec::new();
        }
        let mut ptr: *mut c_void = std::ptr::null_mut();
        if SafeArrayAccessData(psa, &mut ptr).is_err() || ptr.is_null() {
            return Vec::new();
        }
        let _lock = SafeArrayLock {
            sa: psa,
            _lifetime: PhantomData,
        };
        let base = ptr.cast::<i32>();
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            out.push(std::ptr::read_unaligned(base.add(i)));
        }
        out
    }
}

fn var_i32_array(v: &VARIANT) -> Vec<i32> {
    if var_vt(v).0 != (VT_ARRAY.0 | VT_I4.0) {
        return Vec::new();
    }
    // SAFETY: `vt == VT_ARRAY | VT_I4`, portanto `parray` é o campo ativo da união.
    let psa = unsafe { v.Anonymous.Anonymous.Anonymous.parray };
    read_safearray_i32(psa)
}

/// Lê um par `(f64, f64)` de um `VARIANT` de `ClickablePoint`, conferindo tipo e limites.
fn var_f64_pair(v: &VARIANT) -> Option<(f64, f64)> {
    let vt = var_vt(v).0;
    if vt == (VT_ARRAY.0 | VT_R8.0) {
        // SAFETY: `vt == VT_ARRAY | VT_R8`, portanto `parray` é o campo ativo da união.
        let psa = unsafe { v.Anonymous.Anonymous.Anonymous.parray };
        if psa.is_null() {
            return None;
        }
        // SAFETY: `psa` não é nulo; validamos dimensão, tipo, tamanho de elemento e contagem == 2.
        unsafe {
            if SafeArrayGetDim(psa) != 1 {
                return None;
            }
            if SafeArrayGetVartype(psa).ok() != Some(VT_R8) {
                return None;
            }
            if SafeArrayGetElemsize(psa) as usize != std::mem::size_of::<f64>() {
                return None;
            }
            let lb = SafeArrayGetLBound(psa, 1).ok()?;
            let ub = SafeArrayGetUBound(psa, 1).ok()?;
            if i64::from(ub) - i64::from(lb) + 1 != 2 {
                return None;
            }
            let mut ptr: *mut c_void = std::ptr::null_mut();
            if SafeArrayAccessData(psa, &mut ptr).is_err() || ptr.is_null() {
                return None;
            }
            let _lock = SafeArrayLock {
                sa: psa,
                _lifetime: PhantomData,
            };
            let base = ptr.cast::<f64>();
            let x = std::ptr::read_unaligned(base);
            let y = std::ptr::read_unaligned(base.add(1));
            return Some((x, y));
        }
    }
    if vt == (VT_ARRAY.0 | VT_I4.0) {
        let vals = var_i32_array(v);
        if vals.len() == 2 {
            return Some((f64::from(vals[0]), f64::from(vals[1])));
        }
    }
    None
}

/// Garante `CoUninitialize` apenas quando a inicialização COM foi nossa.
/// DEVE ser o último campo de `RealUia` para rodar depois de soltar todas as interfaces COM.
struct ComGuard {
    owned: bool,
}

impl ComGuard {
    /// Entra no MTA do processo. Se a thread já usa outro modo, segue nele, sem posse.
    fn mta() -> (Self, HRESULT) {
        // Sem isto, a última thread a sair desligaria o COM do processo inteiro. Se uma janela
        // nossa ainda responde a uma leitura nessa hora, o Windows derruba o programa.
        static MANTER_LIGADO: Once = Once::new();
        MANTER_LIGADO.call_once(|| {
            // SAFETY: sem pré-condições. O registro devolvido é esquecido de propósito: vale até
            // o processo acabar.
            let _ = unsafe { CoIncrementMTAUsage() };
        });
        // SAFETY: inicializa COM só para a thread atual; o `Drop` desfaz quando deu certo.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let owned = hr == S_OK || hr == S_FALSE;
        (Self { owned }, hr)
    }
}

/// Interfaces da UI Automation passando entre duas threads do mesmo MTA.
struct NoMta<T>(T);

// SAFETY: só vai para outra thread em `RealUia::com_prazo`, e só quando a thread do motor está no
// MTA. A thread auxiliar também entra no MTA, e ali o COM permite chamar e soltar a interface em
// qualquer thread.
unsafe impl<T> Send for NoMta<T> {}

impl<T> NoMta<T> {
    /// Consome o invólucro inteiro; num fechamento, `.0` levaria só o que está dentro.
    fn abrir(self) -> T {
        self.0
    }
}

fn ler_area(
    uia: &IUIAutomation,
    request: &IUIAutomationCacheRequest,
    hwnd: isize,
) -> Result<IUIAutomationElement, UiaError> {
    // SAFETY: `ElementFromHandleBuildCache` lê a subárvore visível em cache em uma chamada.
    unsafe { uia.ElementFromHandleBuildCache(to_hwnd(hwnd), request) }
        .map_err(|e| classificar_erro(&e))
}

/// Traz o controle e tudo que se quer saber dele em uma ida só ao outro programa.
fn ler_controle(
    uia: &IUIAutomation,
    request: &IUIAutomationCacheRequest,
    alvo: Alvo<'_, IUIAutomationElement>,
) -> Result<Leitura, UiaError> {
    // SAFETY: chamadas COM no MTA com interfaces vivas durante a chamada.
    let el = unsafe {
        match alvo {
            Alvo::Foco => uia.GetFocusedElementBuildCache(request),
            Alvo::Ponto(x, y) => uia.ElementFromPointBuildCache(POINT { x, y }, request),
            Alvo::Controle(el, _) => el.BuildUpdatedCache(request),
        }
    }
    .map_err(|e| classificar_erro(&e))?;

    // SAFETY: daqui em diante só se lê o cache local de `el`; `IsWindowVisible` valida o HWND.
    unsafe {
        let is_password = el.CachedIsPassword().map_or(true, |b| b.as_bool());
        let native_hwnd = el.CachedNativeWindowHandle().map_or(0, |h| h.0 as isize);
        // Um controle clássico escondido com `ShowWindow` nem sempre se diz fora da tela.
        let offscreen = el.CachedIsOffscreen().map_or(true, |b| b.as_bool())
            || (native_hwnd != 0 && !IsWindowVisible(to_hwnd(native_hwnd)).as_bool());
        let name = if is_password {
            String::new()
        } else {
            el.CachedName()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default()
        };
        Ok(Leitura {
            is_password,
            offscreen,
            enabled: el.CachedIsEnabled().ok().map(|b| b.as_bool()),
            control_type: el.CachedControlType().ok().map(|ct| ct.0),
            name,
            native_hwnd,
            rect: el.CachedBoundingRectangle().ok().and_then(rect_valido),
            clickable: ponto_em_cache(&el).map(|(x, y)| (x as i32, y as i32)),
            runtime_id: runtime_id_em_cache(&el),
            patterns: if is_password {
                Vec::new()
            } else {
                padroes_em_cache(&el)
            },
        })
    }
}

fn ponto_em_cache(el: &IUIAutomationElement) -> Option<(f64, f64)> {
    // SAFETY: leitura local de uma propriedade já em cache.
    let v = unsafe { el.GetCachedPropertyValue(UIA_ClickablePointPropertyId) }.ok()?;
    var_f64_pair(&v)
}

fn runtime_id_em_cache(el: &IUIAutomationElement) -> Vec<i32> {
    // SAFETY: leitura local de uma propriedade já em cache.
    unsafe { el.GetCachedPropertyValue(UIA_RuntimeIdPropertyId) }
        .map(|v| var_i32_array(&v))
        .unwrap_or_default()
}

/// O que dá para fazer com o controle. Nunca lê o valor de um campo, só se ele aceita escrita.
fn padroes_em_cache(el: &IUIAutomationElement) -> Vec<Pattern> {
    // SAFETY: leituras locais de propriedades já em cache.
    let ler = |prop: UIA_PROPERTY_ID| unsafe { el.GetCachedPropertyValue(prop) }.ok();
    let sim = |prop| ler(prop).is_some_and(|v| var_bool(&v));
    let numero = |prop| ler(prop).and_then(|v| var_i32(&v));

    let mut patterns = Vec::new();
    if sim(UIA_IsInvokePatternAvailablePropertyId) {
        patterns.push(Pattern::Invoke);
    }
    if sim(UIA_IsTogglePatternAvailablePropertyId) {
        let ligado = numero(UIA_ToggleToggleStatePropertyId).and_then(toggle_state_from_i32);
        patterns.push(Pattern::Toggle(ligado));
    }
    if sim(UIA_IsSelectionItemPatternAvailablePropertyId) {
        patterns.push(Pattern::Select(sim(UIA_SelectionItemIsSelectedPropertyId)));
    }
    if sim(UIA_IsExpandCollapsePatternAvailablePropertyId) {
        let aberto = numero(UIA_ExpandCollapseExpandCollapseStatePropertyId)
            .is_some_and(expand_open_from_i32);
        patterns.push(Pattern::Expand(aberto));
    }
    if sim(UIA_IsValuePatternAvailablePropertyId) {
        patterns.push(Pattern::Value {
            readonly: sim(UIA_ValueIsReadOnlyPropertyId),
        });
    }
    patterns
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: corresponde exatamente ao `CoInitializeEx` bem-sucedido nesta thread,
            // e todos os campos COM anteriores já foram dropados antes deste campo.
            unsafe { CoUninitialize() };
        }
    }
}

/// Abstração mínima da camada COM/UIA para permitir testes determinísticos com backend falso.
pub trait UiaBackend {
    type Element: Clone;

    fn available(&self) -> bool;

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn get_transaction_timeout(&self) -> Option<u32>;
    fn set_transaction_timeout(&self, ms: u32);

    /// Não pode demorar mais que `prazo`, mesmo que o outro programa não responda.
    fn area_root(&self, hwnd: isize, prazo: Duration) -> Result<Option<Self::Element>, UiaError>;
    /// Páginas do Chromium embutidas na janela, como a do WhatsApp.
    fn embedded_pages(&self, hwnd: isize) -> Vec<isize>;
    fn cached_is_password(&self, el: &Self::Element) -> bool;
    fn cached_rect(&self, el: &Self::Element) -> Option<Rect>;
    fn cached_children(&self, el: &Self::Element) -> Vec<Self::Element>;
    fn read_cached_control(&self, el: &Self::Element, rect: Rect) -> Option<CachedControl>;

    fn tab_root(&self, hwnd: isize) -> Result<Option<Self::Element>, UiaError>;
    fn tab_children(&self, el: &Self::Element) -> Result<Vec<Self::Element>, UiaError>;
    fn cached_tab_control_type(&self, el: &Self::Element) -> Option<i32>;
    fn cached_tab_info(&self, el: &Self::Element) -> (String, bool, Vec<i32>);

    fn select_element(&self, el: &Self::Element) -> bool;
    fn element_selected(&self, el: &Self::Element) -> bool;
    fn element_point(&self, el: &Self::Element) -> Option<(i32, i32)>;
    fn set_focus(&self, hwnd: isize) -> bool;

    /// Lê um controle só. Não pode demorar mais que `prazo`, mesmo que o outro programa não
    /// responda.
    fn conferir(
        &self,
        alvo: Alvo<'_, Self::Element>,
        prazo: Duration,
    ) -> Result<Option<Leitura>, UiaError>;
    fn same_window_or_process(&self, target_hwnd: isize, native_hwnd: isize) -> bool;
}

/// Backend real apoiado em `CUIAutomation8`/`IUIAutomation2` (com fallback para `CUIAutomation`).
/// Não é `Send` nem `Sync`: vive em uma única thread.
pub struct RealUia {
    // Ordem de declaração importa: interfaces COM são dropadas ANTES de `_com`.
    area_request: RefCell<Option<IUIAutomationCacheRequest>>,
    tab_request: RefCell<Option<IUIAutomationCacheRequest>>,
    controle_request: RefCell<Option<IUIAutomationCacheRequest>>,
    uia2: Option<IUIAutomation2>,
    uia: Option<IUIAutomation>,
    /// Leituras que passaram do prazo e ainda esperam o outro programa.
    presas: RefCell<HashMap<Presa, JoinHandle<()>>>,
    _com: ComGuard,
    _not_send: PhantomData<*const ()>,
}

impl RealUia {
    pub fn new(enabled: bool) -> Self {
        if !enabled {
            return Self {
                area_request: RefCell::new(None),
                tab_request: RefCell::new(None),
                controle_request: RefCell::new(None),
                uia2: None,
                uia: None,
                presas: RefCell::new(HashMap::new()),
                _com: ComGuard { owned: false },
                _not_send: PhantomData,
            };
        }

        let (com, hr) = ComGuard::mta();
        if !com.owned && hr != RPC_E_CHANGED_MODE {
            return Self {
                area_request: RefCell::new(None),
                tab_request: RefCell::new(None),
                controle_request: RefCell::new(None),
                uia2: None,
                uia: None,
                presas: RefCell::new(HashMap::new()),
                _com: ComGuard { owned: false },
                _not_send: PhantomData,
            };
        }

        // Tenta CUIAutomation8 (IUIAutomation2) primeiro para suportar TransactionTimeout.
        // SAFETY: COM foi inicializado nesta thread; `CoCreateInstance` cria o objeto UIA in-proc.
        let uia2: Option<IUIAutomation2> =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }.ok();

        let uia: Option<IUIAutomation> = if let Some(ref u2) = uia2 {
            // SAFETY: limita timeouts padrão para 1000 ms para não travar 20 s em apps congelados.
            unsafe {
                let _ = u2.SetTransactionTimeout(DEFAULT_UIA_TIMEOUT_MS);
                let _ = u2.SetConnectionTimeout(DEFAULT_UIA_TIMEOUT_MS);
            }
            u2.cast::<IUIAutomation>().ok()
        } else {
            // SAFETY: fallback para CUIAutomation quando CUIAutomation8 não estiver disponível.
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()
        };

        Self {
            area_request: RefCell::new(None),
            tab_request: RefCell::new(None),
            controle_request: RefCell::new(None),
            uia2,
            uia,
            presas: RefCell::new(HashMap::new()),
            _com: com,
            _not_send: PhantomData,
        }
    }

    fn ensure_area_request(&self) -> Result<IUIAutomationCacheRequest, UiaError> {
        if let Some(ref req) = *self.area_request.borrow() {
            return Ok(req.clone());
        }
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        // SAFETY: chamadas COM válidas na mesma thread em que `uia` foi criado.
        let req = unsafe {
            let req = uia.CreateCacheRequest().map_err(|e| classificar_erro(&e))?;
            for &prop in AREA_PROPERTIES {
                req.AddProperty(prop).map_err(|e| classificar_erro(&e))?;
            }
            req.SetTreeScope(TreeScope_Subtree)
                .map_err(|e| classificar_erro(&e))?;
            let control_view = uia
                .ControlViewCondition()
                .map_err(|e| classificar_erro(&e))?;
            let not_offscreen = uia
                .CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))
                .map_err(|e| classificar_erro(&e))?;
            let filter = uia
                .CreateAndCondition(&control_view, &not_offscreen)
                .map_err(|e| classificar_erro(&e))?;
            req.SetTreeFilter(&filter)
                .map_err(|e| classificar_erro(&e))?;
            req
        };
        *self.area_request.borrow_mut() = Some(req.clone());
        Ok(req)
    }

    fn ensure_tab_request(&self) -> Result<IUIAutomationCacheRequest, UiaError> {
        if let Some(ref req) = *self.tab_request.borrow() {
            return Ok(req.clone());
        }
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        // SAFETY: chamadas COM válidas na mesma thread em que `uia` foi criado.
        let req = unsafe {
            let req = uia.CreateCacheRequest().map_err(|e| classificar_erro(&e))?;
            for &prop in TAB_PROPERTIES {
                req.AddProperty(prop).map_err(|e| classificar_erro(&e))?;
            }
            req
        };
        *self.tab_request.borrow_mut() = Some(req.clone());
        Ok(req)
    }

    fn ensure_controle_request(&self) -> Result<IUIAutomationCacheRequest, UiaError> {
        if let Some(ref req) = *self.controle_request.borrow() {
            return Ok(req.clone());
        }
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        let montar = || {
            // SAFETY: chamadas COM válidas na mesma thread em que `uia` foi criado.
            unsafe {
                let req = uia.CreateCacheRequest()?;
                for &prop in AREA_PROPERTIES {
                    req.AddProperty(prop)?;
                }
                req.AddProperty(UIA_NativeWindowHandlePropertyId)?;
                // Sem filtro: vale o controle exato, mesmo que seja só um detalhe da tela.
                req.SetTreeFilter(&uia.RawViewCondition()?)?;
                Ok(req)
            }
        };
        let req = montar().map_err(|e: windows::core::Error| classificar_erro(&e))?;
        *self.controle_request.borrow_mut() = Some(req.clone());
        Ok(req)
    }

    /// Roda `ler` numa thread auxiliar e desiste dela quando o prazo acaba.
    ///
    /// O `TransactionTimeout` não basta: ele vale por chamada, uma leitura pode virar várias
    /// idas ao outro programa, e listas clássicas do Windows o ignoram. Enquanto a leitura
    /// abandonada não terminar, a mesma pergunta não é feita de novo.
    fn com_prazo<T: Send + 'static>(
        &self,
        presa: Presa,
        prazo: Duration,
        ler: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, UiaError> {
        if !self._com.owned {
            // Thread fora do MTA: a interface não pode ir para outra.
            return Ok(ler());
        }
        let mut presas = self.presas.borrow_mut();
        presas.retain(|_, leitura| !leitura.is_finished());
        if presas.contains_key(&presa) {
            return Err(UiaError::Timeout);
        }
        let (envia, recebe) = mpsc::sync_channel(1);
        let leitura = thread::Builder::new()
            .name("NoclipUia".to_owned())
            .spawn(move || {
                // Declarado antes de `ler` rodar: as interfaces que ele leva são soltas antes.
                let _com = ComGuard::mta();
                let _ = envia.send(ler());
            })
            .map_err(|_| UiaError::Other)?;
        match recebe.recv_timeout(prazo) {
            Ok(resultado) => Ok(resultado),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                presas.insert(presa, leitura);
                Err(UiaError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(UiaError::Other),
        }
    }
}

impl UiaBackend for RealUia {
    type Element = IUIAutomationElement;

    fn available(&self) -> bool {
        self.uia.is_some()
    }

    fn get_transaction_timeout(&self) -> Option<u32> {
        let u2 = self.uia2.as_ref()?;
        // SAFETY: leitura do timeout atual na interface `IUIAutomation2`.
        unsafe { u2.TransactionTimeout() }.ok()
    }

    fn set_transaction_timeout(&self, ms: u32) {
        if let Some(ref u2) = self.uia2 {
            // SAFETY: ajuste dos prazos na interface `IUIAutomation2`. O de conexão é o que vale
            // quando a janela não atende mensagem nenhuma.
            unsafe {
                let _ = u2.SetTransactionTimeout(ms);
                let _ = u2.SetConnectionTimeout(ms);
            }
        }
    }

    fn area_root(&self, hwnd: isize, prazo: Duration) -> Result<Option<Self::Element>, UiaError> {
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        let pedido = NoMta((uia.clone(), self.ensure_area_request()?));
        self.com_prazo(Presa::Janela(hwnd), prazo, move || {
            let (uia, req) = pedido.abrir();
            NoMta(ler_area(&uia, &req, hwnd))
        })?
        .abrir()
        .map(Some)
    }

    fn embedded_pages(&self, hwnd: isize) -> Vec<isize> {
        let mut filhas: Vec<isize> = Vec::new();
        let ptr = (&mut filhas as *mut Vec<isize>) as isize;
        // SAFETY: `coletar_hwnds` tem ABI system e `ptr` é válido durante `EnumChildWindows`.
        let _ = unsafe { EnumChildWindows(Some(to_hwnd(hwnd)), Some(coletar_hwnds), LPARAM(ptr)) };
        let mut paginas: Vec<isize> = Vec::new();
        for h in filhas {
            let dentro_de_outra = paginas
                .iter()
                // SAFETY: consulta somente leitura da relação entre as duas janelas.
                .any(|&p| unsafe { IsChild(to_hwnd(p), to_hwnd(h)) }.as_bool());
            if !dentro_de_outra
                && PopupsReal.is_window_visible(h)
                && PopupsReal.class_name(h).starts_with("Chrome_WidgetWin_")
            {
                paginas.push(h);
            }
        }
        paginas
    }

    fn cached_is_password(&self, el: &Self::Element) -> bool {
        // Sem resposta, trata como senha: na dúvida, não mostra.
        // SAFETY: leitura local da propriedade `IsPassword` já em cache.
        unsafe { el.CachedIsPassword() }.map_or(true, |b| b.as_bool())
    }

    fn cached_rect(&self, el: &Self::Element) -> Option<Rect> {
        // SAFETY: leitura local da propriedade `BoundingRectangle` já em cache.
        let r = unsafe { el.CachedBoundingRectangle() }.ok()?;
        rect_valido(r)
    }

    fn cached_children(&self, el: &Self::Element) -> Vec<Self::Element> {
        // SAFETY: leitura local dos filhos já trazidos no cache.
        let Ok(arr) = (unsafe { el.GetCachedChildren() }) else {
            return Vec::new();
        };
        // SAFETY: `Length()` e `GetElement(i)` com índice conferido em `0..len`.
        let Ok(len) = (unsafe { arr.Length() }) else {
            return Vec::new();
        };
        if len <= 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(len as usize);
        for i in 0..len {
            // SAFETY: `0 <= i < len` conforme reportado pelo array COM.
            if let Ok(child) = unsafe { arr.GetElement(i) } {
                out.push(child);
            }
        }
        out
    }

    fn read_cached_control(&self, el: &Self::Element, rect: Rect) -> Option<CachedControl> {
        // SAFETY: todas as leituras abaixo acessam exclusivamente o cache local de `el`,
        // cada propriedade no máximo uma única vez.
        unsafe {
            let offscreen = el.CachedIsOffscreen().ok()?.as_bool();
            let enabled = el.CachedIsEnabled().ok()?.as_bool();
            if offscreen || !enabled {
                return None;
            }
            let control_type = el.CachedControlType().ok()?.0;
            let name = el
                .CachedName()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default();
            let focusable = el.CachedIsKeyboardFocusable().is_ok_and(|b| b.as_bool());

            Some(CachedControl {
                rect,
                control_type,
                name,
                runtime_id: runtime_id_em_cache(el),
                enabled,
                offscreen,
                password: false,
                focusable,
                patterns: padroes_em_cache(el),
                clickable_point: ponto_em_cache(el),
            })
        }
    }

    fn tab_root(&self, hwnd: isize) -> Result<Option<Self::Element>, UiaError> {
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        let req = self.ensure_tab_request()?;
        // SAFETY: lê apenas o elemento raiz com o cache request de abas (sem subárvore).
        unsafe { uia.ElementFromHandleBuildCache(to_hwnd(hwnd), &req) }
            .map(Some)
            .map_err(|e| classificar_erro(&e))
    }

    fn tab_children(&self, el: &Self::Element) -> Result<Vec<Self::Element>, UiaError> {
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?;
        let req = self.ensure_tab_request()?;
        // SAFETY: `FindAllBuildCache(TreeScope_Children)` lê apenas filhos diretos em `ControlView`.
        let arr = unsafe {
            let cond = uia
                .ControlViewCondition()
                .map_err(|e| classificar_erro(&e))?;
            el.FindAllBuildCache(TreeScope_Children, &cond, &req)
                .map_err(|e| classificar_erro(&e))?
        };
        // SAFETY: `Length()` e `GetElement(i)` com índice conferido em `0..len` (sem corte de 120).
        let len = unsafe { arr.Length() }.map_err(|e| classificar_erro(&e))?;
        if len <= 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(len as usize);
        for i in 0..len {
            // SAFETY: `0 <= i < len` conforme reportado pelo array COM.
            if let Ok(child) = unsafe { arr.GetElement(i) } {
                out.push(child);
            }
        }
        Ok(out)
    }

    fn cached_tab_control_type(&self, el: &Self::Element) -> Option<i32> {
        // SAFETY: leitura local do `ControlType` já em cache.
        unsafe { el.CachedControlType() }.ok().map(|ct| ct.0)
    }

    fn cached_tab_info(&self, el: &Self::Element) -> (String, bool, Vec<i32>) {
        // SAFETY: leituras locais do cache de abas (Name, SelectionItemIsSelected, RuntimeId).
        unsafe {
            let name = el
                .CachedName()
                .map(|b| String::from_utf16_lossy(&b))
                .unwrap_or_default();
            let selected = el
                .GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId)
                .is_ok_and(|v| var_bool(&v));
            (name, selected, runtime_id_em_cache(el))
        }
    }

    fn select_element(&self, el: &Self::Element) -> bool {
        // SAFETY: obtém `IUIAutomationSelectionItemPattern` e invoca `Select()`.
        unsafe {
            let Ok(raw) = el.GetCurrentPattern(UIA_SelectionItemPatternId) else {
                return false;
            };
            let Ok(pat) = raw.cast::<IUIAutomationSelectionItemPattern>() else {
                return false;
            };
            pat.Select().is_ok()
        }
    }

    fn element_selected(&self, el: &Self::Element) -> bool {
        // SAFETY: consulta `CurrentIsSelected` via `IUIAutomationSelectionItemPattern`.
        unsafe {
            let Ok(raw) = el.GetCurrentPattern(UIA_SelectionItemPatternId) else {
                return false;
            };
            let Ok(pat) = raw.cast::<IUIAutomationSelectionItemPattern>() else {
                return false;
            };
            pat.CurrentIsSelected().is_ok_and(|b| b.as_bool())
        }
    }

    fn element_point(&self, el: &Self::Element) -> Option<(i32, i32)> {
        // SAFETY: consulta `CurrentIsOffscreen` e `CurrentBoundingRectangle` no elemento.
        let offscreen = unsafe { el.CurrentIsOffscreen() }.ok()?.as_bool();
        if offscreen {
            return None;
        }
        // SAFETY: leitura do retângulo atual do elemento.
        let r = rect_valido(unsafe { el.CurrentBoundingRectangle() }.ok()?)?;
        Some((
            floor_div2(i64::from(r.left) + i64::from(r.right)),
            floor_div2(i64::from(r.top) + i64::from(r.bottom)),
        ))
    }

    fn set_focus(&self, hwnd: isize) -> bool {
        let Some(ref uia) = self.uia else {
            return false;
        };
        if hwnd == 0 {
            return false;
        }
        // SAFETY: solicita foco via UI Automation no elemento raiz do `hwnd`.
        unsafe {
            let Ok(el) = uia.ElementFromHandle(to_hwnd(hwnd)) else {
                return false;
            };
            el.SetFocus().is_ok()
        }
    }

    fn conferir(
        &self,
        alvo: Alvo<'_, Self::Element>,
        prazo: Duration,
    ) -> Result<Option<Leitura>, UiaError> {
        let uia = self.uia.as_ref().ok_or(UiaError::Other)?.clone();
        let req = self.ensure_controle_request()?;
        let (presa, ponto, controle) = match alvo {
            Alvo::Foco => {
                // SAFETY: consulta somente leitura da janela na frente.
                let frente = unsafe { GetForegroundWindow() };
                (Presa::Foco(frente.0 as isize), None, None)
            }
            Alvo::Ponto(x, y) => {
                // SAFETY: consulta somente leitura da janela sob o ponto.
                let sob = unsafe { WindowFromPoint(POINT { x, y }) };
                (Presa::Ponto(sob.0 as isize), Some((x, y)), None)
            }
            Alvo::Controle(el, hwnd) => (Presa::Controle(hwnd), None, Some(el.clone())),
        };
        let pedido = NoMta((uia, req, controle));
        self.com_prazo(presa, prazo, move || {
            let (uia, req, controle) = pedido.abrir();
            let alvo = match (&controle, ponto) {
                (Some(el), _) => Alvo::Controle(el, 0),
                (None, Some((x, y))) => Alvo::Ponto(x, y),
                (None, None) => Alvo::Foco,
            };
            ler_controle(&uia, &req, alvo)
        })?
        .map(Some)
    }

    fn same_window_or_process(&self, target_hwnd: isize, native_hwnd: isize) -> bool {
        if native_hwnd == 0 || native_hwnd == target_hwnd {
            return true;
        }
        // SAFETY: consultas somente leitura do ancestral raiz e dos PIDs das janelas.
        unsafe {
            let root_h = GetAncestor(to_hwnd(native_hwnd), GA_ROOT).0 as isize;
            let root = if root_h != 0 { root_h } else { native_hwnd };
            if root == target_hwnd {
                return true;
            }
            let mut p1 = 0u32;
            let mut p2 = 0u32;
            GetWindowThreadProcessId(to_hwnd(target_hwnd), Some(&mut p1));
            GetWindowThreadProcessId(to_hwnd(root), Some(&mut p2));
            p1 == p2
        }
    }
}

/// Restaura `TransactionTimeout` ao sair do escopo (sucesso, erro ou retorno antecipado).
struct TimeoutGuard<'a, B: UiaBackend> {
    backend: &'a B,
    prev: Option<u32>,
}

impl<'a, B: UiaBackend> TimeoutGuard<'a, B> {
    fn set(backend: &'a B, remaining_ms: u32) -> Self {
        let prev = backend.get_transaction_timeout();
        if prev.is_some() {
            backend.set_transaction_timeout(remaining_ms.max(MIN_TIMEOUT_MS));
        }
        Self { backend, prev }
    }
}

impl<B: UiaBackend> Drop for TimeoutGuard<'_, B> {
    fn drop(&mut self) {
        if let Some(prev) = self.prev {
            self.backend.set_transaction_timeout(prev);
        }
    }
}

/// Adaptador que conecta `UiaBackend` ao trait puro `ArvoreControle` de `noclip-core`.
struct AdaptadorArvore<'a, B: UiaBackend>(&'a B);

impl<B: UiaBackend> ArvoreControle for AdaptadorArvore<'_, B> {
    type No = B::Element;

    fn is_password(&self, no: &Self::No) -> bool {
        self.0.cached_is_password(no)
    }

    fn bounding_rect(&self, no: &Self::No) -> Option<Rect> {
        self.0.cached_rect(no)
    }

    fn children(&self, no: &Self::No) -> Vec<Self::No> {
        self.0.cached_children(no)
    }

    fn read_control(&self, no: &Self::No, rect: Rect) -> Option<CachedControl> {
        self.0.read_cached_control(no, rect)
    }
}

/// Leitor UI Automation de thread única com orçamento estrito de tempo e nós.
pub struct UIInspector<B: UiaBackend = RealUia> {
    config: Config,
    // `refs` DEVE vir antes de `backend`: os `IUIAutomationElement`s precisam ser soltos
    // antes de `RealUia` chamar `CoUninitialize` no seu `Drop`.
    refs: RefCell<HashMap<u32, (B::Element, UIElement)>>,
    busy_until: RefCell<HashMap<isize, Instant>>,
    /// Janelas que não responderam inteiras: até este instante, só a página embutida é lida.
    por_pagina: RefCell<HashMap<isize, Instant>>,
    password_seen: Cell<bool>,
    last_area_size: Cell<Option<(i32, i32)>>,
    backend: B,
    _not_send: PhantomData<*const ()>,
}

impl UIInspector<RealUia> {
    pub fn new(config: Config) -> Self {
        let enabled = config.enable_uia;
        Self::with_backend(config, RealUia::new(enabled))
    }
}

impl UIInspector<RealUia> {
    /// Espera as leituras que passaram do prazo. Encerrar o processo no instante em que uma delas
    /// termina derruba o Noclip: antes de sair, chame isto e, em `false`, use `TerminateProcess`.
    pub fn esperar_leituras(&self, prazo: Duration) -> bool {
        let fim = Instant::now() + prazo;
        loop {
            let mut presas = self.backend.presas.borrow_mut();
            let prontas: Vec<Presa> = presas
                .iter()
                .filter(|(_, leitura)| leitura.is_finished())
                .map(|(&presa, _)| presa)
                .collect();
            for presa in prontas {
                if let Some(leitura) = presas.remove(&presa) {
                    let _ = leitura.join();
                }
            }
            if presas.is_empty() {
                return true;
            }
            if Instant::now() >= fim {
                return false;
            }
            drop(presas);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl<B: UiaBackend> UIInspector<B> {
    pub fn with_backend(config: Config, backend: B) -> Self {
        Self {
            config,
            backend,
            refs: RefCell::new(HashMap::new()),
            busy_until: RefCell::new(HashMap::new()),
            por_pagina: RefCell::new(HashMap::new()),
            password_seen: Cell::new(false),
            last_area_size: Cell::new(None),
            _not_send: PhantomData,
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn available(&self) -> bool {
        self.config.enable_uia && self.backend.available()
    }

    pub fn invalidate(&self) {
        self.refs.borrow_mut().clear();
    }

    pub fn password_seen(&self) -> bool {
        self.password_seen.get()
    }

    fn prune_busy(&self, now: Instant) {
        self.busy_until
            .borrow_mut()
            .retain(|_, &mut until| until > now);
    }

    fn is_busy(&self, hwnd: isize, now: Instant) -> bool {
        self.prune_busy(now);
        self.busy_until
            .borrow()
            .get(&hwnd)
            .is_some_and(|&until| until > now)
    }

    fn mark_busy(&self, hwnd: isize, now: Instant) {
        self.prune_busy(now);
        self.busy_until
            .borrow_mut()
            .insert(hwnd, now + Duration::from_millis(BUSY_COOLDOWN_MS));
    }

    pub fn has_busy_entry(&self, hwnd: isize) -> bool {
        self.busy_until.borrow().contains_key(&hwnd)
    }

    /// Inspeciona controles interativos visíveis na área autorizada, com uma chamada UIA por janela.
    pub fn inspect_area(
        &self,
        hwnd: isize,
        win_rect: Rect,
        box_rect: Option<Rect>,
        max_ms: Option<u32>,
        max_nodes: Option<usize>,
        extra_hwnds: &[isize],
    ) -> Vec<UIElement> {
        self.invalidate();
        self.password_seen.set(false);
        if !self.available() || hwnd == 0 {
            return Vec::new();
        }

        let budget_ms = match max_ms {
            Some(ms) => ms.max(10),
            None => u32::try_from(self.config.uia_max_ms.max(10)).unwrap_or(400),
        };
        let node_cap = match max_nodes {
            Some(n) => n.max(1),
            None => usize::try_from(self.config.uia_max_nodes.max(1)).unwrap_or(120),
        };
        let deadline = self.backend.now() + Duration::from_millis(u64::from(budget_ms));

        let area_screen = match box_rect {
            Some(b) => Rect {
                left: win_rect.left + b.left,
                top: win_rect.top + b.top,
                right: win_rect.left + b.right,
                bottom: win_rect.top + b.bottom,
            },
            None => win_rect,
        };

        let area_w = (area_screen.right - area_screen.left).max(1);
        let area_h = (area_screen.bottom - area_screen.top).max(1);
        self.last_area_size.set(Some((area_w, area_h)));

        let mut roots: VecDeque<isize> = VecDeque::with_capacity(extra_hwnds.len() + 1);
        for &h in extra_hwnds {
            if h != 0 && !roots.contains(&h) {
                roots.push_back(h);
            }
        }
        if !roots.contains(&hwnd) {
            roots.push_back(hwnd);
        }

        let mut estado = EstadoVarredura::new(node_cap);
        let adaptador = AdaptadorArvore(&self.backend);

        while let Some(root_hwnd) = roots.pop_front() {
            if estado.atingiu_limite() {
                break;
            }
            let agora = self.backend.now();
            self.por_pagina
                .borrow_mut()
                .retain(|_, &mut ate| ate > agora);
            if self.por_pagina.borrow().contains_key(&root_hwnd) {
                let paginas = self.backend.embedded_pages(root_hwnd);
                if !paginas.is_empty() {
                    for pagina in paginas.into_iter().rev() {
                        roots.push_front(pagina);
                    }
                    continue;
                }
                self.por_pagina.borrow_mut().remove(&root_hwnd);
            }
            let now = self.backend.now();
            if self.is_busy(root_hwnd, now) {
                estado.password_seen = true;
                continue;
            }
            let Some(remaining) = deadline.checked_duration_since(now) else {
                estado.password_seen = true;
                break;
            };
            if remaining.is_zero() {
                estado.password_seen = true;
                break;
            }
            let remaining_ms = u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX);

            let root_res = {
                let _guard = TimeoutGuard::set(&self.backend, remaining_ms);
                self.backend.area_root(root_hwnd, remaining)
            };

            let root = match root_res {
                Ok(Some(el)) => el,
                Ok(None) => continue,
                Err(erro) => {
                    if erro == UiaError::Timeout {
                        self.mark_busy(root_hwnd, self.backend.now());
                        estado.password_seen = true;
                    }
                    if !self.backend.embedded_pages(root_hwnd).is_empty() {
                        self.por_pagina
                            .borrow_mut()
                            .insert(root_hwnd, self.backend.now() + SO_PAGINA);
                        roots.push_front(root_hwnd);
                    }
                    continue;
                }
            };

            varrer_subarvore(&adaptador, root, area_screen, &mut estado);
        }

        self.password_seen.set(estado.password_seen);
        let mut refs_map = self.refs.borrow_mut();
        refs_map.clear();
        for ((id, el), item) in estado.refs.into_iter().zip(estado.elements.iter()) {
            refs_map.insert(id, (el, item.clone()));
        }
        estado.elements
    }

    /// Abas (`TabItem`) da janela, nível a nível, sem entrar em `Document` e sem corte de 120 filhos.
    pub fn tab_items(&self, hwnd: isize, deadline: Instant) -> (Vec<TabElement<B::Element>>, bool) {
        if !self.available() || hwnd == 0 {
            return (Vec::new(), false);
        }
        let now = self.backend.now();
        if self.is_busy(hwnd, now) {
            return (Vec::new(), false);
        }
        let Some(remaining) = deadline.checked_duration_since(now) else {
            return (Vec::new(), false);
        };
        if remaining.is_zero() {
            return (Vec::new(), false);
        }

        let root_res = {
            let rem_ms = u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX);
            let _guard = TimeoutGuard::set(&self.backend, rem_ms);
            self.backend.tab_root(hwnd)
        };
        let root = match root_res {
            Ok(Some(el)) => el,
            _ => return (Vec::new(), false),
        };

        let mut found: Vec<TabElement<B::Element>> = Vec::new();
        let mut queue: VecDeque<(B::Element, usize)> = VecDeque::new();
        queue.push_back((root, 0));
        let mut found_depth: Option<usize> = None;
        let mut visited: usize = 0;

        while let Some((element, depth)) = queue.pop_front() {
            let now = self.backend.now();
            let Some(rem) = deadline.checked_duration_since(now) else {
                return (found, false);
            };
            if rem.is_zero() || visited >= TAB_MAX_VISITED {
                return (found, false);
            }
            if let Some(fd) = found_depth
                && depth > fd + 2
            {
                break;
            }
            visited += 1;

            let children = {
                let rem_ms = u32::try_from(rem.as_millis()).unwrap_or(u32::MAX);
                let _guard = TimeoutGuard::set(&self.backend, rem_ms);
                self.backend.tab_children(&element)
            };
            let Ok(children) = children else {
                return (found, false);
            };

            for child in children {
                let Some(control) = self.backend.cached_tab_control_type(&child) else {
                    continue;
                };
                if control == TAB_ITEM_TYPE {
                    if found_depth.is_none() {
                        found_depth = Some(depth + 1);
                    }
                    let (raw_name, selected, runtime_id) = self.backend.cached_tab_info(&child);
                    found.push(TabElement {
                        element: child,
                        name: clean_name(&raw_name, 200),
                        selected,
                        runtime_id,
                    });
                } else if control != DOCUMENT_TYPE && depth + 1 < MAX_DEPTH {
                    queue.push_back((child, depth + 1));
                }
            }
        }

        (found, true)
    }

    pub fn select_element(&self, element: &B::Element) -> bool {
        if !self.available() {
            return false;
        }
        self.backend.select_element(element)
    }

    pub fn element_selected(&self, element: &B::Element) -> bool {
        if !self.available() {
            return false;
        }
        self.backend.element_selected(element)
    }

    pub fn element_point(&self, element: &B::Element) -> Option<(i32, i32)> {
        if !self.available() {
            return None;
        }
        self.backend.element_point(element)
    }

    pub fn set_focus(&self, hwnd: isize) -> bool {
        if !self.available() || hwnd == 0 {
            return false;
        }
        self.backend.set_focus(hwnd)
    }

    /// Lê um controle só, com prazo total de `CONFERENCIA`.
    fn conferir(&self, alvo: Alvo<'_, B::Element>) -> Result<Option<Leitura>, UiaError> {
        let _prazo = TimeoutGuard::set(&self.backend, CONFERENCIA.as_millis() as u32);
        self.backend.conferir(alvo, CONFERENCIA)
    }

    /// Inspeciona o controle com foco de teclado sem nunca ler valor de campo nem nome de senha.
    pub fn inspect_focused(&self, hwnd: Option<isize>) -> FocusInfo {
        let mut base = FocusInfo::default();
        if !self.available() {
            return base;
        }
        let lido = match self.conferir(Alvo::Foco) {
            Ok(Some(lido)) => lido,
            Ok(None) => {
                base.available = true;
                return base;
            }
            Err(_) => return base,
        };
        let (Some(ct), Some(is_enabled)) = (lido.control_type, lido.enabled) else {
            return base;
        };
        let role = control_type_name(ct);
        let native_hwnd = lido.native_hwnd;
        let valor = lido.patterns.iter().find_map(|p| match p {
            Pattern::Value { readonly } => Some(*readonly),
            _ => None,
        });
        let is_editable = valor.map_or_else(|| is_editable_role(role), |readonly| !readonly);

        let mut focused = true;
        if let Some(target_hwnd) = hwnd
            && native_hwnd != 0
            && !self
                .backend
                .same_window_or_process(target_hwnd, native_hwnd)
        {
            focused = false;
        }

        FocusInfo {
            available: true,
            focused,
            is_password: lido.is_password,
            is_editable,
            is_enabled,
            role: role.to_owned(),
            name: lido.nome(),
            hwnd: native_hwnd,
            runtime_id: lido.runtime_id,
        }
    }

    /// Consulta leve sob `(x, y)` para conferência antes do clique.
    pub fn inspect_point(&self, x: i32, y: i32) -> PointInfo {
        let mut base = PointInfo::default();
        if !self.available() {
            return base;
        }
        let lido = match self.conferir(Alvo::Ponto(x, y)) {
            Ok(Some(lido)) => lido,
            Ok(None) => {
                base.available = true;
                return base;
            }
            Err(_) => return base,
        };
        let (Some(ct), Some(is_enabled)) = (lido.control_type, lido.enabled) else {
            return base;
        };
        PointInfo {
            available: true,
            is_password: lido.is_password,
            is_enabled,
            role: control_type_name(ct).to_owned(),
            name: lido.nome(),
        }
    }

    /// Revalida um elemento da última `inspect_area` garantindo que segue vivo, visível, habilitado e dentro de `box_screen`.
    pub fn resolve_and_verify(
        &self,
        element_id: u32,
        hwnd: isize,
        box_screen: Rect,
    ) -> Option<UIElement> {
        if !self.available() {
            return None;
        }
        let (el, cached) = self.refs.borrow().get(&element_id).cloned()?;
        let lido = self.conferir(Alvo::Controle(&el, hwnd)).ok()??;
        if lido.is_password || lido.offscreen || lido.enabled != Some(true) {
            return None;
        }
        let outro_controle = !cached.runtime_id.is_empty()
            && !lido.runtime_id.is_empty()
            && lido.runtime_id != cached.runtime_id;
        if outro_controle {
            return None;
        }
        if hwnd != 0
            && lido.native_hwnd != 0
            && !self.backend.same_window_or_process(hwnd, lido.native_hwnd)
        {
            return None;
        }

        let rect = lido.rect?;
        if !rect_intersects(rect, box_screen) {
            return None;
        }
        let inter = rect_intersection(rect, box_screen);
        let cx = floor_div2(i64::from(rect.left) + i64::from(rect.right));
        let cy = floor_div2(i64::from(rect.top) + i64::from(rect.bottom));
        if !(box_screen.left <= cx
            && cx <= box_screen.right
            && box_screen.top <= cy
            && cy <= box_screen.bottom)
        {
            return None;
        }

        let clickable = match lido.clickable {
            Some((px, py))
                if box_screen.left <= px
                    && px < box_screen.right
                    && box_screen.top <= py
                    && py < box_screen.bottom =>
            {
                (px, py)
            }
            _ => (
                floor_div2(i64::from(inter.left) + i64::from(inter.right)),
                floor_div2(i64::from(inter.top) + i64::from(inter.bottom)),
            ),
        };

        let ct = lido.control_type?;
        let role = if (50000..=50040).contains(&ct) {
            control_type_name(ct).to_owned()
        } else {
            cached.role.clone()
        };
        let name = lido.nome();
        let runtime_id = if lido.runtime_id.is_empty() {
            cached.runtime_id
        } else {
            lido.runtime_id
        };

        let refreshed = UIElement {
            element_id: cached.element_id,
            role,
            name,
            rect,
            rel_rect: Rect {
                left: rect.left - box_screen.left,
                top: rect.top - box_screen.top,
                right: rect.right - box_screen.left,
                bottom: rect.bottom - box_screen.top,
            },
            clickable: Some(clickable),
            patterns: lido.patterns,
            password: false,
            runtime_id,
        };

        let mut refs_map = self.refs.borrow_mut();
        if let Some(slot) = refs_map.get_mut(&element_id) {
            *slot = (el, refreshed.clone());
        }
        Some(refreshed)
    }

    pub fn compact_list(&self, elements: &[UIElement], area_size: Option<(i32, i32)>) -> String {
        compact_list(elements, area_size.or_else(|| self.last_area_size.get()))
    }
}

/// Interface mínima de sistema usada por `popups_for_with` para testes sem tocar nas janelas reais.
pub trait SistemaPopups {
    fn enum_windows(&self) -> Vec<isize>;
    fn is_window_visible(&self, hwnd: isize) -> bool;
    fn is_iconic(&self, hwnd: isize) -> bool;
    fn is_cloaked(&self, hwnd: isize) -> bool;
    fn window_rect(&self, hwnd: isize) -> Option<Rect>;
    fn class_name(&self, hwnd: isize) -> String;
    fn owner(&self, hwnd: isize) -> isize;
    fn pid(&self, hwnd: isize) -> u32;
}

struct PopupsReal;

extern "system" fn coletar_hwnds(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` aponta para `Vec<isize>` válido na pilha durante a enumeração.
    let lista = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
    lista.push(hwnd.0 as isize);
    BOOL(1)
}

impl SistemaPopups for PopupsReal {
    fn enum_windows(&self) -> Vec<isize> {
        let mut lista = Vec::new();
        let ptr = (&mut lista as *mut Vec<isize>) as isize;
        // SAFETY: `coletar_hwnds` tem ABI system e `ptr` é válido durante `EnumWindows`.
        let _ = unsafe { EnumWindows(Some(coletar_hwnds), LPARAM(ptr)) };
        lista
    }

    fn is_window_visible(&self, hwnd: isize) -> bool {
        // SAFETY: consulta somente leitura sobre `hwnd`.
        unsafe { IsWindowVisible(to_hwnd(hwnd)).as_bool() }
    }

    fn is_iconic(&self, hwnd: isize) -> bool {
        // SAFETY: consulta somente leitura sobre `hwnd`.
        unsafe { IsIconic(to_hwnd(hwnd)).as_bool() }
    }

    fn is_cloaked(&self, hwnd: isize) -> bool {
        let mut cloaked = 0u32;
        // SAFETY: `&mut cloaked` é um `u32` válido na pilha.
        let ok = unsafe {
            DwmGetWindowAttribute(
                to_hwnd(hwnd),
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        }
        .is_ok();
        ok && cloaked != 0
    }

    fn window_rect(&self, hwnd: isize) -> Option<Rect> {
        let mut r = RECT::default();
        // SAFETY: `&mut r` é um `RECT` válido na pilha.
        if unsafe { GetWindowRect(to_hwnd(hwnd), &mut r) }.is_ok() {
            rect_valido(r)
        } else {
            None
        }
    }

    fn class_name(&self, hwnd: isize) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` é um buffer UTF-16 válido na pilha.
        let len = unsafe { GetClassNameW(to_hwnd(hwnd), &mut buf) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn owner(&self, hwnd: isize) -> isize {
        // SAFETY: `GetWindow(hwnd, GW_OWNER)` é somente leitura.
        unsafe { GetWindow(to_hwnd(hwnd), GW_OWNER) }
            .map(|h| h.0 as isize)
            .unwrap_or(0)
    }

    fn pid(&self, hwnd: isize) -> u32 {
        let mut pid = 0u32;
        // SAFETY: `&mut pid` é um ponteiro válido para `u32`.
        unsafe { GetWindowThreadProcessId(to_hwnd(hwnd), Some(&mut pid)) };
        pid
    }
}

/// Menus, listas suspensas e janelas possuídas (diálogos) visíveis de `hwnd`, do topo para baixo.
pub fn popups_for_with<S: SistemaPopups>(sys: &S, hwnd: isize) -> Vec<isize> {
    if hwnd == 0 {
        return Vec::new();
    }
    let pid = sys.pid(hwnd);
    let owned = |mut h: isize| -> bool {
        for _ in 0..8 {
            h = sys.owner(h);
            if h == hwnd {
                return true;
            }
            if h == 0 {
                break;
            }
        }
        false
    };

    let mut found = Vec::new();
    for h in sys.enum_windows() {
        if h == hwnd
            || !sys.is_window_visible(h)
            || sys.is_iconic(h)
            || sys.is_cloaked(h)
            || sys.window_rect(h).is_none()
        {
            continue;
        }
        let cls = sys.class_name(h);
        let is_popup_class = matches!(cls.as_str(), "#32768" | "ComboLBox");
        if owned(h) || (is_popup_class && sys.pid(h) == pid) {
            found.push(h);
        }
    }
    found
}

/// Menus, listas suspensas e janelas possuídas (diálogos) visíveis de `hwnd`, do topo para baixo.
pub fn popups_for(hwnd: isize) -> Vec<isize> {
    popups_for_with(&PopupsReal, hwnd)
}
