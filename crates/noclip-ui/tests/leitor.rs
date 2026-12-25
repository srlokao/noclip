//! Provas 1 a 3 e 5 a 13 do pacote 5.8 (leitor de tela / UI Automation).
//! O PC está em uso: nenhum Narrador aberto, nenhum roubo de foco, janelas visíveis por até 2 s,
//! e o cliente UIA roda sempre em outra thread lendo apenas `ElementFromHandle` das janelas do teste.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod apoio;

use apoio::VigiaFoco;

use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::c_void,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, Once, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use noclip_core::{
    capsula::{AgenteVisto, Area, Machine},
    contrato::{DoneKind, Icon, Mode, Phase, View},
    diagnostico::{EntradaDiagnostico, secoes},
    medidas::Medidas,
};
use noclip_ui::{
    diagnostico::JanelaDiagnostico,
    janela::{Capsula, OpcoesCapsula, Ponteiro},
    leitor::{ElementoLeitor, TipoElemento, anuncio, elementos},
    texto::MedidorDirectWrite,
    vistas::{area_em, dispor},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
                CoInitializeEx,
            },
            Threading::{
                GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
                GetProcessHandleCount,
            },
            Variant::VARIANT,
        },
        UI::{
            Accessibility::{
                CUIAutomation, CUIAutomation8, IUIAutomation, IUIAutomation5, IUIAutomationElement,
                IUIAutomationNotificationEventHandler, IUIAutomationNotificationEventHandler_Impl,
                IUIAutomationPropertyChangedEventHandler,
                IUIAutomationPropertyChangedEventHandler_Impl, IUIAutomationSelectionItemPattern,
                IUIAutomationStructureChangedEventHandler,
                IUIAutomationStructureChangedEventHandler_Impl, IUIAutomationTogglePattern,
                NotificationKind, NotificationProcessing,
                NotificationProcessing_ImportantMostRecent, NotificationProcessing_MostRecent,
                StructureChangeType, ToggleState_On, TreeScope_Children, TreeScope_Subtree,
                UIA_ButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_E_ELEMENTNOTAVAILABLE,
                UIA_GroupControlTypeId, UIA_InvokePatternId, UIA_PROPERTY_ID,
                UIA_RadioButtonControlTypeId, UIA_SelectionItemPatternId, UIA_TextControlTypeId,
                UIA_TogglePatternId, UIA_ToggleToggleStatePropertyId,
            },
            WindowsAndMessaging::{
                DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostMessageW, TranslateMessage,
                WM_APP,
            },
        },
    },
    core::{BSTR, Error, Interface, implement},
};

