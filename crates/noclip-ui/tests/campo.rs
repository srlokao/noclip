//! Testes do campo de texto (`Campo` isolado e integrado à `Capsula`).
//! Nenhuma mensagem de mouse, teclado, foco ou área de transferência de verdade é usada.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Mutex, MutexGuard, PoisonError},
};

use noclip_core::{
    capsula::{Area, Machine},
    contrato::{DoneKind, Icon, Phase, View},
};
use noclip_ui::{
    campo::{Campo, EventoCampo, Modificadores},
    janela::{Capsula, OpcoesCapsula, Ponteiro, RetanguloPx},
    texto::MedidorDirectWrite,
    vistas::dispor,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    Graphics::DirectWrite::{DWRITE_FACTORY_TYPE_SHARED, DWriteCreateFactory, IDWriteFactory},
    System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources},
    UI::{
        Controls::EM_REPLACESEL,
        Input::KeyboardAndMouse::{
            GetCapture, VK_BACK, VK_ESCAPE, VK_F1, VK_PROCESSKEY, VK_RETURN,
        },
        WindowsAndMessaging::{
            DispatchMessageW, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
            SendMessageW, WM_CHAR, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        },
    },
};

fn exclusivo() -> MutexGuard<'static, ()> {
    static UMA: Mutex<()> = Mutex::new(());
    UMA.lock().unwrap_or_else(PoisonError::into_inner)
}

fn bombear() {
    let mut msg = MSG::default();
    // SAFETY: entrega as mensagens pendentes desta thread às janelas criadas pelo teste.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&msg);
        }
    }
}

fn inserir_em_edit(campo: &Campo, texto: &str) {
    let utf16: Vec<u16> = texto
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: envia `EM_REPLACESEL` exclusivamente ao HWND do `EDIT` criado pelo teste.
    unsafe {
        SendMessageW(
            campo.hwnd_edit(),
            EM_REPLACESEL,
            Some(WPARAM(1)),
            Some(LPARAM(utf16.as_ptr() as isize)),
        );
    }
    bombear();
}

fn caixa_padrao() -> RetanguloPx {
    RetanguloPx {
        x: -2000,
        y: -2000,
        largura: 260,
        altura: 80,
    }
}

#[test]
fn digitar_acento_emoji_e_ida_e_volta_de_quebra_de_linha() {
    let _uma = exclusivo();
    let campo = Campo::criar(None, 96, true).expect("criar campo");
    campo.posicionar(caixa_padrao(), false);

    let texto = "ação, não, coração 😀\nsegunda linha com é, ç, ã\nterceira 🚀";
    campo.definir_texto(texto);
    assert_eq!(campo.texto(), texto);
    assert!(!campo.texto().contains("\r\n"));

    campo.limpar();
    assert_eq!(campo.texto(), "");

    inserir_em_edit(&campo, "olá 😀");
    inserir_em_edit(&campo, "\nmundo çãõ");
    assert_eq!(campo.texto(), "olá 😀\nmundo çãõ");
    assert!(!campo.texto().contains("\r\n"));
}

