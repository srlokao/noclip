//! A disposição das vistas com a fonte de verdade do Windows: nada sai da ilha, nada se sobrepõe.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::{
    capsula::{AgenteVisto, Area, Machine},
    contrato::{Icon, Mode, Phase, Provedor, View},
};
use noclip_ui::{
    cena::{SURFACE_H_LOGICO, SURFACE_W_LOGICO},
    leitor::elementos,
    texto::MedidorDirectWrite,
    vistas::{
        ACCENT, Alinhamento, BARRAS_OUVINDO, CaixaLogica, Disposicao, ENTRY_LINE, ERRO, Item,
        LINHA_H, Medidor, SUCCESS, TEXT, area_em, barras_ouvindo, dispor, tempo_ouvindo,
    },
};

/// Sobra para a sombra embaixo da ilha.
const SOMBRA: f32 = 40.0;

fn sobrepoem(a: CaixaLogica, b: CaixaLogica) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

fn cheia(view: View, texto: &str) -> Machine {
    let mut m = Machine::default();
    m.view = view;
    m.connected = true;
    m.audio = true;
    m.busy = view == View::Trabalhando;
    m.lines = 4;
    m.hint = "Ctrl+Shift+M".to_owned();
    m.model = "Gemini 2.5 Pro (preview de nome bem longo)".to_owned();
    m.login = Some("Entrar com Google na conta corporativa muito longa".to_owned());
    m.text = texto.to_owned();
    m.result = texto.to_owned();
    m.question = texto.to_owned();
    m.detail = format!("{texto}\nSegunda linha de detalhe.");
    m.ok_label = "Confirmar ação muito longa".to_owned();
    m.card_icon = Icon::Lixeira;
    m.card_text = texto.to_owned();
    m.agente = Some(AgenteVisto {
        texto: format!("Claude: {texto}"),
        icone: Icon::Teclado,
    });
    m
}

/// Cada vista com texto curto e longo, com e sem o ponteiro, e nas variações dela.
fn estados() -> Vec<Machine> {
    let longo = "Esta é uma mensagem propositalmente longa para conferir quebra de linha, reticências e limites na fonte real do Windows em 100% e 150%, sem nenhum texto passar da borda nem cobrir um botão.";
    let mut casos = Vec::new();
    for &view in View::TODOS {
        for texto in ["Feito.", longo] {
            let base = cheia(view, texto);
            let mut variar = |mudar: fn(&mut Machine)| {
                for hover in [None, Some(Area::Bar)] {
                    let mut m = base.clone();
                    mudar(&mut m);
                    m.hover = hover;
                    casos.push(m);
                }
            };
            variar(|_| {});
            variar(|m| m.connected = false);
            variar(|m| m.lines = 1);
            variar(|m| m.audio = false);
            variar(|m| m.phase = Phase::Pausado);
            variar(|m| m.retry = true);
            variar(|m| m.erase_armed = true);
            variar(|m| m.primeira_vez = true);
        }
    }
    casos
}

/// Onde cada texto começa e termina, contando a frase do andamento e os do satélite.
fn textos(d: &Disposicao, scale: f32, medidor: &dyn Medidor) -> Vec<(String, f32, f32, f32)> {
    let largura =
        |texto: &str, px: f32, semibold| medidor.largura(texto, px * scale, semibold) / scale;
    let satelite = d.satelite.iter().flat_map(|s| &s.itens);
    let mut achados: Vec<_> = d
        .itens
        .iter()
        .chain(satelite)
        .filter_map(|item| match item {
            Item::Texto {
                x,
                cy,
                texto,
                px,
                semibold,
                alinhamento,
                ..
            } => {
                let w = largura(texto, *px, *semibold);
                let x0 = match alinhamento {
                    Alinhamento::Esquerda => *x,
                    Alinhamento::Centro => x - w / 2.0,
                    Alinhamento::Direita => x - w,
                };
                Some((texto.clone(), x0, x0 + w, *cy))
            }
            _ => None,
        })
        .collect();
    if let Some(a) = &d.andamento {
        achados.push((
            a.texto.clone(),
            a.x,
            a.x + largura(&a.texto, a.px, false),
            a.cy,
        ));
    }
    achados
}