fn exclusivo() -> MutexGuard<'static, ()> {
    static UMA: Mutex<()> = Mutex::new(());
    UMA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn garantir_mta() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        // SAFETY: mantém o apartamento MTA do processo vivo (decisão de `docs/DECISOES.md`).
        unsafe {
            let _ = CoIncrementMTAUsage();
        }
    });
    // SAFETY: inicializa a thread atual no apartamento MTA.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn criar_uia() -> IUIAutomation {
    garantir_mta();
    // SAFETY: cria o cliente `CUIAutomation8` (ou `CUIAutomation`) no apartamento MTA.
    unsafe {
        CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
            .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))
            .expect("criar cliente IUIAutomation")
    }
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega mensagens da thread STA das janelas do teste.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn rodar_em_thread_uia<T: Send + 'static>(
    f: impl FnOnce(IUIAutomation) -> T + Send + 'static,
) -> T {
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let uia = criar_uia();
        let res = f(uia);
        let _ = tx.send(res);
    });
    let limite = Instant::now() + Duration::from_secs(5);
    loop {
        bombear();
        if let Ok(res) = rx.try_recv() {
            let _ = handle.join();
            bombear();
            return res;
        }
        assert!(
            Instant::now() < limite,
            "timeout esperando thread do cliente UI Automation"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn maquinas_de_todas_as_vistas() -> Vec<(View, Machine)> {
    let mut desconectado = Machine::default();
    desconectado.view = View::Desconectado;
    desconectado.connected = false;
    desconectado.reduced = true;

    let mut parado = Machine::default();
    parado.connected = true;
    parado.view = View::Parado;
    parado.reduced = true;

    let mut entrada = Machine::default();
    entrada.connected = true;
    entrada.view = View::Entrada;
    entrada.audio = true;
    entrada.reduced = true;

    let mut menu = Machine::default();
    menu.connected = true;
    menu.view = View::Menu;
    menu.mode = Mode::Mostrar;
    menu.reduced = true;
    menu.visible = true;
    menu.model = "gemini-2.5".to_owned();

    let mut dados = menu.clone();
    dados.view = View::Dados;
    let mut escolher = menu.clone();
    escolher.view = View::Escolher;

    let mut agente = parado.clone();
    agente.view = View::Agente;
    agente.agente = Some(AgenteVisto {
        texto: "Claude: Lendo os arquivos".to_owned(),
        icone: Icon::Teclado,
    });

    let mut trabalhando = Machine::default();
    trabalhando.connected = true;
    trabalhando.busy = true;
    trabalhando.reduced = true;
    trabalhando.working("Abrindo o navegador", Some(Icon::Globo), Phase::Agindo);
    trabalhando.hover = Some(Area::Stop);

    let mut ouvindo = Machine::default();
    ouvindo.connected = true;
    ouvindo.reduced = true;
    ouvindo.listen();

    let mut confirmar = Machine::default();
    confirmar.connected = true;
    confirmar.reduced = true;
    confirmar.confirm(
        "Apagar arquivo?",
        "Essa ação não pode ser desfeita.",
        "Apagar",
        Icon::Lixeira,
    );

    let mut assumir = Machine::default();
    assumir.connected = true;
    assumir.reduced = true;
    assumir.handoff("Digite sua senha no site e clique em Continuar.");

    let mut pronto = Machine::default();
    pronto.connected = true;
    pronto.reduced = true;
    pronto.finish(DoneKind::Done, "Pronto, janela aberta.");

    let mut pergunta = Machine::default();
    pergunta.connected = true;
    pergunta.reduced = true;
    pergunta.finish(DoneKind::Ask, "Qual conta devo usar?");

    let mut erro = Machine::default();
    erro.connected = true;
    erro.reduced = true;
    erro.finish(DoneKind::Error, "Não encontrei o botão.");

    vec![
        (View::Desconectado, desconectado),
        (View::Parado, parado),
        (View::Entrada, entrada),
        (View::Menu, menu),
        (View::Dados, dados),
        (View::Escolher, escolher),
        (View::Agente, agente),
        (View::Trabalhando, trabalhando),
        (View::Ouvindo, ouvindo),
        (View::Confirmar, confirmar),
        (View::Assumir, assumir),
        (View::Pronto, pronto),
        (View::Pergunta, pergunta),
        (View::Erro, erro),
    ]
}

// ------------------------------------------------------------------ Prova 1

#[test]
fn prova_1_elementos_e_anuncio_em_todas_as_vistas() {
    let medidor = MedidorDirectWrite::criar().expect("medidor DirectWrite");
    let vistas = maquinas_de_todas_as_vistas();
    assert_eq!(vistas.len(), View::TODOS.len());

    for (view, m) in &vistas {
        let disp = dispor(m, 1.0, &medidor);
        let lista = elementos(m, &disp);

        assert!(
            !lista.is_empty(),
            "vista {view:?} deveria expor ao menos um elemento"
        );

        let mut nomes = HashSet::new();
        for elem in &lista {
            assert!(
                !elem.nome.trim().is_empty(),
                "nome vazio em {view:?} / {:?}",
                elem.area
            );
            assert!(
                nomes.insert(elem.nome.clone()),
                "nome repetido {:?} na vista {view:?}",
                elem.nome
            );
            assert!(
                !matches!(elem.area, Area::Entry),
                "Entry não entra no leitor ({view:?})"
            );
        }

        // Toda área clicável de `disp.areas` (exceto Entry) está coberta.
        for &(area, _) in &disp.areas {
            if matches!(area, Area::Entry) {
                continue;
            }
            assert!(
                lista.iter().any(|e| e.area == area),
                "área {area:?} ausente em elementos() na vista {view:?}"
            );
        }

        // Ordem visual: y0 crescente, depois x0 crescente.
        for par in lista.windows(2) {
            let ord = par[0]
                .caixa
                .y0
                .total_cmp(&par[1].caixa.y0)
                .then_with(|| par[0].caixa.x0.total_cmp(&par[1].caixa.x0));
            assert!(
                ord.is_le(),
                "ordem visual quebrada em {view:?}: {:?} antes de {:?}",
                par[0].area,
                par[1].area
            );
        }

        // `anuncio` nas vistas certas.
        let an = anuncio(m);
        match view {
            View::Trabalhando
            | View::Confirmar
            | View::Pergunta
            | View::Assumir
            | View::Pronto
            | View::Erro => {
                let txt = an.unwrap_or_else(|| panic!("anuncio esperado em {view:?}"));
                assert!(!txt.trim().is_empty(), "anuncio vazio em {view:?}");
            }
            View::Desconectado
            | View::Parado
            | View::Agente
            | View::Entrada
            | View::Menu
            | View::Dados
            | View::Escolher
            | View::Ouvindo => {
                assert!(an.is_none(), "anuncio não esperado em {view:?}: {an:?}");
            }
        }
    }

    // Pausado, o mesmo botão continua.
    let mut m_pausado = Machine::default();
    m_pausado.connected = true;
    m_pausado.busy = true;
    m_pausado.working("Pausado", Some(Icon::Mao), Phase::Pausado);
    m_pausado.paused = true;
    let disp_p = dispor(&m_pausado, 1.0, &medidor);
    let pause_el = elementos(&m_pausado, &disp_p)
        .into_iter()
        .find(|e| e.area == Area::Pause)
        .expect("Pause em Trabalhando pausado");
    assert_eq!(pause_el.nome, "Continuar");
}

// ------------------------------------------------------------------ Prova 2

#[derive(Debug)]
struct FilhoLido {
    nome: String,
    tipo_controle: i32,
    habilitado: bool,
    ligado: Option<bool>,
    rect: (i32, i32, i32, i32),
}

fn bstr_texto(b: &BSTR) -> String {
    String::from_utf16_lossy(b)
}

fn ler_arvore_capsula(
    uia: &IUIAutomation,
    hwnd_entrada: isize,
    hwnd_desenho: isize,
) -> (String, i32, Vec<FilhoLido>, bool, bool) {
    // SAFETY: chamadas COM no cliente UIA da thread auxiliar apontando apenas para HWNDs do teste.
    unsafe {
        let desenho = uia
            .ElementFromHandle(HWND(hwnd_desenho as *mut c_void))
            .expect("ElementFromHandle desenho");
        let desenho_ctrl = desenho
            .CurrentIsControlElement()
            .unwrap_or_default()
            .as_bool();
        let desenho_cont = desenho
            .CurrentIsContentElement()
            .unwrap_or_default()
            .as_bool();

        let raiz = uia
            .ElementFromHandle(HWND(hwnd_entrada as *mut c_void))
            .expect("ElementFromHandle entrada");
        let nome_raiz = bstr_texto(&raiz.CurrentName().expect("nome raiz"));
        let tipo_raiz = raiz.CurrentControlType().expect("tipo raiz").0;

        let cond = uia.CreateTrueCondition().expect("TrueCondition");
        let filhos = raiz
            .FindAll(TreeScope_Children, &cond)
            .expect("FindAll children");
        let n = filhos.Length().expect("Length");
        let mut lidos = Vec::with_capacity(n as usize);
        for i in 0..n {
            let el = filhos.GetElement(i).expect("GetElement");
            // Janela popup própria do campo (`Noclip_Campo`) tem HWND nativo; os fragmentos da cápsula não.
            if el.CurrentNativeWindowHandle().is_ok_and(|h| !h.0.is_null()) {
                continue;
            }
            let nome = bstr_texto(&el.CurrentName().expect("nome filho"));
            let tipo = el.CurrentControlType().expect("tipo filho").0;
            let hab = el.CurrentIsEnabled().expect("habilitado").as_bool();
            let r = el.CurrentBoundingRectangle().expect("rect");
            let ligado = if tipo == UIA_CheckBoxControlTypeId.0 {
                let pat: IUIAutomationTogglePattern = el
                    .GetCurrentPatternAs(UIA_TogglePatternId)
                    .expect("TogglePattern");
                Some(pat.CurrentToggleState().expect("ToggleState") == ToggleState_On)
            } else if tipo == UIA_RadioButtonControlTypeId.0 {
                let pat: IUIAutomationSelectionItemPattern = el
                    .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                    .expect("SelectionItemPattern");
                Some(pat.CurrentIsSelected().expect("IsSelected").as_bool())
            } else {
                None
            };
            lidos.push(FilhoLido {
                nome,
                tipo_controle: tipo,
                habilitado: hab,
                ligado,
                rect: (r.left, r.top, r.right, r.bottom),
            });
        }
        (nome_raiz, tipo_raiz, lidos, desenho_ctrl, desenho_cont)
    }
}

#[test]
fn prova_2_uia_em_todas_as_vistas_e_nome_do_campo() {
    let _g = exclusivo();
    let foco = VigiaFoco::nova();
    let medidor = MedidorDirectWrite::criar().expect("medidor");

    let opcoes = OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        ..Default::default()
    };
    let capsula = Capsula::criar_com_opcoes(opcoes).expect("criar cápsula");
    capsula.mostrar();
    bombear();

    let hwnd_e = capsula.hwnd_entrada().0 as isize;
    let hwnd_d = capsula.hwnd_desenho().0 as isize;
    let hwnd_edit = capsula.campo().hwnd_edit().0 as isize;

    for (view, m) in maquinas_de_todas_as_vistas() {
        capsula.atualizar(&m);
        bombear();

        let disp = dispor(&m, 1.0, &medidor);
        let esperados: Vec<ElementoLeitor> = elementos(&m, &disp);
        let esp_anuncio = anuncio(&m);
        let entrada_rect = capsula.geometria().entrada;

        let (nome_raiz, tipo_raiz, lidos, desenho_ctrl, desenho_cont) =
            rodar_em_thread_uia(move |uia| ler_arvore_capsula(&uia, hwnd_e, hwnd_d));

        assert_eq!(nome_raiz, "Noclip");
        assert_eq!(tipo_raiz, UIA_GroupControlTypeId.0);
        assert!(
            !desenho_ctrl && !desenho_cont,
            "janela de desenho não pode aparecer como controle/conteúdo (ctrl={desenho_ctrl}, cont={desenho_cont})"
        );

        let mut iter = lidos.iter();
        if let Some(txt) = &esp_anuncio {
            let primeiro = iter
                .next()
                .unwrap_or_else(|| panic!("filho de anúncio faltando em {view:?}"));
            assert_eq!(primeiro.tipo_controle, UIA_TextControlTypeId.0);
            assert_eq!(&primeiro.nome, txt);
        }

        let restantes: Vec<&FilhoLido> = iter.collect();
        assert_eq!(
            restantes.len(),
            esperados.len(),
            "quantidade de elementos difere em {view:?}"
        );

        for (lido, esp) in restantes.iter().zip(esperados.iter()) {
            assert_eq!(
                lido.nome, esp.nome,
                "nome difere em {view:?} / {:?}",
                esp.area
            );
            let tipo_esp = match esp.tipo {
                TipoElemento::Botao => UIA_ButtonControlTypeId.0,
                TipoElemento::Opcao => UIA_RadioButtonControlTypeId.0,
                TipoElemento::Interruptor => UIA_CheckBoxControlTypeId.0,
            };
            assert_eq!(
                lido.tipo_controle, tipo_esp,
                "tipo difere em {view:?} / {:?}",
                esp.area
            );
            assert!(lido.habilitado, "{view:?} / {:?}", esp.area);
            assert_eq!(
                lido.ligado, esp.ligado,
                "ligado difere em {view:?} / {:?}",
                esp.area
            );

            // Caixa em pixels de tela precisa bater com `area_em` no centro dela.
            let (l, t, r, b) = lido.rect;
            assert!(r > l && b > t, "caixa vazia em {view:?} / {:?}", esp.area);
            let cx_rel = (l + r) as f32 * 0.5 - entrada_rect.x as f32;
            let cy_rel = (t + b) as f32 * 0.5 - entrada_rect.y as f32;
            let achado = area_em(&disp, disp.largura, disp.altura, cx_rel, cy_rel);
            assert_eq!(
                achado,
                Some(esp.area),
                "centro da caixa UIA ({cx_rel}, {cy_rel}) não bate com area_em em {view:?} / {:?}",
                esp.area
            );
        }

        // Nome do campo EDIT via IAccPropServices nas vistas com campo.
        if matches!(view, View::Entrada | View::Pergunta) {
            let nome_edit = rodar_em_thread_uia(move |uia| {
                // SAFETY: lê apenas o nome acessível do controle `EDIT` criado pelo teste.
                unsafe {
                    let el = uia
                        .ElementFromHandle(HWND(hwnd_edit as *mut c_void))
                        .expect("ElementFromHandle edit");
                    bstr_texto(&el.CurrentName().expect("nome do EDIT"))
                }
            });
            let esperado_edit = if view == View::Pergunta {
                "Sua resposta"
            } else {
                "O que você quer fazer?"
            };
            assert_eq!(nome_edit, esperado_edit, "nome do EDIT em {view:?}");
        }
    }

    foco.conferir();
}

// ------------------------------------------------------------------ Prova 3

#[test]
fn prova_3_navegacao_completa_e_hit_test() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.view = View::Menu;
    m.reduced = true;

    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m,
        ..Default::default()
    })
    .expect("criar cápsula");
    capsula.mostrar();
    bombear();

    let hwnd_e = capsula.hwnd_entrada().0 as isize;

    let (ida, volta, pontos_ok) = rodar_em_thread_uia(move |uia| {
        // SAFETY: navega pela árvore UIA apenas a partir do `HWND` criado pelo teste.
        unsafe {
            let walker = uia.ControlViewWalker().expect("ControlViewWalker");
            let raiz = uia
                .ElementFromHandle(HWND(hwnd_e as *mut c_void))
                .expect("ElementFromHandle");

            let mut nomes_ida = Vec::new();
            let mut ultimo: Option<IUIAutomationElement> = None;
            let mut cur = walker.GetFirstChildElement(&raiz).ok();
            let mut pontos_bateram = 0usize;

            while let Some(el) = cur {
                let pai = walker.GetParentElement(&el).expect("GetParentElement");
                assert_eq!(bstr_texto(&pai.CurrentName().expect("nome pai")), "Noclip");

                let eh_hwnd_campo = el.CurrentNativeWindowHandle().is_ok_and(|h| !h.0.is_null());
                let nome = bstr_texto(&el.CurrentName().expect("nome filho"));
                if !eh_hwnd_campo {
                    let r = el.CurrentBoundingRectangle().expect("rect filho");
                    let pt = POINT {
                        x: (r.left + r.right) / 2,
                        y: (r.top + r.bottom) / 2,
                    };
                    let sob_ponto = uia.ElementFromPoint(pt).expect("ElementFromPoint");
                    if bstr_texto(&sob_ponto.CurrentName().expect("nome ponto")) == nome {
                        pontos_bateram += 1;
                    }
                    nomes_ida.push(nome);
                }
                ultimo = Some(el.clone());
                cur = walker.GetNextSiblingElement(&el).ok();
            }

            let mut nomes_volta = Vec::new();
            let mut cur_back = ultimo;
            while let Some(el) = cur_back {
                if !el.CurrentNativeWindowHandle().is_ok_and(|h| !h.0.is_null()) {
                    nomes_volta.push(bstr_texto(&el.CurrentName().expect("nome volta")));
                }
                cur_back = walker.GetPreviousSiblingElement(&el).ok();
            }
            nomes_volta.reverse();
            (nomes_ida, nomes_volta, pontos_bateram)
        }
    });

    assert_eq!(ida.len(), 9, "Menu deve ter 9 botões/opções/interruptores");
    assert_eq!(
        ida, volta,
        "navegação NextSibling e PreviousSibling devem bater"
    );
    assert_eq!(
        pontos_ok,
        ida.len(),
        "ElementFromPoint deve acertar cada elemento no seu centro"
    );
}

