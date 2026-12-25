//! Acessibilidade (UI Automation) da cápsula: modelo puro das 11 vistas, provedores COM e avisos.
// As constantes do Windows usadas em `match` têm nome próprio.
#![allow(non_upper_case_globals)]

use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use noclip_core::{
    capsula::{Area, Machine},
    contrato::{Mode, Provedor as Ia, View},
};
use windows::{
    Win32::{
        Foundation::{E_OUTOFMEMORY, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::SAFEARRAY,
            Ole::{SafeArrayCreateVector, SafeArrayPutElement},
            Variant::{VARIANT, VT_I4},
        },
        UI::{
            Accessibility::{
                IInvokeProvider, IInvokeProvider_Impl, IRawElementProviderFragment,
                IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
                IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
                IRawElementProviderSimple_Impl, ISelectionItemProvider,
                ISelectionItemProvider_Impl, IToggleProvider, IToggleProvider_Impl,
                NavigateDirection, NavigateDirection_FirstChild, NavigateDirection_LastChild,
                NavigateDirection_NextSibling, NavigateDirection_Parent,
                NavigateDirection_PreviousSibling, NotificationKind_Other, NotificationProcessing,
                NotificationProcessing_ImportantMostRecent, NotificationProcessing_MostRecent,
                Polite, ProviderOptions, ProviderOptions_OverrideProvider,
                ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading,
                StructureChangeType_ChildrenInvalidated, ToggleState, ToggleState_Off,
                ToggleState_On, UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId,
                UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE, UIA_E_INVALIDOPERATION,
                UIA_GroupControlTypeId, UIA_InvokePatternId, UIA_IsContentElementPropertyId,
                UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId, UIA_LiveSettingPropertyId,
                UIA_NamePropertyId, UIA_PATTERN_ID, UIA_PROPERTY_ID, UIA_RadioButtonControlTypeId,
                UIA_SelectionItemIsSelectedPropertyId, UIA_SelectionItemPatternId,
                UIA_TextControlTypeId, UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId,
                UiaAppendRuntimeId, UiaClientsAreListening, UiaDisconnectProvider,
                UiaHostProviderFromHwnd, UiaRaiseAutomationPropertyChangedEvent,
                UiaRaiseNotificationEvent, UiaRaiseStructureChangedEvent, UiaRect,
                UiaReturnRawElementProvider, UiaRootObjectId,
            },
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
    core::{BOOL, BSTR, Error, HRESULT, IUnknown, IUnknownImpl, Interface, implement},
};

use crate::{
    janela::RetanguloPx,
    texto::{LIMITE_LIMPEZA, limpar_texto, texto_trabalhando},
    vistas::{Alinhamento, CaixaLogica, Disposicao, Item, Regua, titulo},
};

/// Mensagem privada postada em `hwnd_entrada` quando o leitor aciona um botão/opção/interruptor.
pub(crate) const WM_APP_LEITOR_ACIONAR: u32 = WM_APP + 43;

/// Tipo semântico de um elemento interativo da cápsula para o leitor de tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TipoElemento {
    Botao,
    Opcao,
    Interruptor,
}

/// Elemento interativo exposto ao leitor de tela, em ordem visual.
#[derive(Debug, Clone, PartialEq)]
pub struct ElementoLeitor {
    pub area: Area,
    pub nome: String,
    pub tipo: TipoElemento,
    pub ligado: Option<bool>,
    pub caixa: CaixaLogica,
}

fn texto_na_caixa(disp: &Disposicao, caixa: CaixaLogica) -> Option<&str> {
    disp.itens.iter().find_map(|item| match item {
        Item::Texto {
            x,
            cy,
            texto,
            alinhamento,
            ..
        } if *alinhamento != Alinhamento::Direita && caixa.contem(*x, *cy) => Some(texto.as_str()),
        _ => None,
    })
}

fn nome_da_area(m: &Machine, disp: &Disposicao, area: Area, caixa: CaixaLogica) -> String {
    match area {
        Area::Bar => "Escrever um pedido".to_owned(),
        Area::Send => {
            if m.view == View::Ouvindo {
                "Parar de gravar e enviar".to_owned()
            } else {
                "Enviar".to_owned()
            }
        }
        Area::Cancel => {
            if m.view == View::Ouvindo {
                "Cancelar gravação".to_owned()
            } else {
                texto_na_caixa(disp, caixa).unwrap_or("Cancelar").to_owned()
            }
        }
        Area::Stop => "Parar".to_owned(),
        Area::StopAgent => "Parar o agente".to_owned(),
        Area::Pause => {
            if m.paused {
                "Continuar".to_owned()
            } else {
                "Pausar".to_owned()
            }
        }
        Area::More => "Menu".to_owned(),
        Area::Close => "Fechar".to_owned(),
        Area::Voltar => "Voltar".to_owned(),
        Area::Retry => "Tentar de novo".to_owned(),
        Area::Escolher => format!("IA: {}. Trocar", crate::vistas::nome_ia(m.ia)),
        Area::Ia(p) => format!("Usar o {}", crate::vistas::nome_ia(p)),
        Area::Login
        | Area::Confirm
        | Area::Continue
        | Area::Mode(_)
        | Area::Motion
        | Area::Startup
        | Area::Erase
        | Area::Capture
        | Area::Diag
        | Area::Dados
        | Area::Disconnect
        | Area::Quit => texto_na_caixa(disp, caixa).unwrap_or_default().to_owned(),
        Area::Mic => "Falar".to_owned(),
        Area::Entry => String::new(),
    }
}

/// Lista os elementos interativos da vista atual na ordem visual (cima para baixo, esquerda para a direita).
/// A fonte das áreas é `disp.areas`; `Bar` entra apenas nas vistas em que clicar na barra abre o campo.
pub fn elementos(m: &Machine, disp: &Disposicao) -> Vec<ElementoLeitor> {
    let mut out = Vec::with_capacity(disp.areas.len() + 1);

    // Mesmas vistas em que `Controller::click_bar` abre o campo de texto.
    if matches!(
        m.view,
        View::Parado | View::Agente | View::Pronto | View::Trabalhando
    ) {
        let x1 = disp.split.unwrap_or(disp.largura).clamp(0.0, disp.largura);
        if x1 > 0.0 && disp.altura > 0.0 {
            let caixa = CaixaLogica {
                x0: 0.0,
                y0: 0.0,
                x1,
                y1: disp.altura,
            };
            out.push(ElementoLeitor {
                area: Area::Bar,
                nome: nome_da_area(m, disp, Area::Bar, caixa),
                tipo: TipoElemento::Botao,
                ligado: None,
                caixa,
            });
        }
    }

    for &(area, caixa) in &disp.areas {
        if area == Area::Entry {
            continue;
        }
        let (tipo, ligado) = match area {
            Area::Mode(mode) => (TipoElemento::Opcao, Some(m.mode == mode)),
            Area::Motion => (TipoElemento::Interruptor, Some(m.reduced)),
            Area::Ia(p) => (TipoElemento::Opcao, Some(!m.primeira_vez && m.ia == p)),
            Area::Startup => (TipoElemento::Interruptor, Some(m.startup)),
            Area::Capture => (TipoElemento::Interruptor, Some(m.visible)),
            _ => (TipoElemento::Botao, None),
        };
        let nome = nome_da_area(m, disp, area, caixa);
        out.push(ElementoLeitor {
            area,
            nome,
            tipo,
            ligado,
            caixa,
        });
    }

    out.sort_by(|a, b| {
        a.caixa
            .y0
            .total_cmp(&b.caixa.y0)
            .then_with(|| a.caixa.x0.total_cmp(&b.caixa.x0))
    });
    out
}

fn juntar_titulo_e_detalhe(titulo: &str, detalhe: &str) -> String {
    let t = limpar_texto(titulo, LIMITE_LIMPEZA);
    let d = limpar_texto(detalhe, LIMITE_LIMPEZA);
    if d.is_empty() {
        t
    } else if t.ends_with(['.', '?', '!', '…']) {
        format!("{t} {d}")
    } else {
        format!("{t}. {d}")
    }
}

/// Frase que o leitor de tela anuncia na vista atual; `None` nas vistas sem anúncio.
pub fn anuncio(m: &Machine) -> Option<String> {
    match m.view {
        View::Trabalhando => Some(texto_trabalhando(m.view_text(), m.view_phase())),
        View::Confirmar | View::Pergunta | View::Assumir => {
            Some(juntar_titulo_e_detalhe(titulo(m), &m.detail))
        }
        View::Pronto | View::Erro => Some(limpar_texto(titulo(m), LIMITE_LIMPEZA)),
        // Os passos do agente mudam o tempo todo: só o fim é anunciado.
        View::Desconectado
        | View::Parado
        | View::Agente
        | View::Entrada
        | View::Menu
        | View::Dados
        | View::Escolher
        | View::Ouvindo => None,
    }
}

/// Informa se há algum cliente de UI Automation ouvindo no sistema.
pub fn tem_cliente() -> bool {
    // SAFETY: consulta sem estado do Windows para saber se existe cliente UIA ativo.
    unsafe { UiaClientsAreListening().as_bool() }
}

/// O que o leitor pode acionar. A posição (mais um) vai na mensagem e identifica o elemento.
const AREAS: [Area; 29] = [
    Area::Login,
    Area::Bar,
    Area::Send,
    Area::Cancel,
    Area::Confirm,
    Area::Continue,
    Area::Stop,
    Area::Pause,
    Area::More,
    Area::Close,
    Area::Mode(Mode::Fazer),
    Area::Mode(Mode::Mostrar),
    Area::Mode(Mode::Manual),
    Area::Ia(Ia::Claude),
    Area::Ia(Ia::Codex),
    Area::Ia(Ia::Gemini),
    Area::Motion,
    Area::Capture,
    Area::Startup,
    Area::Diag,
    Area::Disconnect,
    Area::Erase,
    Area::Quit,
    Area::Mic,
    Area::StopAgent,
    Area::Retry,
    Area::Dados,
    Area::Escolher,
    Area::Voltar,
];

const ID_TEXTO: i32 = 100;

fn codigo(area: Area) -> i32 {
    AREAS
        .iter()
        .position(|&a| a == area)
        .map_or(0, |i| i as i32 + 1)
}

fn erro(codigo: u32) -> Error {
    Error::from(HRESULT(codigo as i32))
}

fn indisponivel() -> Error {
    erro(UIA_E_ELEMENTNOTAVAILABLE)
}

fn runtime_id(id: i32) -> Result<*mut SAFEARRAY, Error> {
    // SAFETY: cria um `SAFEARRAY` de dois `i32`; quem chamou (o UI Automation) o libera.
    unsafe {
        let lista = SafeArrayCreateVector(VT_I4, 0, 2);
        if lista.is_null() {
            return Err(Error::from(E_OUTOFMEMORY));
        }
        for (i, valor) in [UiaAppendRuntimeId as i32, id].iter().enumerate() {
            SafeArrayPutElement(lista, &(i as i32), ptr::from_ref(valor).cast::<c_void>())?;
        }
        Ok(lista)
    }
}

/// Onde a cápsula está na tela agora. No meio de uma animação, `atual` ainda não é o tamanho final.
#[derive(Clone, Copy)]
pub(crate) struct Moldura {
    pub(crate) entrada: RetanguloPx,
    pub(crate) scale: f32,
    pub(crate) atual: (f32, f32),
}

#[derive(Clone, Copy)]
struct Geometria {
    moldura: Moldura,
    regua: Regua,
}

impl Geometria {
    fn capsula(&self) -> UiaRect {
        let Moldura {
            entrada,
            scale,
            atual,
        } = self.moldura;
        let largura = f64::from((atual.0 * scale).round().max(0.0));
        UiaRect {
            left: (f64::from(entrada.x) + (f64::from(entrada.largura) - largura) * 0.5).round(),
            top: f64::from(entrada.y),
            width: largura,
            height: f64::from((atual.1 * scale).round().max(0.0)),
        }
    }

    fn elemento(&self, area: Area, caixa: CaixaLogica) -> UiaRect {
        let Moldura { scale, atual, .. } = self.moldura;
        let c = self.regua.caixa(atual.0, area, caixa);
        // O satélite fica fora da ilha: só o que é dela pode ser cortado por ela.
        let (w, h) = if self.regua.no_satelite(caixa) {
            (f32::MAX, f32::MAX)
        } else {
            atual
        };
        let px = |v: f32, limite: f32| f64::from((v.clamp(0.0, limite.max(0.0)) * scale).round());
        let capsula = self.capsula();
        let (x0, x1) = (px(c.x0, w), px(c.x1, w));
        let (y0, y1) = (px(c.y0, h), px(c.y1, h));
        UiaRect {
            left: capsula.left + x0,
            top: capsula.top + y0,
            width: (x1 - x0).max(0.0),
            height: (y1 - y0).max(0.0),
        }
    }
}

fn contem_ponto(r: UiaRect, x: f64, y: f64) -> bool {
    x >= r.left && x < r.left + r.width && y >= r.top && y < r.top + r.height
}

/// Um filho da raiz.
#[derive(Clone, Copy, PartialEq)]
enum Filho {
    Anuncio,
    Area(Area),
}

struct Provedor(IRawElementProviderSimple);

// SAFETY: só guarda objetos criados aqui por `implement`, que têm contagem atômica, podem ser
// chamados de qualquer thread e só alcançam o estado por `Mutex`.
unsafe impl Send for Provedor {}
// SAFETY: idem.
unsafe impl Sync for Provedor {}

/// O que os provedores enxergam. Nenhuma chamada ao UI Automation acontece com a trava presa: ele
/// pode voltar a chamar um provedor na mesma hora.
struct Dados {
    ativo: bool,
    hwnd_entrada: isize,
    /// Sobe quando os filhos mudam. Provedor de geração antiga não responde mais.
    geracao: u64,
    view: View,
    anuncio: Option<String>,
    elementos: Vec<ElementoLeitor>,
    geometria: Option<Geometria>,
    raiz: Option<Provedor>,
    filhos: Vec<(Filho, Provedor)>,
}

impl Dados {
    fn elemento(&self, area: Area) -> Result<&ElementoLeitor, Error> {
        self.elementos
            .iter()
            .find(|e| e.area == area)
            .ok_or_else(indisponivel)
    }

    fn geometria(&self) -> Result<Geometria, Error> {
        self.geometria.ok_or_else(indisponivel)
    }

    fn raiz<T: Interface>(&self) -> Result<T, Error> {
        self.raiz.as_ref().ok_or_else(indisponivel)?.0.cast()
    }

    /// Fora da lista, o UI Automation espera "vazio", que não é falha.
    fn filho(&self, indice: Option<usize>) -> Result<IRawElementProviderFragment, Error> {
        match indice.and_then(|i| self.filhos.get(i)) {
            Some((_, provedor)) => provedor.0.cast(),
            None => Err(Error::empty()),
        }
    }
}

fn travar(dados: &Mutex<Dados>) -> MutexGuard<'_, Dados> {
    dados.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Depois de a cápsula fechar, um provedor que o leitor ainda segure só devolve erro.
fn com_dados<T>(
    dados: &Weak<Mutex<Dados>>,
    f: impl FnOnce(&Dados) -> Result<T, Error>,
) -> Result<T, Error> {
    let dados = dados.upgrade().ok_or_else(indisponivel)?;
    let dados = travar(&dados);
    if dados.ativo {
        f(&dados)
    } else {
        Err(indisponivel())
    }
}

fn opcoes() -> ProviderOptions {
    ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot
)]
struct Raiz {
    dados: Weak<Mutex<Dados>>,
}