#[test]
fn tudo_cabe_na_ilha_e_nada_se_sobrepoe() {
    let medidor = MedidorDirectWrite::criar().expect("falha ao iniciar DirectWrite");
    let ate_o_fim = SURFACE_W_LOGICO as f32 / 2.0;
    for scale in [1.0f32, 1.25, 1.5, 2.0] {
        for m in estados() {
            let d = dispor(&m, scale, &medidor);
            let onde = format!("vista {:?} (scale={scale}, hover={:?})", m.view, m.hover);
            assert!(
                d.largura <= 500.0 && d.largura % 2.0 == 0.0,
                "{onde}: {}",
                d.largura
            );
            assert!(
                d.altura <= SURFACE_H_LOGICO as f32 - SOMBRA,
                "{onde}: altura {}",
                d.altura
            );
            let satelite = d.satelite.as_ref().map(|s| (s.x, s.x + s.largura));
            if let Some((x0, x1)) = satelite {
                assert!(x0 > d.largura, "{onde}: o satélite encosta na ilha");
                assert!(
                    x1 - d.largura / 2.0 <= ate_o_fim,
                    "{onde}: satélite até {x1}"
                );
            }

            for (i, &(a1, c1)) in d.areas.iter().enumerate() {
                let limite = if c1.x0 > d.largura {
                    satelite.unwrap().1
                } else {
                    d.largura
                };
                assert!(
                    c1.x0 >= 0.0 && c1.x1 <= limite && c1.y0 >= 0.0 && c1.y1 <= d.altura,
                    "{onde}: {a1:?} saiu da ilha: {c1:?}"
                );
                for &(a2, c2) in &d.areas[i + 1..] {
                    assert!(!sobrepoem(c1, c2), "{onde}: {a1:?} e {a2:?} se sobrepõem");
                }
            }

            let textos = textos(&d, scale, &medidor);
            for (i, (texto, x0, x1, cy)) in textos.iter().enumerate() {
                let limite = match satelite {
                    Some((x, fim)) if *x0 >= x => fim,
                    _ => d.largura,
                };
                assert!(
                    *x0 >= 8.0 && *x1 <= limite - 8.0 && *cy >= 8.0 && *cy <= d.altura - 8.0,
                    "{onde}: {texto:?} saiu da ilha: [{x0}..{x1}] cy={cy}"
                );
                for (outro, y0, y1, outro_cy) in &textos[i + 1..] {
                    assert!(
                        (cy - outro_cy).abs() >= 12.0 || x1 <= y0 || y1 <= x0,
                        "{onde}: {texto:?} por cima de {outro:?}"
                    );
                }
                // O que se clica por um ícone não tem letra embaixo.
                for (area, c) in &d.areas {
                    let de_icone = matches!(
                        area,
                        Area::Send
                            | Area::Mic
                            | Area::More
                            | Area::Close
                            | Area::Stop
                            | Area::Pause
                            | Area::StopAgent
                            | Area::Voltar
                    );
                    assert!(
                        !de_icone || *x1 <= c.x0 || *x0 >= c.x1 || *cy < c.y0 || *cy > c.y1,
                        "{onde}: {texto:?} [{x0}..{x1}] embaixo de {area:?} {c:?}"
                    );
                }
            }
            // O texto do botão cabe no botão.
            for item in &d.itens {
                if let Item::Texto {
                    x,
                    cy,
                    texto,
                    alinhamento: Alinhamento::Centro,
                    ..
                } = item
                {
                    let (_, x0, x1, _) = textos.iter().find(|t| t.0 == *texto).unwrap();
                    let botao = d.itens.iter().rev().find_map(|i| match i {
                        Item::Pilula { caixa, .. } if caixa.contem(*x, *cy) => Some(caixa),
                        _ => None,
                    });
                    let botao = botao.unwrap();
                    assert!(*x0 >= botao.x0 && *x1 <= botao.x1, "{onde}: {texto:?}");
                }
            }
        }
    }
}

fn liga(m: &Machine, d: &Disposicao, area: Area) -> Option<bool> {
    let es = elementos(m, d);
    es.iter().find(|e| e.area == area).unwrap().ligado
}

#[test]
fn menu_e_paginas_dele() {
    let medidor = MedidorDirectWrite::criar().unwrap();
    let mut m = Machine::default();
    m.connected = true;
    m.ia = Provedor::Claude;
    m.model = "Claude Sonnet".to_owned();
    for ligado in [false, true] {
        m.view = View::Menu;
        m.startup = ligado;
        let d = dispor(&m, 1.0, &medidor);
        assert_eq!(liga(&m, &d, Area::Startup), Some(ligado));
        let (_, linha) = *d.areas.iter().find(|(a, _)| *a == Area::Startup).unwrap();
        let chave = d.itens.iter().find_map(|i| match i {
            Item::Pilula { caixa, cor, .. }
                if caixa.x0 > linha.x1 - 60.0 && linha.contem(caixa.x0, caixa.y0) =>
            {
                Some(*cor == ACCENT)
            }
            _ => None,
        });
        assert_eq!(chave, Some(ligado));
        assert!(
            d.itens
                .iter()
                .any(|i| matches!(i, Item::Texto { texto, .. } if texto == "Claude Sonnet"))
        );

        m.view = View::Dados;
        m.erase_armed = ligado;
        let d = dispor(&m, 1.0, &medidor);
        let rotulo = if ligado {
            "Clique de novo para apagar tudo"
        } else {
            "Apagar meus dados"
        };
        let es = elementos(&m, &d);
        let apagar = es.iter().find(|e| e.area == Area::Erase).unwrap();
        assert_eq!(apagar.nome, rotulo);
        assert!(d.itens.iter().any(
            |i| matches!(i, Item::Texto { texto, cor, .. } if texto == rotulo && *cor == ERRO)
        ));
        // Só quem está conectado tem de onde sair.
        assert!(d.areas.iter().any(|(a, _)| *a == Area::Disconnect));
        m.connected = false;
        let d = dispor(&m, 1.0, &medidor);
        assert!(d.areas.iter().all(|(a, _)| *a != Area::Disconnect));
        m.connected = true;
    }
    for &modo in Mode::TODOS {
        m.view = View::Menu;
        m.mode = modo;
        let d = dispor(&m, 1.0, &medidor);
        for &outro in Mode::TODOS {
            assert_eq!(liga(&m, &d, Area::Mode(outro)), Some(outro == modo));
        }
    }
}