// ------------------------------------------------------------------ Prova 5

#[test]
fn prova_5_elemento_antigo_apos_troca_de_vista_e_fechamento() {
    let _g = exclusivo();
    let mut m_menu = Machine::default();
    m_menu.connected = true;
    m_menu.view = View::Menu;
    m_menu.reduced = true;

    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m_menu,
        ..Default::default()
    })
    .expect("criar cápsula");
    capsula.mostrar();
    bombear();

    let hwnd_e = capsula.hwnd_entrada().0 as isize;

    // Thread UIA segura a raiz e um filho do Menu e sincroniza com a thread STA via canais.
    let (tx_pronto, rx_pronto) = mpsc::channel();
    let (tx_trocar, rx_trocar) = mpsc::channel();
    let (tx_trocado, rx_trocado) = mpsc::channel();
    let (tx_fechar, rx_fechar) = mpsc::channel();
    let (tx_fim, rx_fim) = mpsc::channel();

    let worker = thread::spawn(move || {
        let uia = criar_uia();
        // SAFETY: opera via cliente UIA apenas sobre a janela criada pelo teste.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd_e as *mut c_void))
                .expect("ElementFromHandle");
            let cond = uia.CreateTrueCondition().expect("TrueCondition");
            let filhos = raiz
                .FindAll(TreeScope_Children, &cond)
                .expect("FindAll children");
            let mut filho = None;
            for i in 0..filhos.Length().expect("Length") {
                let el = filhos.GetElement(i).expect("GetElement");
                if bstr_texto(&el.CurrentName().unwrap_or_default()) == "Sair" {
                    filho = Some(el);
                    break;
                }
            }
            let filho = filho.expect("botão Sair no Menu");
            assert!(filho.CurrentName().is_ok());
            let pat_inv: windows::Win32::UI::Accessibility::IUIAutomationInvokePattern = filho
                .GetCurrentPatternAs(UIA_InvokePatternId)
                .expect("InvokePattern em Sair");

            let _ = tx_pronto.send(());
            let _ = rx_trocar.recv();

            // Após trocar para Parado, o filho do Menu deve devolver erro limpo.
            let err_nome = filho.CurrentName().err().map(|e| e.code().0 as u32);
            let err_rect = filho
                .CurrentBoundingRectangle()
                .err()
                .map(|e| e.code().0 as u32);
            let err_inv = pat_inv.Invoke().err().map(|e| e.code().0 as u32);

            let _ = tx_trocado.send((err_nome, err_rect, err_inv));
            let _ = rx_fechar.recv();

            // Após fechar a cápsula, tanto o filho quanto a raiz devem devolver erro limpo.
            let raiz_apos = raiz.CurrentName().err().map(|e| e.code().0 as u32);
            let filho_apos = filho.CurrentName().err().map(|e| e.code().0 as u32);
            let _ = tx_fim.send((raiz_apos, filho_apos));
        }
    });

    while rx_pronto.try_recv().is_err() {
        bombear();
        thread::sleep(Duration::from_millis(2));
    }

    // Troca de vista: Menu -> Parado.
    let mut m_parado = Machine::default();
    m_parado.connected = true;
    m_parado.view = View::Parado;
    m_parado.reduced = true;
    capsula.atualizar(&m_parado);
    bombear();
    let _ = tx_trocar.send(());

    let (err_nome, err_rect, err_inv) = loop {
        bombear();
        if let Ok(r) = rx_trocado.try_recv() {
            break r;
        }
        thread::sleep(Duration::from_millis(2));
    };

    assert_eq!(err_nome, Some(UIA_E_ELEMENTNOTAVAILABLE));
    assert_eq!(err_rect, Some(UIA_E_ELEMENTNOTAVAILABLE));
    assert_eq!(err_inv, Some(UIA_E_ELEMENTNOTAVAILABLE));

    // Fecha e destrói a cápsula.
    drop(capsula);
    bombear();
    let _ = tx_fechar.send(());

    let (raiz_apos, filho_apos) = rx_fim.recv_timeout(Duration::from_secs(5)).expect("fim");
    let _ = worker.join();

    assert!(raiz_apos.is_some(), "raiz após fechar deve retornar erro");
    assert!(filho_apos.is_some(), "filho após fechar deve retornar erro");
}