impl IRawElementProviderSimple_Impl for Raiz_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions, Error> {
        Ok(opcoes())
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown, Error> {
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT, Error> {
        com_dados(&self.dados, |_| {
            Ok(match id {
                UIA_ControlTypePropertyId => UIA_GroupControlTypeId.0.into(),
                UIA_NamePropertyId => BSTR::from("Noclip").into(),
                UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
                _ => VARIANT::default(),
            })
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple, Error> {
        let hwnd = com_dados(&self.dados, |d| Ok(d.hwnd_entrada))?;
        // SAFETY: janela de entrada desta cápsula; handle inválido só devolve erro.
        unsafe { UiaHostProviderFromHwnd(HWND(hwnd as *mut c_void)) }
    }
}

impl IRawElementProviderFragment_Impl for Raiz_Impl {
    fn Navigate(&self, direcao: NavigateDirection) -> Result<IRawElementProviderFragment, Error> {
        com_dados(&self.dados, |d| match direcao {
            NavigateDirection_FirstChild => d.filho(Some(0)),
            NavigateDirection_LastChild => d.filho(d.filhos.len().checked_sub(1)),
            _ => Err(Error::empty()),
        })
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY, Error> {
        Ok(ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect, Error> {
        com_dados(&self.dados, |d| Ok(d.geometria()?.capsula()))
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY, Error> {
        Ok(ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<(), Error> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot, Error> {
        com_dados(&self.dados, |d| d.raiz())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Raiz_Impl {
    fn ElementProviderFromPoint(
        &self,
        x: f64,
        y: f64,
    ) -> Result<IRawElementProviderFragment, Error> {
        com_dados(&self.dados, |d| {
            let geometria = d.geometria()?;
            let achado = d
                .elementos
                .iter()
                .find(|e| contem_ponto(geometria.elemento(e.area, e.caixa), x, y))
                .map(|e| Filho::Area(e.area))
                .unwrap_or(Filho::Anuncio);
            if let Some(i) = d.filhos.iter().position(|(f, _)| *f == achado) {
                d.filho(Some(i))
            } else {
                d.raiz()
            }
        })
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment, Error> {
        Err(Error::empty())
    }
}

/// Um texto, botão, opção ou liga/desliga. `GetPatternProvider` só oferece o que o tipo aceita.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    ISelectionItemProvider
)]
struct ProvedorFilho {
    dados: Weak<Mutex<Dados>>,
    geracao: u64,
    filho: Filho,
}

impl ProvedorFilho {
    fn ler<T>(&self, f: impl FnOnce(&Dados) -> Result<T, Error>) -> Result<T, Error> {
        com_dados(&self.dados, |d| {
            if d.geracao == self.geracao {
                f(d)
            } else {
                Err(indisponivel())
            }
        })
    }

    fn elemento<T>(&self, f: impl FnOnce(&ElementoLeitor) -> T) -> Result<T, Error> {
        self.ler(|d| match self.filho {
            Filho::Area(area) => d.elemento(area).map(f),
            Filho::Anuncio => Err(erro(UIA_E_INVALIDOPERATION)),
        })
    }

    fn ligado(&self) -> Result<bool, Error> {
        self.elemento(|e| e.ligado == Some(true))
    }

    /// Só posta a mensagem: quem age é a janela, pelo mesmo caminho do mouse.
    fn acionar(&self) -> Result<(), Error> {
        let area = self.elemento(|e| e.area)?;
        let hwnd = self.ler(|d| Ok(d.hwnd_entrada))?;
        // SAFETY: `PostMessageW` é assíncrono; handle inválido só devolve erro.
        unsafe {
            PostMessageW(
                Some(HWND(hwnd as *mut c_void)),
                WM_APP_LEITOR_ACIONAR,
                WPARAM(codigo(area) as usize),
                LPARAM(self.geracao as isize),
            )
        }
    }
}

impl IRawElementProviderSimple_Impl for ProvedorFilho_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions, Error> {
        Ok(opcoes())
    }

    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown, Error> {
        if self.filho == Filho::Anuncio {
            return Err(Error::empty());
        }
        let tipo = self.elemento(|e| e.tipo)?;
        match (id, tipo) {
            (UIA_InvokePatternId, TipoElemento::Botao) => {
                self.to_interface::<IInvokeProvider>().cast()
            }
            (UIA_TogglePatternId, TipoElemento::Interruptor) => {
                self.to_interface::<IToggleProvider>().cast()
            }
            (UIA_SelectionItemPatternId, TipoElemento::Opcao) => {
                self.to_interface::<ISelectionItemProvider>().cast()
            }
            _ => Err(Error::empty()),
        }
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT, Error> {
        self.ler(|d| {
            let (tipo, nome) = match self.filho {
                Filho::Anuncio => (
                    UIA_TextControlTypeId,
                    d.anuncio.as_deref().ok_or_else(indisponivel)?,
                ),
                Filho::Area(area) => {
                    let e = d.elemento(area)?;
                    let tipo = match e.tipo {
                        TipoElemento::Botao => UIA_ButtonControlTypeId,
                        TipoElemento::Opcao => UIA_RadioButtonControlTypeId,
                        TipoElemento::Interruptor => UIA_CheckBoxControlTypeId,
                    };
                    (tipo, e.nome.as_str())
                }
            };
            Ok(match id {
                UIA_ControlTypePropertyId => tipo.0.into(),
                UIA_NamePropertyId => BSTR::from(nome).into(),
                UIA_IsEnabledPropertyId
                | UIA_IsControlElementPropertyId
                | UIA_IsContentElementPropertyId => true.into(),
                UIA_LiveSettingPropertyId if self.filho == Filho::Anuncio => Polite.0.into(),
                _ => VARIANT::default(),
            })
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple, Error> {
        Err(Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for ProvedorFilho_Impl {
    fn Navigate(&self, direcao: NavigateDirection) -> Result<IRawElementProviderFragment, Error> {
        self.ler(|d| {
            let aqui = d.filhos.iter().position(|(f, _)| *f == self.filho);
            match direcao {
                NavigateDirection_Parent => d.raiz(),
                NavigateDirection_NextSibling => d.filho(aqui.map(|i| i + 1)),
                NavigateDirection_PreviousSibling => d.filho(aqui.and_then(|i| i.checked_sub(1))),
                _ => Err(Error::empty()),
            }
        })
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY, Error> {
        self.ler(|_| Ok(()))?;
        runtime_id(match self.filho {
            Filho::Anuncio => ID_TEXTO,
            Filho::Area(area) => codigo(area),
        })
    }

    fn BoundingRectangle(&self) -> Result<UiaRect, Error> {
        self.ler(|d| {
            let geometria = d.geometria()?;
            Ok(match self.filho {
                Filho::Anuncio => geometria.capsula(),
                Filho::Area(area) => geometria.elemento(area, d.elemento(area)?.caixa),
            })
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY, Error> {
        Ok(ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<(), Error> {
        self.ler(|_| Ok(()))
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot, Error> {
        self.ler(Dados::raiz)
    }
}

impl IInvokeProvider_Impl for ProvedorFilho_Impl {
    fn Invoke(&self) -> Result<(), Error> {
        self.acionar()
    }
}

impl IToggleProvider_Impl for ProvedorFilho_Impl {
    fn Toggle(&self) -> Result<(), Error> {
        self.acionar()
    }

    fn ToggleState(&self) -> Result<ToggleState, Error> {
        self.ligado().map(estado_do_interruptor)
    }
}

impl ISelectionItemProvider_Impl for ProvedorFilho_Impl {
    fn Select(&self) -> Result<(), Error> {
        if self.ligado()? {
            Ok(())
        } else {
            self.acionar()
        }
    }

    fn AddToSelection(&self) -> Result<(), Error> {
        Err(erro(UIA_E_INVALIDOPERATION))
    }

    fn RemoveFromSelection(&self) -> Result<(), Error> {
        Err(erro(UIA_E_INVALIDOPERATION))
    }

    fn IsSelected(&self) -> Result<BOOL, Error> {
        self.ligado().map(BOOL::from)
    }

    fn SelectionContainer(&self) -> Result<IRawElementProviderSimple, Error> {
        Err(Error::empty())
    }
}

fn estado_do_interruptor(ligado: bool) -> ToggleState {
    if ligado {
        ToggleState_On
    } else {
        ToggleState_Off
    }
}

/// A janela de desenho é só imagem: some para o leitor, que usa a de entrada.
#[implement(IRawElementProviderSimple)]
struct Desenho {
    hwnd: isize,
}

impl IRawElementProviderSimple_Impl for Desenho_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions, Error> {
        Ok(opcoes() | ProviderOptions_OverrideProvider)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown, Error> {
        Err(Error::empty())
    }

    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT, Error> {
        Ok(match id {
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => false.into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple, Error> {
        // SAFETY: janela de desenho desta cápsula; handle inválido só devolve erro.
        unsafe { UiaHostProviderFromHwnd(HWND(self.hwnd as *mut c_void)) }
    }
}

/// O que contar ao leitor depois de uma mudança. Só enviar com nada emprestado nem travado.
#[must_use]
#[derive(Default)]
pub(crate) struct Avisos {
    antigos: Vec<Provedor>,
    estrutura: Option<IRawElementProviderSimple>,
    propriedades: Vec<(IRawElementProviderSimple, UIA_PROPERTY_ID, VARIANT, VARIANT)>,
    anuncio: Option<(IRawElementProviderSimple, String, NotificationProcessing)>,
}

impl Avisos {
    pub(crate) fn enviar(self) {
        // SAFETY: todos os provedores são desta thread e continuam vivos durante cada chamada.
        unsafe {
            for antigo in self.antigos {
                let _ = UiaDisconnectProvider(&antigo.0);
            }
            if let Some(raiz) = self.estrutura {
                let _ = UiaRaiseStructureChangedEvent(
                    &raiz,
                    StructureChangeType_ChildrenInvalidated,
                    ptr::null_mut(),
                    0,
                );
            }
            for (provedor, id, antes, depois) in self.propriedades {
                let _ = UiaRaiseAutomationPropertyChangedEvent(&provedor, id, &antes, &depois);
            }
            if let Some((raiz, texto, processamento)) = self.anuncio {
                let _ = UiaRaiseNotificationEvent(
                    &raiz,
                    NotificationKind_Other,
                    processamento,
                    &BSTR::from(texto),
                    &BSTR::from("noclip.anuncio"),
                );
            }
        }
    }
}

pub(crate) struct LeitorCapsula {
    hwnd_desenho: HWND,
    hwnd_entrada: HWND,
    dados: Arc<Mutex<Dados>>,
    desenho: Option<IRawElementProviderSimple>,
}

impl LeitorCapsula {
    pub(crate) fn novo(hwnd_desenho: HWND, hwnd_entrada: HWND) -> Self {
        Self {
            hwnd_desenho,
            hwnd_entrada,
            dados: Arc::new(Mutex::new(Dados {
                ativo: true,
                hwnd_entrada: hwnd_entrada.0 as isize,
                geracao: 0,
                view: View::Parado,
                anuncio: None,
                elementos: Vec::new(),
                geometria: None,
                raiz: None,
                filhos: Vec::new(),
            })),
            desenho: None,
        }
    }

    /// Alguém já leu a cápsula: daí em diante o que ele segura precisa acompanhar a tela.
    pub(crate) fn em_uso(&self) -> bool {
        travar(&self.dados).raiz.is_some()
    }

    pub(crate) fn raiz(&self) -> Option<IRawElementProviderSimple> {
        travar(&self.dados).raiz.as_ref().map(|r| r.0.clone())
    }

    /// `None` depois de desconectado.
    pub(crate) fn desenho(&mut self) -> Option<IRawElementProviderSimple> {
        if !travar(&self.dados).ativo {
            return None;
        }
        let hwnd = self.hwnd_desenho.0 as isize;
        Some(
            self.desenho
                .get_or_insert_with(|| Desenho { hwnd }.into())
                .clone(),
        )
    }

    pub(crate) fn mover(&self, moldura: Moldura) {
        if let Some(geometria) = &mut travar(&self.dados).geometria {
            geometria.moldura = moldura;
        }
    }

    /// A área de uma mensagem do leitor, se ela ainda é a mesma da tela em que foi pedida.
    pub(crate) fn area_pedida(&self, wparam: WPARAM, lparam: LPARAM) -> Option<Area> {
        let area = *AREAS.get(wparam.0.checked_sub(1)?)?;
        let dados = travar(&self.dados);
        let vale =
            dados.ativo && dados.geracao as isize == lparam.0 && dados.elemento(area).is_ok();
        vale.then_some(area)
    }

    fn item(&self, geracao: u64, filho: Filho) -> (Filho, Provedor) {
        let item = ProvedorFilho {
            dados: Arc::downgrade(&self.dados),
            geracao,
            filho,
        };
        (filho, Provedor(item.into()))
    }

    /// Põe o que o leitor enxerga em dia com a tela.
    pub(crate) fn sincronizar(
        &self,
        m: &Machine,
        disp: &Disposicao,
        moldura: Moldura,
        avisar: bool,
    ) -> Avisos {
        let novos = elementos(m, disp);
        let anuncio = anuncio(m);
        let mut avisos = Avisos::default();

        let mut dados = travar(&self.dados);
        if !dados.ativo {
            return avisos;
        }
        dados.geometria = Some(Geometria {
            moldura,
            regua: disp.regua(),
        });
        let raiz = dados
            .raiz
            .get_or_insert_with(|| {
                let dados = Arc::downgrade(&self.dados);
                Provedor(Raiz { dados }.into())
            })
            .0
            .clone();

        let mesma_estrutura = dados.geracao > 0
            && dados.view == m.view
            && if m.view == View::Confirmar {
                // Outra pergunta é outra tela: um "Continuar" da anterior não vale nesta.
                dados.anuncio == anuncio
            } else {
                dados.anuncio.is_some() == anuncio.is_some()
            }
            && dados.elementos.len() == novos.len()
            && dados
                .elementos
                .iter()
                .zip(&novos)
                .all(|(a, b)| a.area == b.area);

        if mesma_estrutura {
            if avisar {
                avisos.propriedades = dados.mudancas(&novos, anuncio.as_deref());
            }
        } else {
            dados.geracao += 1;
            let geracao = dados.geracao;
            let filhos = anuncio
                .iter()
                .map(|_| Filho::Anuncio)
                .chain(novos.iter().map(|e| Filho::Area(e.area)))
                .map(|filho| self.item(geracao, filho))
                .collect();
            let antigos = std::mem::replace(&mut dados.filhos, filhos);
            avisos.antigos = antigos.into_iter().map(|(_, p)| p).collect();
            if avisar && geracao > 1 {
                avisos.estrutura = Some(raiz.clone());
            }
        }

        if avisar
            && dados.anuncio != anuncio
            && let Some(texto) = &anuncio
        {
            let processamento = if matches!(m.view, View::Confirmar | View::Assumir | View::Erro) {
                NotificationProcessing_ImportantMostRecent
            } else {
                NotificationProcessing_MostRecent
            };
            avisos.anuncio = Some((raiz, texto.clone(), processamento));
        }
        dados.view = m.view;
        dados.anuncio = anuncio;
        dados.elementos = novos;
        avisos
    }

    /// Solta os provedores antes de as janelas sumirem. Pode ser chamado mais de uma vez.
    pub(crate) fn desconectar(&mut self) {
        let mut provedores: Vec<IRawElementProviderSimple> = Vec::new();
        {
            let mut dados = travar(&self.dados);
            if !std::mem::replace(&mut dados.ativo, false) {
                return;
            }
            provedores.extend(dados.filhos.drain(..).map(|(_, p)| p.0));
            provedores.extend(dados.raiz.take().map(|r| r.0));
        }
        provedores.extend(self.desenho.take());
        // SAFETY: as janelas ainda existem; o provedor nulo desfaz o vínculo delas com o leitor.
        unsafe {
            for hwnd in [self.hwnd_entrada, self.hwnd_desenho] {
                UiaReturnRawElementProvider(hwnd, WPARAM(0), LPARAM(0), None);
            }
            for provedor in provedores {
                let _ = UiaDisconnectProvider(&provedor);
            }
        }
    }
}

impl Dados {
    /// O que mudou sem trocar os filhos: texto do anúncio, nome, estado e habilitado.
    fn mudancas(
        &self,
        novos: &[ElementoLeitor],
        anuncio: Option<&str>,
    ) -> Vec<(IRawElementProviderSimple, UIA_PROPERTY_ID, VARIANT, VARIANT)> {
        let mut out = Vec::new();
        for (filho, provedor) in &self.filhos {
            let mut mudou = |id, antes: VARIANT, depois: VARIANT| {
                out.push((provedor.0.clone(), id, antes, depois));
            };
            let nome = |s: &str| VARIANT::from(BSTR::from(s));
            let Filho::Area(area) = *filho else {
                let (antes, depois) = (self.anuncio.as_deref(), anuncio);
                if antes != depois {
                    mudou(
                        UIA_NamePropertyId,
                        nome(antes.unwrap_or_default()),
                        nome(depois.unwrap_or_default()),
                    );
                }
                continue;
            };
            let (Ok(a), Some(b)) = (self.elemento(area), novos.iter().find(|e| e.area == area))
            else {
                continue;
            };
            if let (Some(antes), Some(depois)) = (a.ligado, b.ligado)
                && antes != depois
            {
                if b.tipo == TipoElemento::Interruptor {
                    let estado = |ligado| VARIANT::from(estado_do_interruptor(ligado).0);
                    mudou(
                        UIA_ToggleToggleStatePropertyId,
                        estado(antes),
                        estado(depois),
                    );
                } else {
                    mudou(
                        UIA_SelectionItemIsSelectedPropertyId,
                        antes.into(),
                        depois.into(),
                    );
                }
            }
            if a.nome != b.nome {
                mudou(UIA_NamePropertyId, nome(&a.nome), nome(&b.nome));
            }
        }
        out
    }
}

/// Entrega um provedor em resposta a `WM_GETOBJECT`.
pub(crate) fn responder(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    provedor: &IRawElementProviderSimple,
) -> LRESULT {
    // SAFETY: chamado na thread da janela, com os parâmetros da própria mensagem.
    unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, provedor) }
}

pub(crate) fn pede_raiz(lparam: LPARAM) -> bool {
    lparam.0 as i32 == UiaRootObjectId
}