#[test]
fn contagem_de_linhas_rolagem_e_avisos_sem_repeticao() {
    let _uma = exclusivo();
    let campo = Campo::criar(None, 96, true).expect("criar campo");
    let eventos = Rc::new(RefCell::new(Vec::<EventoCampo>::new()));
    let ev_clone = Rc::clone(&eventos);
    campo.ao_evento(move |ev| ev_clone.borrow_mut().push(ev));

    // Caixa de 1 linha inicialmente (22 px de altura).
    let mut caixa = RetanguloPx {
        x: -2000,
        y: -2000,
        largura: 220,
        altura: 22,
    };
    campo.posicionar(caixa, false);
    assert_eq!(eventos.take(), []);

    // Digita 1ª linha: avisa uma vez (true, 1).
    inserir_em_edit(&campo, "a");
    assert_eq!(
        eventos.take(),
        [EventoCampo::Mudou {
            rascunho: true,
            linhas: 1
        }]
    );
    // Digitar na mesma linha não repete aviso igual.
    inserir_em_edit(&campo, "bc");
    assert_eq!(eventos.take(), []);
    assert_eq!(campo.primeira_linha_visivel(), 0);

    // 2ª linha.
    inserir_em_edit(&campo, "\nlinha 2");
    assert_eq!(
        eventos.take(),
        [EventoCampo::Mudou {
            rascunho: true,
            linhas: 2
        }]
    );
    caixa.altura = 44;
    campo.posicionar(caixa, false);
    assert_eq!(campo.primeira_linha_visivel(), 0);

    // 3ª linha.
    inserir_em_edit(&campo, "\nlinha 3");
    assert_eq!(
        eventos.take(),
        [EventoCampo::Mudou {
            rascunho: true,
            linhas: 3
        }]
    );
    caixa.altura = 66;
    campo.posicionar(caixa, false);
    assert_eq!(campo.primeira_linha_visivel(), 0);

    // 4ª linha.
    inserir_em_edit(&campo, "\nlinha 4");
    assert_eq!(
        eventos.take(),
        [EventoCampo::Mudou {
            rascunho: true,
            linhas: 4
        }]
    );
    caixa.altura = 88;
    campo.posicionar(caixa, false);

    // 5ª e 6ª linhas: contagem continua limitada a 4, não repete aviso e rola.
    inserir_em_edit(&campo, "\nlinha 5\nlinha 6");
    assert_eq!(eventos.take(), []);
    assert_eq!(campo.linhas(), 4);
    assert!(campo.linhas_totais() >= 6);
    assert!(campo.primeira_linha_visivel() > 0);

    // Voltando para 2 linhas, nunca fica rolado.
    campo.definir_texto("uma\nduas");
    caixa.altura = 44;
    campo.posicionar(caixa, false);
    assert_eq!(campo.linhas(), 2);
    assert_eq!(campo.primeira_linha_visivel(), 0);
}

#[test]
fn teclas_especiais_modificadores_e_ctrl_backspace() {
    let _uma = exclusivo();
    let campo = Campo::criar(None, 96, true).expect("criar campo");
    campo.posicionar(caixa_padrao(), false);
    let eventos = Rc::new(RefCell::new(Vec::<EventoCampo>::new()));
    let ev_clone = Rc::clone(&eventos);
    campo.ao_evento(move |ev| ev_clone.borrow_mut().push(ev));

    let nenhum = Modificadores::default();
    let shift = Modificadores {
        shift: true,
        ..Default::default()
    };
    let ctrl = Modificadores {
        ctrl: true,
        ..Default::default()
    };

    // Enter e Ctrl+Enter enviam.
    assert!(campo.tecla_com_modificadores(u32::from(VK_RETURN.0), nenhum));
    assert!(campo.tecla_com_modificadores(u32::from(VK_RETURN.0), ctrl));
    // VK_PROCESSKEY (IME) não envia.
    assert!(!campo.tecla_com_modificadores(u32::from(VK_PROCESSKEY.0), nenhum));
    // Esc e F1.
    assert!(campo.tecla_com_modificadores(u32::from(VK_ESCAPE.0), nenhum));
    assert!(campo.tecla_com_modificadores(u32::from(VK_F1.0), nenhum));
    assert_eq!(
        eventos.take(),
        [
            EventoCampo::Enviar,
            EventoCampo::Enviar,
            EventoCampo::Escape,
            EventoCampo::Diagnostico,
        ]
    );

    // Shift+Enter quebra linha.
    campo.definir_texto("primeira");
    let fim = campo.texto().encode_utf16().count() as u32;
    campo.definir_selecao(fim, fim);
    assert!(campo.tecla_com_modificadores(u32::from(VK_RETURN.0), shift));
    inserir_em_edit(&campo, "segunda");
    assert_eq!(campo.texto(), "primeira\nsegunda");

    // Ctrl+A seleciona tudo.
    assert!(campo.tecla_com_modificadores(u32::from(b'A'), ctrl));
    let (ini, fim_sel) = campo.selecao();
    assert_eq!(ini, 0);
    assert_eq!(
        fim_sel as usize,
        "primeira\r\nsegunda".encode_utf16().count()
    );

    // Ctrl+Backspace apaga a palavra anterior sem inserir 0x7F.
    campo.definir_texto("olá mundo bonito");
    let fim = "olá mundo bonito".encode_utf16().count() as u32;
    campo.definir_selecao(fim, fim);
    assert!(campo.tecla_com_modificadores(u32::from(VK_BACK.0), ctrl));
    // Simula o WM_CHAR 0x7F que o Windows manda depois de Ctrl+Backspace.
    // SAFETY: envia WM_CHAR 0x7F só para o HWND do `EDIT` deste teste.
    unsafe {
        SendMessageW(
            campo.hwnd_edit(),
            WM_CHAR,
            Some(WPARAM(0x7F)),
            Some(LPARAM(0)),
        );
    }
    assert_eq!(campo.texto(), "olá mundo ");
    assert!(!campo.texto().contains('\x7F'));
}