// ------------------------------------------------------------------ Prova 6

#[implement(IUIAutomationNotificationEventHandler)]
struct OuvinteNotificacao {
    contagem: Arc<AtomicUsize>,
    recebidos: Arc<Mutex<Vec<(String, NotificationProcessing)>>>,
}

impl IUIAutomationNotificationEventHandler_Impl for OuvinteNotificacao_Impl {
    fn HandleNotificationEvent(
        &self,
        _sender: windows_core::Ref<'_, IUIAutomationElement>,
        _notificationkind: NotificationKind,
        notificationprocessing: NotificationProcessing,
        displaystring: &BSTR,
        _activityid: &BSTR,
    ) -> Result<(), Error> {
        self.contagem.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut v) = self.recebidos.lock() {
            v.push((bstr_texto(displaystring), notificationprocessing));
        }
        Ok(())
    }
}

#[implement(IUIAutomationStructureChangedEventHandler)]
struct OuvinteEstrutura {
    contagem: Arc<AtomicUsize>,
}

impl IUIAutomationStructureChangedEventHandler_Impl for OuvinteEstrutura_Impl {
    fn HandleStructureChangedEvent(
        &self,
        _sender: windows_core::Ref<'_, IUIAutomationElement>,
        _changetype: StructureChangeType,
        _runtimeid: *const windows::Win32::System::Com::SAFEARRAY,
    ) -> Result<(), Error> {
        self.contagem.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[implement(IUIAutomationPropertyChangedEventHandler)]
struct OuvintePropriedade {
    contagem: Arc<AtomicUsize>,
}

impl IUIAutomationPropertyChangedEventHandler_Impl for OuvintePropriedade_Impl {
    fn HandlePropertyChangedEvent(
        &self,
        _sender: windows_core::Ref<'_, IUIAutomationElement>,
        _propertyid: UIA_PROPERTY_ID,
        _newvalue: &VARIANT,
    ) -> Result<(), Error> {
        self.contagem.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn prova_6_contagem_de_eventos_atividade_e_troca_de_vista() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.busy = true;
    m.reduced = true;
    m.working("Pensando…", None, Phase::Pensando);

    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..Default::default()
    })
    .expect("criar cápsula");
    capsula.mostrar();
    bombear();

    let hwnd_e = capsula.hwnd_entrada().0 as isize;
    let n_notif = Arc::new(AtomicUsize::new(0));
    let n_estrut = Arc::new(AtomicUsize::new(0));
    let n_prop = Arc::new(AtomicUsize::new(0));
    let recebidos = Arc::new(Mutex::new(Vec::new()));

    let (tx_pronto, rx_pronto) = mpsc::channel();
    let (tx_parar, rx_parar) = mpsc::channel();

    let n_notif_w = Arc::clone(&n_notif);
    let n_estrut_w = Arc::clone(&n_estrut);
    let n_prop_w = Arc::clone(&n_prop);
    let recebidos_w = Arc::clone(&recebidos);

    let worker = thread::spawn(move || {
        let uia = criar_uia();
        // SAFETY: opera via cliente UIA apenas sobre a janela criada pelo teste.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd_e as *mut c_void))
                .expect("ElementFromHandle");
            let uia5: IUIAutomation5 = uia.cast().expect("IUIAutomation5");

            let h_notif: IUIAutomationNotificationEventHandler = OuvinteNotificacao {
                contagem: n_notif_w,
                recebidos: recebidos_w,
            }
            .into();
            let h_estrut: IUIAutomationStructureChangedEventHandler = OuvinteEstrutura {
                contagem: n_estrut_w,
            }
            .into();
            let h_prop: IUIAutomationPropertyChangedEventHandler =
                OuvintePropriedade { contagem: n_prop_w }.into();

            uia5.AddNotificationEventHandler(&raiz, TreeScope_Subtree, None, &h_notif)
                .expect("AddNotificationEventHandler");
            uia.AddStructureChangedEventHandler(&raiz, TreeScope_Subtree, None, &h_estrut)
                .expect("AddStructureChangedEventHandler");
            uia.AddPropertyChangedEventHandlerNativeArray(
                &raiz,
                TreeScope_Subtree,
                None,
                &h_prop,
                &[UIA_ToggleToggleStatePropertyId],
            )
            .expect("AddPropertyChangedEventHandlerNativeArray");

            let _ = tx_pronto.send(());
            let _ = rx_parar.recv();
            let _ = uia.RemoveAllEventHandlers();
        }
    });