#[test]
fn escolher_a_ia_so_marca_a_que_a_pessoa_escolheu() {
    let medidor = MedidorDirectWrite::criar().unwrap();
    let mut m = Machine::default();
    m.view = View::Escolher;
    m.ia = Provedor::Codex;
    for primeira in [false, true] {
        m.primeira_vez = primeira;
        let d = dispor(&m, 1.0, &medidor);
        for &p in Provedor::TODOS {
            let marcada = liga(&m, &d, Area::Ia(p)) == Some(true);
            assert_eq!(marcada, !primeira && p == m.ia, "{p:?}");
        }
        let certos = d
            .itens
            .iter()
            .filter(|i| matches!(i, Item::Icone { cor, .. } if *cor == SUCCESS))
            .count();
        assert_eq!(certos, usize::from(!primeira));
        // Na primeira abertura não há menu para onde voltar.
        let volta = d.areas.iter().any(|(a, _)| *a == Area::Voltar);
        assert_eq!(volta, !primeira);
    }
}

#[test]
fn pausar_e_fechar_so_aparecem_com_o_ponteiro() {
    let medidor = MedidorDirectWrite::criar().unwrap();
    let mut m = Machine::default();
    m.connected = true;
    m.working("Abrindo YouTube", Some(Icon::Globo), Phase::Agindo);
    m.busy = true;
    let area = |m: &Machine, da_direita: f32| {
        let d = dispor(m, 1.0, &medidor);
        area_em(&d, d.largura, d.altura, d.largura - da_direita, 21.0)
    };
    assert_eq!(area(&m, 21.0), Some(Area::Stop));
    assert_eq!(area(&m, 53.0), Some(Area::Bar));
    m.hover = Some(Area::Bar);
    assert_eq!(area(&m, 21.0), Some(Area::Stop));
    assert_eq!(area(&m, 53.0), Some(Area::Pause));
    // Pausado, o botão de continuar fica à vista.
    m.hover = None;
    m.phase = Phase::Pausado;
    assert_eq!(area(&m, 53.0), Some(Area::Pause));

    let mut m = cheia(View::Pronto, "Feito.");
    let parada = dispor(&m, 1.0, &medidor);
    m.hover = Some(Area::Bar);
    let com_ponteiro = dispor(&m, 1.0, &medidor);
    assert!(com_ponteiro.largura > parada.largura);
    assert_eq!(parada.altura, LINHA_H);
}

#[test]
fn o_satelite_e_clicavel_enquanto_a_ilha_muda_de_largura() {
    let medidor = MedidorDirectWrite::criar().unwrap();
    let m = cheia(View::Agente, "Lendo os arquivos");
    let d = dispor(&m, 1.0, &medidor);
    let s = d.satelite.as_ref().unwrap();
    let parar = s.x + s.largura - 17.0;
    let ver = |largura: f32, x: f32| area_em(&d, largura, d.altura, x, 14.0);
    assert_eq!(ver(d.largura, parar), Some(Area::StopAgent));
    assert_eq!(ver(d.largura, s.x + 10.0), Some(Area::Bar));
    // Entre a ilha e o satélite não há nada.
    assert_eq!(ver(d.largura, (d.largura + s.x) / 2.0), None);
    // Com a ilha mais larga, o meio fica no lugar e o satélite sobra o mesmo tanto para o lado.
    assert_eq!(ver(d.largura + 20.0, parar + 10.0), Some(Area::StopAgent));
}

#[test]
fn onda_da_voz_e_cronometro() {
    let mut m = Machine::default();
    m.listen();
    m.push_level(1.0);
    m.elapsed = 65.4;
    let barras = barras_ouvindo(&m);
    assert_eq!(barras.len(), BARRAS_OUVINDO);
    assert_eq!(barras[0].cor, TEXT);
    let agora = barras.last().unwrap();
    assert_eq!((agora.altura, agora.cor), (22.0, ACCENT));
    assert!(barras.windows(2).all(|b| b[0].x < b[1].x));
    assert!(
        barras
            .iter()
            .all(|b| b.altura >= 3.0 && b.altura <= ENTRY_LINE)
    );
    let tempo = tempo_ouvindo(&m);
    assert_eq!(tempo.texto, "1:05");
    assert!(agora.x + 3.0 < tempo.x);
}