#[test]
fn limpar_de_dentro_do_aviso_enviar() {
    let _uma = exclusivo();
    let campo = Rc::new(Campo::criar(None, 96, true).expect("criar campo"));
    campo.posicionar(caixa_padrao(), false);
    campo.definir_texto("enviar isto");

    let eventos = Rc::new(RefCell::new(Vec::<EventoCampo>::new()));
    let ev_clone = Rc::clone(&eventos);
    let campo_cb = Rc::clone(&campo);
    campo.ao_evento(move |ev| {
        ev_clone.borrow_mut().push(ev);
        if ev == EventoCampo::Enviar {
            campo_cb.limpar();
        }
    });

    assert!(campo.tecla_com_modificadores(u32::from(VK_RETURN.0), Modificadores::default()));
    assert_eq!(campo.texto(), "");
    assert_eq!(
        eventos.take(),
        [
            EventoCampo::Enviar,
            EventoCampo::Mudou {
                rascunho: false,
                linhas: 1
            },
        ]
    );
}

#[test]
fn texto_longo_acima_de_30_mil_caracteres() {
    let _uma = exclusivo();
    let campo = Campo::criar(None, 96, true).expect("criar campo");
    campo.posicionar(caixa_padrao(), false);

    let grande = "a".repeat(50_000);
    campo.definir_texto(&grande);
    assert_eq!(campo.texto().len(), 50_000);
}

#[test]
fn mudanca_de_escala_mantem_texto_e_selecao() {
    let _uma = exclusivo();
    let campo = Campo::criar(None, 96, true).expect("criar campo");
    campo.posicionar(caixa_padrao(), false);
    campo.definir_texto("texto com acento çãõ");
    campo.definir_selecao(4, 9);

    campo.atualizar_escala(144);
    assert_eq!(campo.texto(), "texto com acento çãõ");
    assert_eq!(campo.selecao(), (4, 9));
}

#[test]
fn duzentas_aberturas_sem_vazar_gdi_nem_user() {
    let _uma = exclusivo();
    let medir = || -> (i64, i64) {
        // SAFETY: consulta contagem de objetos GDI e USER do próprio processo.
        unsafe {
            let proc = GetCurrentProcess();
            (
                i64::from(GetGuiResources(proc, GR_GDIOBJECTS)),
                i64::from(GetGuiResources(proc, GR_USEROBJECTS)),
            )
        }
    };

    // Aquecimento.
    for _ in 0..10 {
        let c = Campo::criar(None, 96, true).expect("criar campo");
        c.posicionar(caixa_padrao(), false);
        c.definir_texto("teste");
        drop(c);
        bombear();
    }
    let (gdi0, user0) = medir();

    for _ in 0..200 {
        let c = Campo::criar(None, 96, true).expect("criar campo");
        c.posicionar(caixa_padrao(), false);
        c.definir_texto("teste");
        c.atualizar_escala(144);
        drop(c);
        bombear();
    }
    let (gdi1, user1) = medir();
    assert!(gdi1 - gdi0 <= 2, "vazamento GDI: {gdi0} -> {gdi1}");
    assert!(user1 - user0 <= 2, "vazamento USER: {user0} -> {user1}");
}

fn parada() -> Machine {
    let mut m = OpcoesCapsula::default().maquina;
    m.reduced = true;
    m.audio = true;
    m
}

#[allow(clippy::expect_used)] // Só o teste chama.
fn medidor_dwrite() -> MedidorDirectWrite {
    // SAFETY: cria a fábrica compartilhada de DirectWrite para medir texto como a cena faz.
    let dwrite: IDWriteFactory =
        unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.expect("DWriteCreateFactory");
    MedidorDirectWrite::new(dwrite)
}

#[allow(clippy::expect_used)] // Só o teste chama.
fn postar_entrada(capsula: &Capsula, msg: u32, x: i32, y: i32) {
    let lparam = LPARAM(((y & 0xFFFF) << 16 | (x & 0xFFFF)) as isize);
    // SAFETY: posta mensagem só para a janela de entrada criada por este teste.
    unsafe { PostMessageW(Some(capsula.hwnd_entrada()), msg, WPARAM(0), lparam) }
        .expect("PostMessageW");
    bombear();
}