    while rx_pronto.try_recv().is_err() {
        bombear();
        thread::sleep(Duration::from_millis(2));
    }

    // 1. Troca de atividade na mesma vista (Trabalhando): 1 notificação normal, 0 estrutura.
    m.activity(
        "Abrindo o navegador",
        Some(Icon::Globo),
        Some(Phase::Agindo),
    );
    capsula.atualizar(&m);

    let limite = Instant::now() + Duration::from_secs(2);
    while n_notif.load(Ordering::SeqCst) < 1 && Instant::now() < limite {
        bombear();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        n_notif.load(Ordering::SeqCst),
        1,
        "1 anúncio por troca de atividade"
    );
    assert_eq!(
        n_estrut.load(Ordering::SeqCst),
        0,
        "troca de atividade não muda a estrutura"
    );

    // 2. Troca de vista (Trabalhando -> Confirmar): 1 evento de estrutura + 1 notificação prioritária.
    m.confirm(
        "Confirmar envio?",
        "Vai mandar o e-mail.",
        "Enviar",
        Icon::Email,
    );
    capsula.atualizar(&m);

    let limite = Instant::now() + Duration::from_secs(2);
    while (n_notif.load(Ordering::SeqCst) < 2 || n_estrut.load(Ordering::SeqCst) < 1)
        && Instant::now() < limite
    {
        bombear();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        n_notif.load(Ordering::SeqCst),
        2,
        "2º anúncio ao trocar para Confirmar"
    );
    assert_eq!(
        n_estrut.load(Ordering::SeqCst),
        1,
        "1 evento de estrutura ao trocar de vista"
    );

    // 3. Troca só de `ligado` no Menu: 1 evento de propriedade, sem novo evento de estrutura.
    let mut m_menu = Machine::default();
    m_menu.connected = true;
    m_menu.view = View::Menu;
    m_menu.reduced = true;
    m_menu.visible = false;
    capsula.atualizar(&m_menu);
    let limite = Instant::now() + Duration::from_secs(2);
    while n_estrut.load(Ordering::SeqCst) < 2 && Instant::now() < limite {
        bombear();
        thread::sleep(Duration::from_millis(5));
    }
    let estrut_antes = n_estrut.load(Ordering::SeqCst);

    m_menu.visible = true;
    capsula.atualizar(&m_menu);
    let limite = Instant::now() + Duration::from_secs(2);
    while n_prop.load(Ordering::SeqCst) < 1 && Instant::now() < limite {
        bombear();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        n_prop.load(Ordering::SeqCst),
        1,
        "mudar ligado deve emitir 1 evento de propriedade"
    );
    assert_eq!(
        n_estrut.load(Ordering::SeqCst),
        estrut_antes,
        "mudar só ligado não deve emitir evento de estrutura"
    );

    let _ = tx_parar.send(());
    let _ = worker.join();

    let lista = recebidos.lock().unwrap().clone();
    assert_eq!(lista.len(), 2);
    assert_eq!(lista[0].0, "Abrindo o navegador");
    assert_eq!(lista[0].1, NotificationProcessing_MostRecent);
    assert_eq!(lista[1].0, "Confirmar envio? Vai mandar o e-mail.");
    assert_eq!(lista[1].1, NotificationProcessing_ImportantMostRecent);
}

// ------------------------------------------------------------------ Prova 7

fn contar_recursos() -> (u32, u32, u32) {
    // SAFETY: consulta contadores de handles, GDI e USER do processo atual.
    unsafe {
        let proc = GetCurrentProcess();
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(proc, &mut handles);
        let gdi = GetGuiResources(proc, GR_GDIOBJECTS);
        let user = GetGuiResources(proc, GR_USEROBJECTS);
        (handles, gdi, user)
    }
}

#[test]
fn prova_7_50_ciclos_sem_vazamento_de_handles_gdi_user() {
    let _g = exclusivo();

    let rodar_ciclo = || {
        let mut m = Machine::default();
        m.connected = true;
        m.view = View::Menu;
        m.reduced = true;

        let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
            dpi_forcado: Some(96),
            foco_no_clique_campo: false,
            maquina: m,
            ..Default::default()
        })
        .expect("criar cápsula");
        capsula.mostrar();
        bombear();

        let hwnd_e = capsula.hwnd_entrada().0 as isize;
        let hwnd_d = capsula.hwnd_desenho().0 as isize;
        let (_, _, filhos, _, _) =
            rodar_em_thread_uia(move |uia| ler_arvore_capsula(&uia, hwnd_e, hwnd_d));
        assert_eq!(filhos.len(), 9);
        drop(capsula);
        bombear();
    };

    // Aquecimento para estabilizar pools internos do Windows/UIA/DWM.
    for _ in 0..3 {
        rodar_ciclo();
    }
    thread::sleep(Duration::from_millis(50));
    bombear();

    let (h0, g0, u0) = contar_recursos();
    for _ in 0..50 {
        rodar_ciclo();
    }
    thread::sleep(Duration::from_millis(50));
    bombear();
    let (h1, g1, u1) = contar_recursos();

    let dh = h1 as i64 - h0 as i64;
    let dg = g1 as i64 - g0 as i64;
    let du = u1 as i64 - u0 as i64;

    assert!(
        dh <= 20,
        "handles cresceram demais após 50 ciclos: {h0} -> {h1} (delta {dh})"
    );
    assert!(
        dg <= 4,
        "objetos GDI cresceram após 50 ciclos: {g0} -> {g1} (delta {dg})"
    );
    assert!(
        du <= 4,
        "objetos USER cresceram após 50 ciclos: {u0} -> {u1} (delta {du})"
    );
}

// ------------------------------------------------------------------ Prova 8

#[test]
fn prova_8_janela_diagnostico_lida_por_uia() {
    let _g = exclusivo();
    let medidas = Medidas::new();
    let lista = secoes(&EntradaDiagnostico {
        conectado: true,
        modo: Mode::Fazer,
        modelo: "gemini-2.5",
        provedor: "gemini",
        atalho: "Ctrl+Espaço",
        medidas: medidas.resumo(),
        ..Default::default()
    });

    let diag = JanelaDiagnostico::nova_com_opcoes(true, false, Some(96)).expect("criar diag");
    diag.mostrar(&lista, (100, 100)).expect("mostrar diag");
    bombear();

    let hwnd_diag = diag.hwnd().expect("hwnd diag").0 as isize;

    let (textos, tem_botao_fechar) = rodar_em_thread_uia(move |uia| {
        // SAFETY: lê somente a subárvore da janela de diagnóstico criada pelo teste.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd_diag as *mut c_void))
                .expect("ElementFromHandle diag");
            let cond = uia.CreateTrueCondition().expect("TrueCondition");
            let todos = raiz
                .FindAll(TreeScope_Subtree, &cond)
                .expect("FindAll subtree");
            let n = todos.Length().expect("Length");
            let mut textos = Vec::new();
            let mut botao_fechar = false;
            for i in 0..n {
                let el = todos.GetElement(i).expect("GetElement");
                let nome = bstr_texto(&el.CurrentName().unwrap_or_default());
                let tipo = el.CurrentControlType().map(|c| c.0).unwrap_or(0);
                if tipo == UIA_ButtonControlTypeId.0 && nome == "Fechar" {
                    botao_fechar = true;
                }
                if !nome.is_empty() {
                    textos.push(nome);
                }
            }
            (textos, botao_fechar)
        }
    });

    diag.fechar();
    bombear();

    assert!(
        tem_botao_fechar,
        "cliente UIA deve encontrar o botão 'Fechar' na janela de diagnóstico"
    );
    for sec in &lista {
        assert!(
            textos.iter().any(|t| t == &sec.titulo),
            "título {:?} não encontrado via UIA",
            sec.titulo
        );
        for (k, v) in &sec.linhas {
            assert!(
                textos.iter().any(|t| t == k),
                "chave {:?} não encontrada via UIA",
                k
            );
            assert!(
                textos.iter().any(|t| t == v),
                "valor {:?} não encontrado via UIA",
                v
            );
        }
    }
}

// ------------------------------------------------------------------ Prova 9

fn cliques(capsula: &Capsula) -> Rc<RefCell<Vec<Area>>> {
    let vistos = Rc::new(RefCell::new(Vec::new()));
    let destino = Rc::clone(&vistos);
    capsula.ao_ponteiro(move |_, p| {
        if let Ponteiro::Clicou(area) = p {
            destino.borrow_mut().push(area);
        }
    });
    vistos
}