#[test]
fn caixa_igual_a_area_entry_a_96_e_144_dpi() {
    let _uma = exclusivo();
    let medidor = medidor_dwrite();

    for dpi in [96u32, 144u32] {
        let scale = dpi as f32 / 96.0;
        let mut m = parada();
        m.open_entry();
        let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
            dpi_forcado: Some(dpi),
            posicao_inicial: Some((700, 300)),
            foco_no_clique_campo: false,
            maquina: m.clone(),
            ..OpcoesCapsula::default()
        })
        .expect("cápsula");
        capsula.mostrar();

        for (nome, preparar) in [
            (
                "entrada_1",
                Box::new(|m: &mut Machine| {
                    m.open_entry();
                    m.lines = 1;
                }) as Box<dyn Fn(&mut Machine)>,
            ),
            (
                "entrada_3",
                Box::new(|m: &mut Machine| {
                    m.open_entry();
                    m.lines = 3;
                }),
            ),
            (
                "pergunta",
                Box::new(|m: &mut Machine| {
                    m.finish(DoneKind::Ask, "Qual arquivo devo enviar?");
                    m.lines = 1;
                }),
            ),
        ] {
            preparar(&mut m);
            capsula.atualizar(&m);
            let disp = dispor(&m, scale, &medidor);
            let (_, area) = disp
                .areas
                .iter()
                .find(|(a, _)| *a == Area::Entry)
                .expect("Area::Entry presente");
            let e = capsula.geometria().entrada;
            let x0 = (area.x0 * scale).round() as i32;
            let y0 = (area.y0 * scale).round() as i32;
            let x1 = (area.x1 * scale).round() as i32;
            let y1 = (area.y1 * scale).round() as i32;
            let esperado = RetanguloPx {
                x: e.x + x0,
                y: e.y + y0,
                largura: x1 - x0,
                altura: y1 - y0,
            };
            assert_eq!(
                capsula.campo().caixa(),
                Some(esperado),
                "caixa diferente em {nome} a {dpi} dpi"
            );
        }
    }
}

#[test]
fn visivel_so_onde_se_escreve_e_quando_conectado() {
    let _uma = exclusivo();
    let mut m = parada();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        posicao_inicial: Some((700, 300)),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("cápsula");
    capsula.mostrar();

    let checar = |capsula: &Capsula, esperado: bool, rotulo: &str| {
        assert_eq!(capsula.campo().esta_visivel(), esperado, "{rotulo}");
        // SAFETY: consulta visibilidade do HWND do campo criado pelo teste.
        let vis_win32 = unsafe { IsWindowVisible(capsula.hwnd_campo()).as_bool() };
        assert_eq!(vis_win32, esperado, "IsWindowVisible em {rotulo}");
    };

    m.connected = false;
    m.idle();
    capsula.atualizar(&m);
    checar(&capsula, false, "desconectado");

    m.connected = true;
    m.idle();
    capsula.atualizar(&m);
    checar(&capsula, false, "parado");

    m.open_entry();
    capsula.atualizar(&m);
    checar(&capsula, true, "entrada");

    m.show(View::Menu);
    capsula.atualizar(&m);
    checar(&capsula, false, "menu");

    m.working("Abrindo", Some(Icon::Globo), Phase::Agindo);
    capsula.atualizar(&m);
    checar(&capsula, false, "trabalhando");

    m.listen();
    capsula.atualizar(&m);
    checar(&capsula, false, "ouvindo");

    m.confirm("Confirmar?", "", "Sim", Icon::Enviar);
    capsula.atualizar(&m);
    checar(&capsula, false, "confirmar");

    m.handoff("Sua vez.");
    capsula.atualizar(&m);
    checar(&capsula, false, "assumir");

    m.finish(DoneKind::Done, "Pronto.");
    capsula.atualizar(&m);
    checar(&capsula, false, "pronto");

    m.finish(DoneKind::Error, "Erro.");
    capsula.atualizar(&m);
    checar(&capsula, false, "erro");

    m.finish(DoneKind::Ask, "Qual?");
    capsula.atualizar(&m);
    checar(&capsula, true, "pergunta");

    // Desconectado em vista de entrada também mantém o campo oculto.
    m.connected = false;
    m.open_entry();
    capsula.atualizar(&m);
    checar(&capsula, false, "entrada desconectada");
}