/// SAFETY de quem chama: `raiz` é a janela de entrada criada pelo teste.
unsafe fn filhos_da(raiz: &IUIAutomationElement, uia: &IUIAutomation) -> Vec<IUIAutomationElement> {
    // SAFETY: só lê a árvore da janela do teste.
    unsafe {
        let cond = uia.CreateTrueCondition().expect("TrueCondition");
        let filhos = raiz.FindAll(TreeScope_Children, &cond).expect("FindAll");
        (0..filhos.Length().expect("Length"))
            .map(|i| filhos.GetElement(i).expect("GetElement"))
            .filter(|e| !e.CurrentNativeWindowHandle().is_ok_and(|h| !h.0.is_null()))
            .collect()
    }
}

fn escolher(hwnd: isize, nome: &'static str) {
    rodar_em_thread_uia(move |uia| {
        // SAFETY: age apenas sobre a janela criada pelo teste.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd as *mut c_void))
                .expect("ElementFromHandle");
            let filho = filhos_da(&raiz, &uia)
                .into_iter()
                .find(|e| bstr_texto(&e.CurrentName().unwrap_or_default()) == nome)
                .expect("opção");
            let pat: IUIAutomationSelectionItemPattern = filho
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .expect("SelectionItemPattern");
            pat.Select().expect("Select");
        }
    });
}

#[test]
fn prova_9_escolher_o_modo_ja_escolhido_nao_faz_nada() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.view = View::Menu;
    m.mode = Mode::Mostrar;
    m.reduced = true;
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m,
        ..Default::default()
    })
    .expect("criar cápsula");
    let vistos = cliques(&capsula);
    capsula.mostrar();
    bombear();
    let hwnd = capsula.hwnd_entrada().0 as isize;

    escolher(hwnd, "Mostrar");
    assert!(vistos.borrow().is_empty(), "{:?}", vistos.borrow());
    escolher(hwnd, "Fazer");
    assert_eq!(*vistos.borrow(), [Area::Mode(Mode::Fazer)]);
}

// ------------------------------------------------------------------ Prova 10

/// O mesmo que o provedor posta em `Invoke` no botão de confirmar.
fn postar_confirmar(capsula: &Capsula, geracao: isize) {
    const MSG_ACIONAR: u32 = WM_APP + 43;
    const CONFIRMAR: usize = 5;
    // SAFETY: mensagem privada para a janela criada pelo teste.
    unsafe {
        PostMessageW(
            Some(capsula.hwnd_entrada()),
            MSG_ACIONAR,
            WPARAM(CONFIRMAR),
            LPARAM(geracao),
        )
        .expect("PostMessageW");
    }
}

#[test]
fn prova_10_confirmacao_atrasada_nao_vale_para_a_pergunta_seguinte() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.reduced = true;
    m.confirm("Enviar a mensagem?", "", "Continuar", Icon::Email);
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..Default::default()
    })
    .expect("criar cápsula");
    let vistos = cliques(&capsula);
    capsula.mostrar();
    bombear();
    let hwnd_e = capsula.hwnd_entrada().0 as isize;
    let hwnd_d = capsula.hwnd_desenho().0 as isize;
    rodar_em_thread_uia(move |uia| {
        ler_arvore_capsula(&uia, hwnd_e, hwnd_d);
    });

    postar_confirmar(&capsula, 1);
    bombear();
    assert_eq!(*vistos.borrow(), [Area::Confirm], "a da própria tela vale");

    // A mensagem já está na fila quando a pergunta muda.
    postar_confirmar(&capsula, 1);
    m.confirm("Apagar a pasta?", "", "Continuar", Icon::Lixeira);
    capsula.atualizar(&m);
    bombear();
    assert_eq!(vistos.borrow().len(), 1, "a da pergunta anterior não vale");

    postar_confirmar(&capsula, 2);
    bombear();
    assert_eq!(vistos.borrow().len(), 2, "a da pergunta nova vale");
}

// ------------------------------------------------------------------ Prova 11

#[test]
fn prova_11_quem_so_le_ve_a_tela_nova_com_a_raiz_antiga() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.view = View::Parado;
    m.reduced = true;
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..Default::default()
    })
    .expect("criar cápsula");
    capsula.mostrar();
    bombear();
    let hwnd = capsula.hwnd_entrada().0 as isize;

    let (tx_leu, rx_leu) = mpsc::channel();
    let (tx_mudou, rx_mudou) = mpsc::channel::<()>();
    let leitor = thread::spawn(move || {
        let uia = criar_uia();
        // SAFETY: só lê a janela criada pelo teste e não assina nenhum evento.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd as *mut c_void))
                .expect("ElementFromHandle");
            let nomes = || {
                filhos_da(&raiz, &uia)
                    .iter()
                    .map(|e| bstr_texto(&e.CurrentName().unwrap_or_default()))
                    .collect::<Vec<_>>()
            };
            tx_leu.send(nomes()).expect("enviar");
            rx_mudou.recv().expect("mudou");
            tx_leu.send(nomes()).expect("enviar");
        }
    });
    let esperar = || {
        let limite = Instant::now() + Duration::from_secs(5);
        loop {
            bombear();
            if let Ok(nomes) = rx_leu.try_recv() {
                return nomes;
            }
            assert!(Instant::now() < limite, "o cliente não respondeu");
            thread::sleep(Duration::from_millis(2));
        }
    };

    assert!(!esperar().contains(&"Sair".to_owned()));
    m.view = View::Menu;
    capsula.atualizar(&m);
    tx_mudou.send(()).expect("avisar");
    let depois = esperar();
    assert!(depois.contains(&"Sair".to_owned()), "{depois:?}");
    leitor.join().expect("cliente");
}

// ------------------------------------------------------------------ Prova 12

#[test]
fn prova_12_caixas_em_outras_escalas() {
    let _g = exclusivo();
    let medidor = MedidorDirectWrite::criar().expect("medidor");
    for dpi in [120, 144, 192] {
        let escala = dpi as f32 / 96.0;
        let mut m = Machine::default();
        m.connected = true;
        m.view = View::Menu;
        m.reduced = true;
        let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
            dpi_forcado: Some(dpi),
            foco_no_clique_campo: false,
            maquina: m.clone(),
            ..Default::default()
        })
        .expect("criar cápsula");
        capsula.mostrar();
        bombear();
        let entrada = capsula.geometria().entrada;
        let hwnd_e = capsula.hwnd_entrada().0 as isize;
        let hwnd_d = capsula.hwnd_desenho().0 as isize;
        let (_, _, lidos, _, _) =
            rodar_em_thread_uia(move |uia| ler_arvore_capsula(&uia, hwnd_e, hwnd_d));

        let disp = dispor(&m, escala, &medidor);
        let esperados = elementos(&m, &disp);
        assert_eq!(lidos.len(), esperados.len());
        for (lido, esperado) in lidos.iter().zip(&esperados) {
            let (l, t, r, b) = lido.rect;
            for (nome, px, logico) in [
                ("esquerda", l - entrada.x, esperado.caixa.x0),
                ("topo", t - entrada.y, esperado.caixa.y0),
                ("direita", r - entrada.x, esperado.caixa.x1),
                ("base", b - entrada.y, esperado.caixa.y1),
            ] {
                assert!(
                    (px as f32 - logico * escala).abs() <= 1.5,
                    "{nome} de {:?} em {dpi} dpi: {px} px, esperado {}",
                    lido.nome,
                    logico * escala
                );
            }
        }
    }
}

// ------------------------------------------------------------------ Prova 13

#[test]
fn prova_13_a_caixa_acompanha_a_animacao() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.view = View::Parado;
    m.reduced = false;
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..Default::default()
    })
    .expect("criar cápsula");
    capsula.mostrar();
    bombear();
    let hwnd = capsula.hwnd_entrada().0 as isize;

    let parar = Arc::new(AtomicBool::new(false));
    let parar_leitor = Arc::clone(&parar);
    let (tx, rx) = mpsc::channel();
    let leitor = thread::spawn(move || {
        let uia = criar_uia();
        // SAFETY: só lê a janela criada pelo teste.
        unsafe {
            let raiz = uia
                .ElementFromHandle(HWND(hwnd as *mut c_void))
                .expect("ElementFromHandle");
            while !parar_leitor.load(Ordering::SeqCst) {
                let r = raiz.CurrentBoundingRectangle().expect("rect");
                let _ = tx.send(r.bottom - r.top);
                thread::sleep(Duration::from_millis(4));
            }
        }
    });
    let mut alturas = Vec::new();
    let mut esperar = |ate: &mut dyn FnMut(&[i32]) -> bool| {
        let limite = Instant::now() + Duration::from_millis(1500);
        while !ate(&alturas) && Instant::now() < limite {
            bombear();
            alturas.extend(rx.try_iter());
            thread::sleep(Duration::from_millis(2));
        }
        alturas.clone()
    };
    let inicial = *esperar(&mut |a| !a.is_empty()).last().expect("leitura");

    m.view = View::Menu;
    capsula.atualizar(&m);
    let medidor = MedidorDirectWrite::criar().expect("medidor");
    let alvo = dispor(&m, 1.0, &medidor).altura.round() as i32;
    let alturas = esperar(&mut |a| a.iter().rev().take(5).filter(|&&h| h == alvo).count() == 5);
    parar.store(true, Ordering::SeqCst);
    while !leitor.is_finished() {
        bombear();
        thread::sleep(Duration::from_millis(2));
    }
    leitor.join().expect("cliente");

    assert!(inicial < alvo);
    assert_eq!(alturas.last(), Some(&alvo), "termina no tamanho do menu");
    assert!(
        alturas.iter().any(|&h| h > inicial && h < alvo),
        "nenhuma leitura no meio do caminho: {alturas:?}"
    );
}

#[test]
fn integracao_microfone() {
    let medidor = MedidorDirectWrite::criar().unwrap();
    let mut m = Machine::default();
    m.view = View::Entrada;
    m.connected = true;
    for audio in [true, false] {
        m.audio = audio;
        let lista = elementos(&m, &dispor(&m, 1.0, &medidor));
        let mic = lista.iter().find(|e| e.area == Area::Mic);
        assert_eq!(
            mic.map(|e| (e.nome.as_str(), e.tipo)),
            audio.then_some(("Falar", TipoElemento::Botao))
        );
    }
    m.listen();
    assert!(
        elementos(&m, &dispor(&m, 1.0, &medidor))
            .iter()
            .any(|e| e.area == Area::Send && e.nome == "Parar de gravar e enviar")
    );
}

#[test]
fn integracao_acionar_voz() {
    let _g = exclusivo();
    let mut m = Machine::default();
    m.connected = true;
    m.audio = true;
    m.reduced = true;
    m.view = View::Entrada;
    let c = Capsula::criar_com_opcoes(OpcoesCapsula {
        maquina: m.clone(),
        foco_no_clique_campo: false,
        ..Default::default()
    })
    .unwrap();
    let eventos = Rc::new(RefCell::new(Vec::new()));
    let destino = eventos.clone();
    c.ao_ponteiro(move |_, p| destino.borrow_mut().push(p));
    let hwnd = c.hwnd_entrada().0 as isize;
    let acionar = |nome: &'static str| {
        rodar_em_thread_uia(move |uia| {
            // SAFETY: apenas os filhos da janela criada pelo teste.
            unsafe {
                let raiz = uia.ElementFromHandle(HWND(hwnd as *mut c_void)).unwrap();
                let filho = filhos_da(&raiz, &uia)
                    .into_iter()
                    .find(|e| bstr_texto(&e.CurrentName().unwrap_or_default()) == nome)
                    .unwrap();
                let inv: windows::Win32::UI::Accessibility::IUIAutomationInvokePattern =
                    filho.GetCurrentPatternAs(UIA_InvokePatternId).unwrap();
                inv.Invoke().unwrap();
            }
        });
        bombear();
    };
    acionar("Falar");
    assert_eq!(
        *eventos.borrow(),
        [Ponteiro::Apertou(Area::Mic), Ponteiro::Soltou(Area::Mic)]
    );
    eventos.borrow_mut().clear();
    m.listen();
    c.atualizar(&m);
    acionar("Parar de gravar e enviar");
    assert_eq!(*eventos.borrow(), [Ponteiro::Clicou(Area::Send)]);
}