#[test]
fn clique_em_area_entry_nao_gera_ponteiro_nem_arrasta() {
    let _uma = exclusivo();
    let mut m = parada();
    m.open_entry();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        posicao_inicial: Some((700, 300)),
        foco_no_clique_campo: false,
        maquina: m,
        ..OpcoesCapsula::default()
    })
    .expect("cápsula");
    capsula.mostrar();
    capsula.definir_texto_do_campo("texto de teste");

    let eventos = Rc::new(RefCell::new(Vec::<Ponteiro>::new()));
    let ev_clone = Rc::clone(&eventos);
    capsula.ao_ponteiro(move |_, p| {
        ev_clone.borrow_mut().push(p);
    });

    let caixa = capsula.caixa_campo().expect("caixa do campo");
    let entrada = capsula.geometria().entrada;
    let rel_x = caixa.x - entrada.x + 12;
    let rel_y = caixa.y - entrada.y + 8;

    // Como no mouse de verdade: o aperto atravessa o fundo, e o `EDIT` captura o resto.
    let edit = capsula.campo().hwnd_edit();
    let no_edit = |msg, x: i32| {
        // SAFETY: posta mensagem só para o `EDIT` criado por este teste.
        unsafe { PostMessageW(Some(edit), msg, WPARAM(1), LPARAM((8 << 16 | x) as isize)) }
            .expect("PostMessageW");
        bombear();
    };
    postar_entrada(&capsula, WM_LBUTTONDOWN, rel_x, rel_y);
    // SAFETY: consulta a captura desta thread.
    assert_eq!(unsafe { GetCapture() }, edit);
    no_edit(WM_MOUSEMOVE, 60);
    no_edit(WM_LBUTTONUP, 60);
    let (inicio, fim) = capsula.campo().selecao();
    assert!(fim > inicio, "arrastar não selecionou");

    // Duplo clique no fundo seleciona a palavra.
    postar_entrada(&capsula, WM_LBUTTONDBLCLK, rel_x, rel_y);
    no_edit(WM_LBUTTONUP, 12);
    assert_eq!(capsula.campo().selecao(), (0, 6));

    assert_eq!(eventos.take(), []);
    assert_eq!(capsula.geometria().entrada, entrada);

    // Soltou no `EDIT`: a cápsula volta a acompanhar o ponteiro nos botões.
    postar_entrada(&capsula, WM_MOUSEMOVE, entrada.largura - 26, 26);
    assert_eq!(eventos.borrow()[0], Ponteiro::Sobre(Some(Area::Send)));
}

#[test]
fn ao_campo_na_capsula_limpar_e_atualizar_de_dentro_do_aviso() {
    let _uma = exclusivo();
    let mut m = parada();
    m.open_entry();
    let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: Some(96),
        posicao_inicial: Some((700, 300)),
        foco_no_clique_campo: false,
        maquina: m.clone(),
        ..OpcoesCapsula::default()
    })
    .expect("cápsula");
    capsula.mostrar();
    capsula.definir_texto_do_campo("abrir notas");

    let vistos = Rc::new(RefCell::new(Vec::<EventoCampo>::new()));
    let vistos_cb = Rc::clone(&vistos);
    let maquina = Rc::new(RefCell::new(m));
    let m_cb = Rc::clone(&maquina);
    capsula.ao_campo(move |estado, ev| {
        vistos_cb.borrow_mut().push(ev);
        if ev == EventoCampo::Enviar {
            let txt = estado.texto_do_campo();
            estado.limpar_campo();
            let copia = {
                let mut m = m_cb.borrow_mut();
                m.working(txt, Some(Icon::Buscar), Phase::Pensando);
                m.clone()
            };
            estado.atualizar(&copia);
        }
    });

    assert!(
        capsula
            .campo()
            .tecla_com_modificadores(u32::from(VK_RETURN.0), Modificadores::default())
    );
    assert_eq!(capsula.texto_do_campo(), "");
    assert!(!capsula.campo().esta_visivel());
    assert_eq!(
        vistos.take(),
        [
            EventoCampo::Enviar,
            EventoCampo::Mudou {
                rascunho: false,
                linhas: 1
            },
        ]
    );
}
