//! A cena da cápsula: uma ilha preta colada no topo da tela, desenhada a partir da `Machine`.
//!
//! O desenho só é refeito quando muda. O movimento inteiro fica no compositor.

use std::time::{Duration, Instant};

use noclip_core::{
    capsula::{Area, Machine, is_entry_view},
    contrato::View,
};
use windows::{
    Foundation::Numerics::{Matrix3x2, Vector2, Vector3},
    UI::{
        Color,
        Composition::{
            CompositionColorBrush, CompositionEllipseGeometry, CompositionLineGeometry,
            CompositionMaskBrush, CompositionObject, CompositionPropertySet,
            CompositionRoundedRectangleGeometry, CompositionSpriteShape, CompositionStrokeCap,
            CompositionSurfaceBrush, Compositor, ContainerVisual, ShapeVisual, SpriteVisual,
            Visual,
        },
    },
    Win32::Graphics::{
        Direct2D::{
            CLSID_D2D1GaussianBlur, Common::D2D_RECT_F, Common::D2D1_COLOR_F,
            Common::D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
            D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION, D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1DeviceContext,
            ID2D1Effect,
        },
        DirectWrite::DWRITE_LINE_METRICS,
    },
    core::{Error, HSTRING, Interface, h},
};

use crate::{
    animacao::{
        MOLA_LARGURA_DAMPING, MOLA_TAMANHO_RESPONSE, animar_curva, animar_escala, animar_fluxo_x,
        animar_glitch, animar_mola_offset, animar_mola_tamanho, animar_offset_y, animar_opacidade,
        animar_para, animar_rotacao_continua, ease_in_out, shake,
    },
    formas::{ORELHA, SOMBRA_BAIXO, SOMBRA_LADO, gerar_orelha, gerar_sombra, raio_forma},
    icones::{CONTORNO_LADO, OK, Traco, desenhar_simbolo, desenhar_traco},
    motor::{CamadaSuperficie, MotorGrafico, fixar_no_canto},
    texto::{MedidorDirectWrite, criar_formato_texto, criar_layout_texto},
    vistas::{
        ACCENT, Alinhamento, Andamento, Anel, Certo, Cor, Disposicao, FUNDO, Item, LINHA_H, ROW,
        SATELITE_H, SUCCESS, Simbolo, TEXT, TRACK, area_em, barras_ouvindo, dispor, tempo_ouvindo,
    },
};

/// Dimensões lógicas da superfície fixa da janela de desenho: cabem a maior ilha, o satélite do
/// agente e a sombra dos dois.
pub const SURFACE_W_LOGICO: i32 = 776;
pub const SURFACE_H_LOGICO: i32 = 440;
/// A ilha sai do topo da tela.
pub const TOP_LOGICO: i32 = 0;

/// O maior conteúdo de uma vista.
const CONTEUDO_W: f32 = 504.0;
const OUVINDO_W: f32 = 262.0;
/// Quanto a cópia desfocada é menor: ela não tem detalhe para perder.
const REDUCAO: f32 = 2.0;
const DESFOQUE: f32 = 7.0;
/// Encosto entre a orelha e a ilha, para não aparecer risco quando a borda cai no meio do pixel.
const ENCOSTO: f32 = 0.5;

const SAI_S: f64 = 0.16;
const ENTRA_S: f64 = 0.24;
const ENTRA_ATRASO_S: f64 = 0.10;
const NITIDEZ_S: f64 = 0.32;
const NITIDEZ_ATRASO: f64 = 0.06 / NITIDEZ_S;
const ESCALA_INICIAL: f32 = 0.94;
const ESCALA_ATRASO_S: f64 = 0.04;
const TROCA_S: f64 = 0.32;
const TROCA_SUBIDA: f32 = 6.0;
const SOMBRA_S: f64 = 0.28;
const SATELITE_S: f64 = 0.20;
const CERTO_S: f64 = 0.46;
const TREMOR_S: f64 = 0.45;
const VOLTA_ANEL_S: f64 = 0.95;
const BRILHO_S: f64 = 2.6;
/// Depois disso a ilha já parou no tamanho da vista.
const ASSENTA: Duration = Duration::from_millis(700);
const SOLTA_S: f64 = 0.25;

/// A luz que passa pelo texto: comprimento da tira, em larguras do texto, e onde ela fica.
const BRILHO_W: u32 = 1024;
const BRILHO_LARGURAS: f32 = 4.2;
const BRILHO_CENTRO: f32 = 2.6;
const BRILHO_MEIA: f32 = 0.36;
const BRILHO_COR: [u8; 3] = [141, 141, 150];
/// Folga dos dois lados do texto na superfície dele, em pixels.
const FOLGA: f32 = 2.0;

/// Deslocamento da cópia magenta do símbolo, na grade da marca.
const SIMBOLO_DESVIO: f32 = 86.0;
const CERTO_ESPESSURA: f32 = 2.6;
const GRADE: f32 = 24.0;

fn cor_d2d([r, g, b, a]: Cor) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    }
}

fn cor_ui([r, g, b, a]: Cor) -> Color {
    Color {
        A: a,
        R: r,
        G: g,
        B: b,
    }
}

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { x, y, z: 0.0 }
}

fn sprite(compositor: &Compositor, pai: &ContainerVisual) -> Result<SpriteVisual, Error> {
    let v = compositor.CreateSpriteVisual()?;
    pai.Children()?.InsertAtTop(&v)?;
    Ok(v)
}

fn caixa_de(compositor: &Compositor, pai: &ContainerVisual) -> Result<ContainerVisual, Error> {
    let v = compositor.CreateContainerVisual()?;
    pai.Children()?.InsertAtTop(&v)?;
    Ok(v)
}

fn forma_de(compositor: &Compositor, pai: &ContainerVisual) -> Result<ShapeVisual, Error> {
    let v = compositor.CreateShapeVisual()?;
    v.SetIsVisible(false)?;
    pai.Children()?.InsertAtTop(&v)?;
    Ok(v)
}

/// Liga `prop` de `alvo` a uma conta com outros objetos, refeita pelo compositor a cada quadro.
fn ligar(
    compositor: &Compositor,
    alvo: &impl Interface,
    prop: &HSTRING,
    conta: &str,
    objetos: &[(&HSTRING, &CompositionObject)],
    valores: &[(&HSTRING, f32)],
) -> Result<(), Error> {
    let anim = compositor.CreateExpressionAnimationWithExpression(&HSTRING::from(conta))?;
    for &(nome, objeto) in objetos {
        anim.SetReferenceParameter(nome, objeto)?;
    }
    for &(nome, valor) in valores {
        anim.SetScalarParameter(nome, valor)?;
    }
    alvo.cast::<CompositionObject>()?
        .StartAnimation(prop, &anim)
}

/// Troca o valor de `nome`, mesmo que ele esteja no meio de uma animação.
fn fixar(props: &CompositionPropertySet, nome: &HSTRING, valor: f32) -> Result<(), Error> {
    props.StopAnimation(nome)?;
    props.InsertScalar(nome, valor)
}

/// Desenha com Direct2D na escala da tela.
struct Pintor {
    compositor: Compositor,
    gfx: MotorGrafico,
    s: f32,
    rascunho: ID2D1Bitmap1,
    desfoque: ID2D1Effect,
    brilho: CamadaSuperficie,
}

impl Pintor {
    fn criar(compositor: &Compositor, s: f32) -> Result<Self, Error> {
        let gfx = MotorGrafico::criar(compositor)?;
        let metade = |v: f32| (v * s / REDUCAO).ceil().max(1.0) as u32;
        let rascunho =
            gfx.criar_bitmap_alvo(metade(CONTEUDO_W), metade(SURFACE_H_LOGICO as f32))?;
        // SAFETY: cria o efeito embutido de desfoque e ajusta um `f32` nele.
        let desfoque = unsafe {
            let efeito = gfx.d2d_ctx.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            efeito.SetValue(
                D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &(DESFOQUE * s / REDUCAO).to_le_bytes(),
            )?;
            efeito.SetInput(0, &rascunho, true);
            efeito
        };
        let brilho = CamadaSuperficie::criar(compositor, &gfx, BRILHO_W, 4, false)?;
        gfx.enviar_bgra(&brilho, BRILHO_W, 4, &gerar_brilho())?;
        Ok(Self {
            compositor: compositor.clone(),
            gfx,
            s,
            rascunho,
            desfoque,
            brilho,
        })
    }

    /// Medida lógica em pixels inteiros.
    fn px(&self, v: f32) -> f32 {
        (v * self.s).round()
    }

    fn superficie(&self) -> Result<CamadaSuperficie, Error> {
        CamadaSuperficie::criar(&self.compositor, &self.gfx, 1, 1, false)
    }

    /// Só cresce: refazer a superfície a cada vista custaria mais que a sobra.
    fn abrir(&self, camada: &mut CamadaSuperficie, w: u32, h: u32) -> Result<(), Error> {
        let (w, h) = (camada.largura.max(w), camada.altura.max(h));
        camada.garantir_tamanho(&self.gfx, w, h)
    }

    /// Centraliza pela altura das maiúsculas em `cy`. `x` e `cy` são lógicos, e `ox`, em pixels.
    #[allow(clippy::too_many_arguments)]
    fn texto(
        &self,
        dc: &ID2D1DeviceContext,
        texto: &str,
        (x, cy, px): (f32, f32, f32),
        semibold: bool,
        cor: Cor,
        alinhamento: Alinhamento,
        ox: f32,
    ) -> Result<(), Error> {
        let s = self.s;
        let dpx = px * s;
        let fmt = criar_formato_texto(&self.gfx.dwrite, dpx, semibold)?;
        let (layout, met) = criar_layout_texto(&self.gfx.dwrite, &fmt, texto, 10_000.0, dpx * 2.0)?;
        let largura = met.widthIncludingTrailingWhitespace;
        let esquerda = x * s
            - match alinhamento {
                Alinhamento::Esquerda => 0.0,
                Alinhamento::Centro => largura * 0.5,
                Alinhamento::Direita => largura,
            };
        let mut linha = [DWRITE_LINE_METRICS::default()];
        let mut linhas = 0u32;
        // SAFETY: o layout tem uma linha só (sem quebra) e o slice tem espaço para ela.
        unsafe { layout.GetLineMetrics(Some(&mut linha), &mut linhas) }?;
        // Maiúsculas da Segoe UI: 0,7 do corpo.
        let base = (cy * s + (dpx * 0.7).round() * 0.5).round();
        // SAFETY: desenho dentro do `BeginDraw` ativo.
        unsafe {
            let brush = dc.CreateSolidColorBrush(&cor_d2d(cor), None)?;
            dc.DrawTextLayout(
                v2(esquerda.round() - ox, base - linha[0].baseline),
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
        Ok(())
    }

    fn traco(
        &self,
        dc: &ID2D1DeviceContext,
        traco: Traco,
        (cx, cy): (f32, f32),
        tamanho: f32,
        cor: Cor,
    ) -> Result<(), Error> {
        desenhar_traco(
            dc,
            &self.gfx.d2d_factory,
            traco,
            (cx, cy),
            tamanho,
            cor_d2d(cor),
        )
    }

    /// Desenha os itens de `dispor`, com `ox` pixels a menos em `x`.
    fn itens(&self, dc: &ID2D1DeviceContext, itens: &[Item], ox: f32) -> Result<(), Error> {
        let s = self.s;
        let d = |v: f32| self.px(v);
        // SAFETY: tudo abaixo roda dentro do `BeginDraw` ativo de `dc`.
        let pincel = |cor: Cor| unsafe { dc.CreateSolidColorBrush(&cor_d2d(cor), None) };
        for item in itens {
            match item {
                Item::Texto {
                    x,
                    cy,
                    texto,
                    px,
                    semibold,
                    cor,
                    alinhamento,
                } => self.texto(dc, texto, (*x, *cy, *px), *semibold, *cor, *alinhamento, ox)?,
                Item::Icone {
                    cx,
                    cy,
                    traco,
                    tamanho,
                    cor,
                } => {
                    let lado = d(*tamanho);
                    // Lado ímpar tem o meio em meio pixel.
                    let meio = |v: f32| (v * s - lado * 0.5).round() + lado * 0.5;
                    self.traco(dc, *traco, (meio(*cx) - ox, meio(*cy)), lado, *cor)?;
                }
                Item::Pilula { caixa, raio, cor } => {
                    let brush = pincel(*cor)?;
                    let rect = D2D_RECT_F {
                        left: d(caixa.x0) - ox,
                        top: d(caixa.y0),
                        right: d(caixa.x1) - ox,
                        bottom: d(caixa.y1),
                    };
                    let r = d(*raio)
                        .min((rect.right - rect.left) * 0.5)
                        .min((rect.bottom - rect.top) * 0.5);
                    // SAFETY: desenho dentro do `BeginDraw` ativo.
                    unsafe {
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect,
                                radiusX: r,
                                radiusY: r,
                            },
                            &brush,
                        );
                    }
                }
                Item::Disco {
                    cx,
                    cy,
                    d: lado,
                    cor,
                } => {
                    let brush = pincel(*cor)?;
                    let lado = d(*lado);
                    let r = lado * 0.5;
                    let x = (cx * s - r).round() - ox;
                    let y = (cy * s - r).round();
                    // SAFETY: desenho dentro do `BeginDraw` ativo.
                    unsafe {
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: v2(x + r, y + r),
                                radiusX: r,
                                radiusY: r,
                            },
                            &brush,
                        );
                    }
                }
                Item::Linha { x0, x1, y, cor } => {
                    let brush = pincel(*cor)?;
                    let topo = d(*y);
                    // SAFETY: desenho dentro do `BeginDraw` ativo.
                    unsafe {
                        dc.FillRectangle(
                            &D2D_RECT_F {
                                left: d(*x0) - ox,
                                top: topo,
                                right: d(*x1) - ox,
                                bottom: topo + s.floor().max(1.0),
                            },
                            &brush,
                        );
                    }
                }
            }
        }
        Ok(())
    }

    /// Tudo de uma vez, também o que normalmente tem camada própria: serve à cópia desfocada.
    fn tudo(&self, dc: &ID2D1DeviceContext, ct: &Conteudo<'_>, ox: f32) -> Result<(), Error> {
        let s = self.s;
        self.itens(dc, ct.itens, ox)?;
        if let Some(b) = ct.simbolo {
            let desvio = SIMBOLO_DESVIO / CONTORNO_LADO * b.tamanho * s;
            for (dx, cor) in [(desvio, ACCENT), (0.0, TEXT)] {
                desenhar_simbolo(
                    dc,
                    &self.gfx.d2d_factory,
                    (b.cx * s - ox + dx, b.cy * s),
                    b.tamanho * s,
                    cor_d2d(cor),
                )?;
            }
        }
        if let Some(a) = ct.anel {
            let r = a.d * s * 9.5 / GRADE;
            // SAFETY: desenho dentro do `BeginDraw` ativo.
            unsafe {
                let brush = dc.CreateSolidColorBrush(&cor_d2d(TRACK), None)?;
                dc.DrawEllipse(
                    &D2D1_ELLIPSE {
                        point: v2(a.cx * s - ox, a.cy * s),
                        radiusX: r,
                        radiusY: r,
                    },
                    &brush,
                    a.d * s * 3.0 / GRADE,
                    None,
                );
            }
        }
        if let Some(a) = ct.andamento {
            let onde = (a.x, a.cy, a.px);
            self.texto(dc, &a.texto, onde, false, TEXT, Alinhamento::Esquerda, ox)?;
        }
        Ok(())
    }
}

/// A tira branca com uma faixa cinza que serve de luz passando pelo texto.
fn gerar_brilho() -> Vec<u8> {
    let mut linha = Vec::with_capacity(BRILHO_W as usize * 4);
    for x in 0..BRILHO_W {
        let v = (x as f32 + 0.5) / BRILHO_W as f32 * BRILHO_LARGURAS;
        let perto = (1.0 - (v - BRILHO_CENTRO).abs() / BRILHO_MEIA).clamp(0.0, 1.0);
        let canal = |c: u8| (255.0 + (f32::from(c) - 255.0) * perto).round() as u8;
        let [r, g, b] = BRILHO_COR;
        linha.extend([canal(b), canal(g), canal(r), 255]);
    }
    linha.repeat(4)
}

/// O que uma faixa mostra, com `x` a partir de `origem`.
struct Conteudo<'a> {
    itens: &'a [Item],
    origem: f32,
    split: Option<f32>,
    /// Em pixels.
    tamanho: (u32, u32),
    simbolo: Option<Simbolo>,
    anel: Option<Anel>,
    andamento: Option<&'a Andamento>,
    certo: Option<Certo>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modo {
    /// Sem movimento.
    NaHora,
    /// A vista trocou: surge no lugar da anterior.
    Entrou,
    /// Mudou algo na mesma vista.
    Mesma,
}

/// O símbolo: o cursor branco sobre a cópia magenta, que treme quando a vista chega.
struct CamadaSimbolo {
    caixa: ContainerVisual,
    copias: [(SpriteVisual, CamadaSuperficie); 2],
    visto: Option<Simbolo>,
}

impl CamadaSimbolo {
    fn criar(p: &Pintor, pai: &ContainerVisual) -> Result<Self, Error> {
        let caixa = caixa_de(&p.compositor, pai)?;
        caixa.SetIsVisible(false)?;
        let copia = || -> Result<(SpriteVisual, CamadaSuperficie), Error> {
            let camada = p.superficie()?;
            let v = sprite(&p.compositor, &caixa)?;
            v.SetBrush(&camada.brush)?;
            Ok((v, camada))
        };
        let copias = [copia()?, copia()?];
        Ok(Self {
            caixa,
            copias,
            visto: None,
        })
    }

    fn mostrar(
        &mut self,
        p: &Pintor,
        simbolo: Option<Simbolo>,
        modo: Modo,
        parado: bool,
    ) -> Result<(), Error> {
        let antes = std::mem::replace(&mut self.visto, simbolo);
        let Some(b) = simbolo else {
            return if antes.is_some() {
                self.caixa.SetIsVisible(false)
            } else {
                Ok(())
            };
        };
        if antes.is_none() {
            self.caixa.SetIsVisible(true)?;
        }
        let tamanho = b.tamanho * p.s;
        // Sobra para a cópia magenta, que fica ao lado.
        let lado = (tamanho * 1.25).ceil() + 2.0;
        let um = tamanho / CONTORNO_LADO;
        if antes.map(|a| a.tamanho) != Some(b.tamanho) {
            for ((v, camada), (dx, cor)) in self
                .copias
                .iter_mut()
                .zip([(SIMBOLO_DESVIO * um, ACCENT), (0.0, TEXT)])
            {
                camada.garantir_tamanho(&p.gfx, lado as u32, lado as u32)?;
                v.SetSize(v2(lado, lado))?;
                p.gfx.desenhar(camada, |dc| {
                    desenhar_simbolo(
                        dc,
                        &p.gfx.d2d_factory,
                        (lado * 0.5 + dx, lado * 0.5),
                        tamanho,
                        cor_d2d(cor),
                    )
                })?;
            }
        }
        if antes != Some(b) || modo != Modo::Mesma {
            let canto = |v: f32| (v * p.s - lado * 0.5).round();
            let destino = v3(canto(b.cx), canto(b.cy));
            let caixa: Visual = self.caixa.cast()?;
            if modo == Modo::Mesma && antes.is_some() && !parado {
                animar_mola_offset(
                    &p.compositor,
                    &caixa,
                    destino,
                    MOLA_TAMANHO_RESPONSE,
                    MOLA_LARGURA_DAMPING,
                )?;
            } else {
                caixa.StopAnimation(h!("Offset"))?;
                caixa.SetOffset(destino)?;
            }
        }
        if modo == Modo::Entrou && !parado {
            animar_glitch(&p.compositor, &self.copias[0].0.cast()?, um, SIMBOLO_DESVIO)?;
        }
        Ok(())
    }
}

/// O anel que gira: trilho claro e um quarto de volta colorido.
struct CamadaAnel {
    forma: ShapeVisual,
    voltas: [(CompositionEllipseGeometry, CompositionSpriteShape); 2],
    cor: CompositionColorBrush,
    visto: Option<Anel>,
    girando: bool,
}

impl CamadaAnel {
    fn criar(p: &Pintor, pai: &ContainerVisual) -> Result<Self, Error> {
        let c = &p.compositor;
        let forma = forma_de(c, pai)?;
        let trilho = c.CreateColorBrushWithColor(cor_ui(TRACK))?;
        let cor = c.CreateColorBrushWithColor(cor_ui(ACCENT))?;
        let volta = |brush: &CompositionColorBrush| -> Result<_, Error> {
            let g = c.CreateEllipseGeometry()?;
            let t = c.CreateSpriteShapeWithGeometry(&g)?;
            t.SetStrokeBrush(brush)?;
            t.SetStrokeStartCap(CompositionStrokeCap::Round)?;
            t.SetStrokeEndCap(CompositionStrokeCap::Round)?;
            forma.Shapes()?.Append(&t)?;
            Ok((g, t))
        };
        let voltas = [volta(&trilho)?, volta(&cor)?];
        voltas[1].0.SetTrimEnd(0.25)?;
        Ok(Self {
            forma,
            voltas,
            cor,
            visto: None,
            girando: false,
        })
    }

    fn mostrar(
        &mut self,
        p: &Pintor,
        anel: Option<Anel>,
        origem: f32,
        parado: bool,
    ) -> Result<(), Error> {
        let Some(a) = anel else {
            self.parar()?;
            if self.visto.take().is_some() {
                self.forma.SetIsVisible(false)?;
            }
            return Ok(());
        };
        if self.visto != Some(a) {
            let lado = p.px(a.d);
            self.forma.SetSize(v2(lado, lado))?;
            self.forma.SetCenterPoint(v3(lado * 0.5, lado * 0.5))?;
            for (g, t) in &self.voltas {
                g.SetCenter(v2(lado * 0.5, lado * 0.5))?;
                g.SetRadius(v2(lado * 9.5 / GRADE, lado * 9.5 / GRADE))?;
                t.SetStrokeThickness(lado * 3.0 / GRADE)?;
            }
            self.cor.SetColor(cor_ui(a.cor))?;
            let canto = |v: f32| (v * p.s - lado * 0.5).round();
            self.forma
                .SetOffset(v3(canto(a.cx) - p.px(origem), canto(a.cy)))?;
            self.forma.SetIsVisible(true)?;
            self.visto = Some(a);
        }
        if !a.gira || parado {
            return self.parar();
        }
        if !self.girando {
            animar_rotacao_continua(&p.compositor, &self.forma.cast()?, VOLTA_ANEL_S)?;
            self.girando = true;
        }
        Ok(())
    }

    /// Sem isto o compositor continuaria refazendo a tela por um anel que ninguém vê.
    fn parar(&mut self) -> Result<(), Error> {
        if std::mem::take(&mut self.girando) {
            self.forma.StopAnimation(h!("RotationAngleInDegrees"))?;
        }
        Ok(())
    }
}

/// O certo de `pronto`, traçado aos poucos.
struct CamadaCerto {
    forma: ShapeVisual,
    linhas: [(CompositionLineGeometry, CompositionSpriteShape); 2],
    visto: Option<Certo>,
}

impl CamadaCerto {
    fn criar(p: &Pintor, pai: &ContainerVisual) -> Result<Self, Error> {
        let c = &p.compositor;
        let forma = forma_de(c, pai)?;
        let tinta = c.CreateColorBrushWithColor(cor_ui(SUCCESS))?;
        let linha = || -> Result<_, Error> {
            let g = c.CreateLineGeometry()?;
            let t = c.CreateSpriteShapeWithGeometry(&g)?;
            t.SetStrokeBrush(&tinta)?;
            t.SetStrokeStartCap(CompositionStrokeCap::Round)?;
            t.SetStrokeEndCap(CompositionStrokeCap::Round)?;
            forma.Shapes()?.Append(&t)?;
            Ok((g, t))
        };
        let linhas = [linha()?, linha()?];
        Ok(Self {
            forma,
            linhas,
            visto: None,
        })
    }

    fn mostrar(&mut self, p: &Pintor, certo: Option<Certo>, tracar: bool) -> Result<(), Error> {
        let antes = std::mem::replace(&mut self.visto, certo);
        let Some(c) = certo else {
            return if antes.is_some() {
                self.forma.SetIsVisible(false)
            } else {
                Ok(())
            };
        };
        if antes == certo && !tracar {
            return Ok(());
        }
        let lado = p.px(c.tamanho);
        let e = lado / GRADE;
        let canto = |v: f32| (v * p.s - lado * 0.5).round();
        self.forma.SetSize(v2(lado, lado))?;
        self.forma.SetOffset(v3(canto(c.cx), canto(c.cy)))?;
        self.forma.SetIsVisible(true)?;
        for (i, (g, t)) in self.linhas.iter().enumerate() {
            g.StopAnimation(h!("TrimEnd"))?;
            g.SetTrimEnd(1.0)?;
            g.SetStart(v2(OK[i].0 * e, OK[i].1 * e))?;
            g.SetEnd(v2(OK[i + 1].0 * e, OK[i + 1].1 * e))?;
            t.SetStrokeThickness(CERTO_ESPESSURA * e)?;
        }
        if !tracar {
            return Ok(());
        }
        let passo = |i: usize| f64::from((OK[i + 1].0 - OK[i].0).hypot(OK[i + 1].1 - OK[i].1));
        let (d0, d1) = (passo(0), passo(1));
        let andado = move |p: f64| ease_in_out((p - 0.3) / 0.7) * (d0 + d1);
        let [primeira, segunda] = [self.linhas[0].0.cast()?, self.linhas[1].0.cast()?];
        animar_curva(&p.compositor, &primeira, h!("TrimEnd"), CERTO_S, |p| {
            (andado(p) / d0).clamp(0.0, 1.0) as f32
        })?;
        animar_curva(&p.compositor, &segunda, h!("TrimEnd"), CERTO_S, |p| {
            ((andado(p) - d0) / d1).clamp(0.0, 1.0) as f32
        })
    }
}

/// Uma frase do andamento, branca ou com a luz passando.
struct CamadaTexto {
    visual: SpriteVisual,
    camada: CamadaSuperficie,
    luz: CompositionSurfaceBrush,
    aceso: CompositionMaskBrush,
}

impl CamadaTexto {
    fn criar(p: &Pintor, pai: &ContainerVisual) -> Result<Self, Error> {
        let c = &p.compositor;
        let camada = p.superficie()?;
        let visual = sprite(c, pai)?;
        visual.SetOpacity(0.0)?;
        let luz = c.CreateSurfaceBrushWithSurface(&p.brilho.surface)?;
        fixar_no_canto(&luz)?;
        let aceso = c.CreateMaskBrush()?;
        aceso.SetSource(&luz)?;
        aceso.SetMask(&camada.brush)?;
        Ok(Self {
            visual,
            camada,
            luz,
            aceso,
        })
    }

    fn escrever(&mut self, p: &Pintor, a: &Andamento, brilha: bool) -> Result<(), Error> {
        let fmt = criar_formato_texto(&p.gfx.dwrite, a.px * p.s, false)?;
        let (_, met) =
            criar_layout_texto(&p.gfx.dwrite, &fmt, &a.texto, 10_000.0, a.px * p.s * 2.0)?;
        let w = met.widthIncludingTrailingWhitespace.ceil() + 2.0 * FOLGA;
        let h = p.px(LINHA_H);
        p.abrir(&mut self.camada, w as u32, h as u32)?;
        self.visual.SetSize(v2(w, h))?;
        p.gfx.desenhar(&self.camada, |dc| {
            p.texto(
                dc,
                &a.texto,
                (a.x, a.cy, a.px),
                false,
                TEXT,
                Alinhamento::Esquerda,
                p.px(a.x) - FOLGA,
            )
        })?;
        self.luz.StopAnimation(h!("Offset.X"))?;
        if !brilha {
            return self.visual.SetBrush(&self.camada.brush);
        }
        // As beiradas da tira ficam fora do texto: esticadas, elas se misturam com transparente.
        self.luz
            .SetScale(v2(w * BRILHO_LARGURAS / BRILHO_W as f32, h * 0.5))?;
        self.luz.SetOffset(v2(0.0, -h * 0.5))?;
        let (de, ate) = (0.5 + BRILHO_CENTRO, BRILHO_CENTRO - 2.5);
        animar_fluxo_x(
            &p.compositor,
            &self.luz.cast()?,
            -de * w,
            -ate * w,
            BRILHO_S,
        )?;
        self.visual.SetBrush(&self.aceso)
    }

    fn por(&self, p: &Pintor, x: f32, opacidade: f32) -> Result<(), Error> {
        self.visual.StopAnimation(h!("Opacity"))?;
        self.visual.StopAnimation(h!("Offset.Y"))?;
        self.visual.SetOpacity(opacidade)?;
        self.visual.SetOffset(v3(p.px(x) - FOLGA, 0.0))
    }

    fn apagar(&self) -> Result<(), Error> {
        self.luz.StopAnimation(h!("Offset.X"))
    }
}

/// O conteúdo de uma vista. São duas na ilha: a nova surge enquanto a antiga some.
///
/// `esquerda` anda com a borda esquerda da ilha, e `direita`, com a direita. Enquanto a vista chega
/// ou vai embora, `k` vale 1 e as duas ficam no meio, paradas, com a ilha mudando em volta.
struct Faixa {
    caixa: ContainerVisual,
    esquerda: SpriteVisual,
    direita: SpriteVisual,
    camada: CamadaSuperficie,
    brush_direita: CompositionSurfaceBrush,
    borrada: (SpriteVisual, CamadaSuperficie),
    props: CompositionPropertySet,

    simbolo: CamadaSimbolo,
    anel: CamadaAnel,
    certo: CamadaCerto,
    textos: [CamadaTexto; 2],
    texto: usize,
    andamento: Option<Andamento>,
    ouvindo: (SpriteVisual, CamadaSuperficie),
    ouvido: Option<(Vec<f32>, String)>,

    /// Itens, split e tamanho do que está desenhado.
    desenhado: Option<(Vec<Item>, f32, (u32, u32))>,
    largura: u32,
    chegou: Instant,
    solta: bool,
}

impl Faixa {
    fn criar(p: &Pintor, ilha: &ContainerVisual) -> Result<Self, Error> {
        let c = &p.compositor;
        let caixa = caixa_de(c, ilha)?;
        caixa.SetOpacity(0.0)?;
        let lado_esquerdo = caixa_de(c, &caixa)?;
        let lado_direito = caixa_de(c, &caixa)?;

        let borrada = {
            let camada = p.superficie()?;
            camada.brush.SetScale(v2(REDUCAO, REDUCAO))?;
            let v = sprite(c, &lado_esquerdo)?;
            v.SetBrush(&camada.brush)?;
            (v, camada)
        };
        let nitida = caixa_de(c, &lado_esquerdo)?;
        let camada = p.superficie()?;
        let esquerda = sprite(c, &nitida)?;
        esquerda.SetBrush(&camada.brush)?;
        let brush_direita = c.CreateSurfaceBrushWithSurface(&camada.surface)?;
        fixar_no_canto(&brush_direita)?;
        let direita = sprite(c, &lado_direito)?;
        direita.SetBrush(&brush_direita)?;

        let ouvindo = {
            let camada = p.superficie()?;
            let v = sprite(c, &nitida)?;
            v.SetBrush(&camada.brush)?;
            v.SetIsVisible(false)?;
            (v, camada)
        };
        let anel = CamadaAnel::criar(p, &nitida)?;
        let certo = CamadaCerto::criar(p, &nitida)?;
        let textos = [
            CamadaTexto::criar(p, &nitida)?,
            CamadaTexto::criar(p, &nitida)?,
        ];
        let simbolo = CamadaSimbolo::criar(p, &nitida)?;

        let props = c.CreatePropertySet()?;
        for (nome, valor) in [
            (h!("k"), 1.0),
            (h!("w0"), 0.0),
            (h!("w1"), 0.0),
            (h!("meio"), 0.0),
            (h!("nitidez"), 1.0),
        ] {
            props.InsertScalar(nome, valor)?;
        }
        let (i, f): (CompositionObject, CompositionObject) = (ilha.cast()?, props.cast()?);
        let objetos = [(h!("ilha"), &i), (h!("f"), &f)];
        ligar(
            c,
            &lado_esquerdo,
            h!("Offset"),
            "Vector3(f.k * 0.5 * (ilha.Size.X - f.w0), 0.0, 0.0)",
            &objetos,
            &[],
        )?;
        ligar(
            c,
            &lado_direito,
            h!("Offset"),
            "Vector3(ilha.Size.X - f.w1 - f.k * 0.5 * (ilha.Size.X - f.w0), 0.0, 0.0)",
            &objetos,
            &[],
        )?;
        ligar(
            c,
            &caixa,
            h!("CenterPoint"),
            "Vector3(ilha.Size.X * 0.5, f.meio, 0.0)",
            &objetos,
            &[],
        )?;
        let so_props = [(h!("f"), &f)];
        for (v, conta) in [
            (&nitida.cast::<Visual>()?, "f.nitidez"),
            (&direita.cast()?, "f.nitidez"),
            (&borrada.0.cast()?, "1.0 - f.nitidez"),
        ] {
            ligar(c, v, h!("Opacity"), conta, &so_props, &[])?;
        }

        Ok(Self {
            caixa,
            esquerda,
            direita,
            camada,
            brush_direita,
            borrada,
            props,
            simbolo,
            anel,
            certo,
            textos,
            texto: 0,
            andamento: None,
            ouvindo,
            ouvido: None,
            desenhado: None,
            largura: 0,
            chegou: Instant::now(),
            solta: false,
        })
    }

    /// Mostra `ct`. `parado` é quem pediu ao Windows menos movimento.
    fn mostrar(
        &mut self,
        p: &Pintor,
        ct: &Conteudo<'_>,
        modo: Modo,
        parado: bool,
    ) -> Result<(), Error> {
        self.prender(p, ct, modo, parado)?;
        self.desenhar(p, ct)?;
        self.simbolo.mostrar(p, ct.simbolo, modo, parado)?;
        self.anel.mostrar(p, ct.anel, ct.origem, parado)?;
        self.certo
            .mostrar(p, ct.certo, modo == Modo::Entrou && !parado)?;
        self.escrever(p, ct.andamento, modo, parado)?;
        if modo != Modo::Mesma {
            self.chegar(p, ct, modo == Modo::Entrou && !parado)?;
        }
        Ok(())
    }

    /// Decide se o conteúdo fica no meio da ilha ou preso às bordas dela.
    fn prender(
        &mut self,
        p: &Pintor,
        ct: &Conteudo<'_>,
        modo: Modo,
        parado: bool,
    ) -> Result<(), Error> {
        let largura = ct.tamanho.0;
        if modo != Modo::Mesma {
            self.chegou = Instant::now();
            self.solta = false;
        }
        if modo != Modo::Mesma || ct.split.is_none() {
            fixar(&self.props, h!("k"), 1.0)?;
            self.props.InsertScalar(h!("w0"), largura as f32)?;
        } else if largura != self.largura && !self.solta {
            // Com a ilha já parada, soltar do meio não muda nada de lugar.
            if parado || self.chegou.elapsed() > ASSENTA {
                fixar(&self.props, h!("k"), 0.0)?;
            } else {
                animar_para(&p.compositor, &self.props.cast()?, h!("k"), 0.0, SOLTA_S)?;
            }
            self.solta = true;
        }
        self.props.InsertScalar(h!("w1"), largura as f32)?;
        self.props
            .InsertScalar(h!("meio"), ct.tamanho.1 as f32 * 0.5)?;
        self.largura = largura;
        Ok(())
    }

    fn desenhar(&mut self, p: &Pintor, ct: &Conteudo<'_>) -> Result<(), Error> {
        let (w, h) = ct.tamanho;
        let (wf, hf) = (w as f32, h as f32);
        let split = ct.split.map_or(wf, |x| p.px(x - ct.origem).clamp(0.0, wf));
        let igual = self
            .desenhado
            .as_ref()
            .is_some_and(|(i, s, t)| i == ct.itens && *s == split && *t == ct.tamanho);
        if igual {
            return Ok(());
        }
        let cabia = self.camada.largura >= w && self.camada.altura >= h;
        p.abrir(&mut self.camada, w, h)?;
        if !cabia {
            self.brush_direita.SetSurface(&self.camada.surface)?;
        }
        self.esquerda.SetSize(v2(split, hf))?;
        self.direita.SetSize(v2(wf - split, hf))?;
        self.direita.SetOffset(v3(split, 0.0))?;
        self.brush_direita.SetOffset(v2(-split, 0.0))?;
        p.gfx
            .desenhar(&self.camada, |dc| p.itens(dc, ct.itens, p.px(ct.origem)))?;
        self.desenhado = Some((ct.itens.to_vec(), split, ct.tamanho));
        Ok(())
    }

    /// Surge no meio da ilha: ganha foco, cresce um pouco e aparece.
    fn chegar(&mut self, p: &Pintor, ct: &Conteudo<'_>, animar: bool) -> Result<(), Error> {
        let c = &p.compositor;
        let caixa: Visual = self.caixa.cast()?;
        caixa.StopAnimation(h!("Opacity"))?;
        caixa.StopAnimation(h!("Scale"))?;
        if !animar {
            fixar(&self.props, h!("nitidez"), 1.0)?;
            caixa.SetScale(Vector3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            })?;
            return caixa.SetOpacity(1.0);
        }

        let (w, h) = ct.tamanho;
        let metade = |v: u32| (v as f32 / REDUCAO).ceil() as u32;
        p.abrir(&mut self.borrada.1, metade(w), metade(h))?;
        self.borrada.0.SetSize(v2(w as f32, h as f32))?;
        p.gfx.desenhar_em_bitmap(&p.rascunho, |dc| {
            let menor = Matrix3x2 {
                m11: 1.0 / REDUCAO,
                m22: 1.0 / REDUCAO,
                ..Default::default()
            };
            // SAFETY: `dc` está entre `BeginDraw` e `EndDraw`, e volta ao normal no fim.
            unsafe { dc.SetTransform(&menor) };
            let desenho = p.tudo(dc, ct, p.px(ct.origem));
            // SAFETY: o mesmo contexto de cima.
            unsafe { dc.SetTransform(&Matrix3x2::identity()) };
            desenho
        })?;
        p.gfx.desenhar(&self.borrada.1, |dc| {
            // SAFETY: o efeito tem o rascunho, já fechado, como entrada.
            unsafe {
                let saida = p.desfoque.GetOutput()?;
                dc.DrawImage(
                    &saida,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            }
            Ok(())
        })?;

        caixa.SetOpacity(0.0)?;
        animar_opacidade(c, &caixa, 0.0, 1.0, ENTRA_S, ENTRA_ATRASO_S)?;
        fixar(&self.props, h!("nitidez"), 0.0)?;
        animar_curva(c, &self.props.cast()?, h!("nitidez"), NITIDEZ_S, |t| {
            ease_in_out((t - NITIDEZ_ATRASO) / (1.0 - NITIDEZ_ATRASO)) as f32
        })?;
        animar_escala(
            c,
            &caixa,
            v2(ESCALA_INICIAL, ESCALA_INICIAL),
            MOLA_TAMANHO_RESPONSE,
            MOLA_LARGURA_DAMPING,
            ESCALA_ATRASO_S,
        )
    }

    /// Some no meio da ilha, com o que se mexia já parado.
    fn sair(&mut self, p: &Pintor, parado: bool) -> Result<(), Error> {
        self.anel.parar()?;
        for t in &self.textos {
            t.apagar()?;
        }
        fixar(&self.props, h!("k"), 1.0)?;
        self.props.InsertScalar(h!("w0"), self.largura as f32)?;
        self.solta = false;
        if parado {
            self.caixa.StopAnimation(h!("Opacity"))?;
            return self.caixa.SetOpacity(0.0);
        }
        animar_para(
            &p.compositor,
            &self.caixa.cast()?,
            h!("Opacity"),
            0.0,
            SAI_S,
        )
    }

    /// A frase do andamento: a nova sobe e aparece no lugar da antiga.
    fn escrever(
        &mut self,
        p: &Pintor,
        andamento: Option<&Andamento>,
        modo: Modo,
        parado: bool,
    ) -> Result<(), Error> {
        let Some(a) = andamento else {
            if self.andamento.take().is_some() {
                for t in &self.textos {
                    t.apagar()?;
                    t.por(p, 0.0, 0.0)?;
                }
            }
            return Ok(());
        };
        if self.andamento.as_ref() == Some(a) && modo == Modo::Mesma {
            return Ok(());
        }
        let brilha = a.brilha && !parado;
        let trocou = modo == Modo::Mesma
            && self
                .andamento
                .as_ref()
                .is_some_and(|antes| antes.texto != a.texto);
        self.andamento = Some(a.clone());
        let antigo = self.texto;
        if trocou {
            self.texto = 1 - antigo;
        }
        self.textos[self.texto].escrever(p, a, brilha)?;
        self.textos[self.texto].por(p, a.x, 1.0)?;
        self.textos[1 - self.texto].apagar()?;
        if !trocou || parado {
            return self.textos[1 - self.texto].por(p, a.x, 0.0);
        }
        let c = &p.compositor;
        let velho: CompositionObject = self.textos[antigo].visual.cast()?;
        animar_para(c, &velho, h!("Opacity"), 0.0, SAI_S)?;
        let novo: Visual = self.textos[self.texto].visual.cast()?;
        animar_opacidade(c, &novo, 0.0, 1.0, TROCA_S, 0.0)?;
        animar_offset_y(c, &novo, TROCA_SUBIDA * p.s, 0.0, TROCA_S, 0.0)
    }

    /// As barras da voz e o tempo, enquanto escuta.
    fn ouvir(&mut self, p: &Pintor, m: &Machine) -> Result<(), Error> {
        if m.view != View::Ouvindo {
            if self.ouvido.take().is_some() {
                self.ouvindo.0.SetIsVisible(false)?;
            }
            return Ok(());
        }
        let tempo = tempo_ouvindo(m);
        let chave = (m.levels.iter().copied().collect(), tempo.texto.clone());
        if self.ouvido.as_ref() == Some(&chave) {
            return Ok(());
        }
        let s = p.s;
        let (w, h) = (p.px(OUVINDO_W), p.px(ROW));
        p.abrir(&mut self.ouvindo.1, w as u32, h as u32)?;
        self.ouvindo.0.SetSize(v2(w, h))?;
        let barras = barras_ouvindo(m);
        p.gfx.desenhar(&self.ouvindo.1, |dc| {
            let largura = p.px(3.0).max(2.0);
            let meio = p.px(tempo.cy);
            for barra in &barras {
                let altura = (barra.altura * s * 0.5).round().max(largura * 0.5) * 2.0;
                let x = p.px(barra.x);
                // SAFETY: desenho dentro do `BeginDraw` ativo.
                unsafe {
                    let brush = dc.CreateSolidColorBrush(&cor_d2d(barra.cor), None)?;
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: x,
                                top: meio - altura * 0.5,
                                right: x + largura,
                                bottom: meio + altura * 0.5,
                            },
                            radiusX: largura * 0.5,
                            radiusY: largura * 0.5,
                        },
                        &brush,
                    );
                }
            }
            p.texto(
                dc,
                &tempo.texto,
                (tempo.x, tempo.cy, tempo.px),
                false,
                tempo.cor,
                Alinhamento::Esquerda,
                0.0,
            )
        })?;
        self.ouvindo.0.SetIsVisible(true)?;
        self.ouvido = Some(chave);
        Ok(())
    }
}

/// Uma ilha: corpo preto recortado, as duas orelhas que a ligam ao topo e a sombra.
struct Corpo {
    raiz: ContainerVisual,
    ilha: ContainerVisual,
    /// Duas, porque a sombra é feita para um tamanho: a do novo surge enquanto a do antigo some.
    sombras: [(SpriteVisual, CamadaSuperficie); 2],
    sombra: usize,
    tamanho: (u32, u32),
}

impl Corpo {
    fn criar(
        p: &Pintor,
        pai: &ContainerVisual,
        orelhas: &[CamadaSuperficie; 2],
    ) -> Result<Self, Error> {
        let (c, s) = (&p.compositor, p.s);
        let raiz = caixa_de(c, pai)?;
        let sombra = || -> Result<(SpriteVisual, CamadaSuperficie), Error> {
            let camada = CamadaSuperficie::criar(c, &p.gfx, 1, 1, true)?;
            let v = sprite(c, &raiz)?;
            v.SetBrush(&camada.brush)?;
            v.SetOpacity(0.0)?;
            Ok((v, camada))
        };
        let sombras = [sombra()?, sombra()?];
        let pontas = [sprite(c, &raiz)?, sprite(c, &raiz)?];
        let ilha = caixa_de(c, &raiz)?;
        let fundo = sprite(c, &ilha)?;
        fundo.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        fundo.SetBrush(&c.CreateColorBrushWithColor(cor_ui(FUNDO))?)?;

        let i: CompositionObject = ilha.cast()?;
        let objetos = [(h!("ilha"), &i)];
        for (v, _) in &sombras {
            ligar(
                c,
                v,
                h!("Size"),
                "Vector2(ilha.Size.X + 2.0 * lado, ilha.Size.Y + baixo)",
                &objetos,
                &[
                    (h!("lado"), SOMBRA_LADO * s),
                    (h!("baixo"), SOMBRA_BAIXO * s),
                ],
            )?;
            ligar(
                c,
                v,
                h!("Offset"),
                "Vector3(ilha.Offset.X - lado, 0.0, 0.0)",
                &objetos,
                &[(h!("lado"), SOMBRA_LADO * s)],
            )?;
        }

        for ((v, camada), conta) in pontas.iter().zip(orelhas).zip([
            "Vector3(ilha.Offset.X - lado + encosto, 0.0, 0.0)",
            "Vector3(ilha.Offset.X + ilha.Size.X - encosto, 0.0, 0.0)",
        ]) {
            v.SetBrush(&camada.brush)?;
            v.SetSize(v2(camada.largura as f32, camada.altura as f32))?;
            let mut valores = vec![(h!("encosto"), ENCOSTO)];
            if conta.contains("lado") {
                valores.push((h!("lado"), camada.largura as f32));
            }
            ligar(c, v, h!("Offset"), conta, &objetos, &valores)?;
        }

        // Só os cantos de baixo são redondos: a forma começa um raio acima do topo.
        const RAIO: &str = "Min(Min(r0 + Clamp((ilha.Size.Y / s - 58.0) / 80.0, 0.0, 1.0) * r1, \
                            ilha.Size.Y * 0.5), ilha.Size.X * 0.5)";
        let valores = [
            (h!("s"), s),
            (h!("r0"), raio_forma(ROW) * s),
            (h!("r1"), (raio_forma(1000.0) - raio_forma(ROW)) * s),
        ];
        let forma: CompositionRoundedRectangleGeometry = c.CreateRoundedRectangleGeometry()?;
        for (prop, conta) in [
            (h!("CornerRadius"), format!("Vector2({RAIO}, {RAIO})")),
            (h!("Offset"), format!("Vector2(0.0, -({RAIO}))")),
            (
                h!("Size"),
                format!("Vector2(ilha.Size.X, ilha.Size.Y + {RAIO})"),
            ),
        ] {
            ligar(c, &forma, prop, &conta, &objetos, &valores)?;
        }
        ilha.SetClip(&c.CreateGeometricClipWithGeometry(&forma)?)?;

        Ok(Self {
            raiz,
            ilha,
            sombras,
            sombra: 0,
            tamanho: (0, 0),
        })
    }

    fn redimensionar(
        &mut self,
        p: &Pintor,
        (w, h): (u32, u32),
        na_hora: bool,
    ) -> Result<(), Error> {
        if self.tamanho == (w, h) {
            return Ok(());
        }
        self.tamanho = (w, h);
        let destino = v2(w as f32, h as f32);
        if na_hora {
            self.ilha.StopAnimation(h!("Size.X"))?;
            self.ilha.StopAnimation(h!("Size.Y"))?;
            self.ilha.SetSize(destino)?;
        } else {
            // Sem valor inicial: a mola parte de onde a ilha estiver.
            animar_mola_tamanho(&p.compositor, &self.ilha.cast()?, destino)?;
        }

        let antiga = self.sombra;
        self.sombra = 1 - antiga;
        let (pw, ph, bgra) = gerar_sombra(w as f32 / p.s, h as f32 / p.s);
        let (nova, camada) = &mut self.sombras[self.sombra];
        camada.garantir_tamanho(&p.gfx, pw, ph)?;
        p.gfx.enviar_bgra(camada, pw, ph, &bgra)?;
        let nova: Visual = nova.cast()?;
        let velha: Visual = self.sombras[antiga].0.cast()?;
        if na_hora {
            for (v, opacidade) in [(&nova, 1.0), (&velha, 0.0)] {
                v.StopAnimation(h!("Opacity"))?;
                v.SetOpacity(opacidade)?;
            }
            return Ok(());
        }
        let c = &p.compositor;
        animar_para(c, &velha.cast()?, h!("Opacity"), 0.0, SOMBRA_S)?;
        // Começa devagar: com a ilha ainda longe do tamanho dela, a sombra nova sai apertada.
        animar_curva(c, &nova.cast()?, h!("Opacity"), SOMBRA_S, |t| {
            (t * t * t) as f32
        })
    }
}

/// Estado da cena na árvore do compositor.
pub struct CenaCapsula {
    raiz: ContainerVisual,
    p: Pintor,
    medidor: MedidorDirectWrite,

    maquina: Option<Machine>,
    disp: Disposicao,

    props: CompositionPropertySet,
    corpo: Corpo,
    faixas: [Faixa; 2],
    ativa: usize,
    satelite: Corpo,
    faixa_satelite: Faixa,
    satelite_visivel: bool,
    redimensionou_na_hora: bool,
}

impl CenaCapsula {
    pub fn criar(
        compositor: &Compositor,
        raiz: &ContainerVisual,
        m: &Machine,
        scale: f32,
    ) -> Result<Self, Error> {
        let p = Pintor::criar(compositor, scale)?;
        let medidor = MedidorDirectWrite::new(p.gfx.dwrite.clone());

        let lado = p.px(ORELHA).max(1.0) as u32;
        let orelha = |esquerda: bool| -> Result<CamadaSuperficie, Error> {
            let c = CamadaSuperficie::criar(compositor, &p.gfx, lado, lado, false)?;
            p.gfx
                .enviar_bgra(&c, lado, lado, &gerar_orelha(lado, esquerda))?;
            Ok(c)
        };
        let orelhas = [orelha(true)?, orelha(false)?];

        let satelite = Corpo::criar(&p, raiz, &orelhas)?;
        satelite.raiz.SetOpacity(0.0)?;
        let faixa_satelite = Faixa::criar(&p, &satelite.ilha)?;
        let corpo = Corpo::criar(&p, raiz, &orelhas)?;
        let faixas = [
            Faixa::criar(&p, &corpo.ilha)?,
            Faixa::criar(&p, &corpo.ilha)?,
        ];

        let props = compositor.CreatePropertySet()?;
        props.InsertScalar(h!("tremor"), 0.0)?;
        ligar(
            compositor,
            &corpo.ilha,
            h!("Offset"),
            "Vector3((larg - ilha.Size.X) * 0.5 + p.tremor, 0.0, 0.0)",
            &[(h!("ilha"), &corpo.ilha.cast()?), (h!("p"), &props.cast()?)],
            &[(h!("larg"), p.px(SURFACE_W_LOGICO as f32))],
        )?;

        let mut cena = Self {
            raiz: raiz.clone(),
            disp: dispor(m, scale, &medidor),
            p,
            medidor,
            maquina: None,
            props,
            corpo,
            faixas,
            ativa: 0,
            satelite,
            faixa_satelite,
            satelite_visivel: false,
            redimensionou_na_hora: true,
        };
        cena.atualizar(m)?;
        Ok(cena)
    }

    /// Tamanho natural da cápsula em pixels (largura par, para centralizar sem meio pixel).
    pub fn tamanho_px(&self) -> (u32, u32) {
        self.corpo.tamanho
    }

    /// Altura natural em unidades lógicas.
    pub fn altura_logica(&self) -> f32 {
        self.disp.altura
    }

    /// Largura natural em unidades lógicas.
    pub fn largura_logica(&self) -> f32 {
        self.disp.largura
    }

    /// Se o último redimensionamento saltou direto ao destino sem mola.
    pub fn redimensionou_na_hora(&self) -> bool {
        self.redimensionou_na_hora
    }

    /// Caixa de `Area::Entry` em pixels físicos relativos ao canto da cápsula (no tamanho final).
    pub fn caixa_campo_px(&self) -> Option<crate::janela::RetanguloPx> {
        let m = self.maquina.as_ref()?;
        if !m.connected || !is_entry_view(m.view) {
            return None;
        }
        let (_, c) = self.disp.areas.iter().find(|(a, _)| *a == Area::Entry)?;
        let px = |v: f32| self.p.px(v) as i32;
        let (x, y) = (px(c.x0), px(c.y0));
        Some(crate::janela::RetanguloPx {
            x,
            y,
            largura: (px(c.x1) - x).max(1),
            altura: (px(c.y1) - y).max(1),
        })
    }

    /// Onde o satélite do agente fica, em pixels a partir do canto da ilha no tamanho final.
    pub fn satelite_px(&self) -> Option<crate::janela::RetanguloPx> {
        let s = self.disp.satelite.as_ref()?;
        let (largura, altura) = self.satelite.tamanho;
        Some(crate::janela::RetanguloPx {
            x: self.p.px(s.x) as i32,
            y: 0,
            largura: largura as i32,
            altura: altura as i32,
        })
    }

    pub fn view(&self) -> View {
        self.maquina.as_ref().map_or(View::Parado, |m| m.view)
    }

    pub(crate) fn maquina(&self) -> Option<&Machine> {
        self.maquina.as_ref()
    }

    pub(crate) fn disposicao(&self) -> &Disposicao {
        &self.disp
    }

    pub(crate) fn gfx(&self) -> &MotorGrafico {
        &self.p.gfx
    }

    /// Quantas superfícies já foram desenhadas.
    pub fn desenhos(&self) -> u32 {
        self.p.gfx.desenhos()
    }

    /// Área sob o ponto, em pixels relativos ao canto da cápsula no tamanho final.
    pub fn area_em(&self, x: f32, y: f32) -> Option<Area> {
        let s = self.p.s;
        area_em(
            &self.disp,
            self.disp.largura,
            self.disp.altura,
            x / s,
            y / s,
        )
    }

    /// Mostra o estado de `m`. Devolve `true` se o tamanho natural mudou.
    pub fn atualizar(&mut self, m: &Machine) -> Result<bool, Error> {
        if self.maquina.as_ref() == Some(m) {
            return Ok(false);
        }
        let antes = self.maquina.take();
        let s = self.p.s;
        self.disp = dispor(m, s, &self.medidor);
        let tamanho = (
            (self.disp.largura * s * 0.5).round() as u32 * 2,
            (self.disp.altura * s).round() as u32,
        );
        let mudou = tamanho != self.corpo.tamanho;
        let modo = match &antes {
            None => Modo::NaHora,
            Some(a) if a.view_serial != m.view_serial => Modo::Entrou,
            Some(_) => Modo::Mesma,
        };
        if mudou {
            // Digitar não pode ter atraso: linha a mais no campo cresce na hora.
            let digitando = antes
                .as_ref()
                .is_some_and(|a| a.view == m.view && is_entry_view(m.view) && a.lines != m.lines);
            self.redimensionou_na_hora = modo == Modo::NaHora || m.reduced || digitando;
        }

        if modo == Modo::Entrou {
            self.faixas[self.ativa].sair(&self.p, m.reduced)?;
            self.ativa = 1 - self.ativa;
        }
        let faixa = &mut self.faixas[self.ativa];
        faixa.ouvir(&self.p, m)?;
        let conteudo = Conteudo {
            itens: &self.disp.itens,
            origem: 0.0,
            split: self.disp.split,
            tamanho,
            simbolo: self.disp.simbolo,
            anel: self.disp.anel,
            andamento: self.disp.andamento.as_ref(),
            certo: self.disp.certo,
        };
        faixa.mostrar(&self.p, &conteudo, modo, m.reduced)?;
        self.corpo
            .redimensionar(&self.p, tamanho, self.redimensionou_na_hora)?;
        self.atualizar_satelite(modo == Modo::NaHora || m.reduced)?;

        if modo == Modo::Entrou && m.view == View::Erro && !m.reduced {
            let props: CompositionObject = self.props.cast()?;
            animar_curva(&self.p.compositor, &props, h!("tremor"), TREMOR_S, |t| {
                (shake(t, 7.0) as f32 * s).round()
            })?;
        }

        self.maquina = Some(m.clone());
        Ok(mudou)
    }

    /// A segunda ilha: surge esticando de lado, some no lugar.
    fn atualizar_satelite(&mut self, na_hora: bool) -> Result<(), Error> {
        let p = &self.p;
        let raiz: Visual = self.satelite.raiz.cast()?;
        let Some(sat) = &self.disp.satelite else {
            if std::mem::take(&mut self.satelite_visivel) {
                self.faixa_satelite.anel.parar()?;
                if na_hora {
                    raiz.StopAnimation(h!("Opacity"))?;
                    raiz.SetOpacity(0.0)?;
                } else {
                    animar_para(&p.compositor, &raiz.cast()?, h!("Opacity"), 0.0, SAI_S)?;
                }
            }
            return Ok(());
        };
        let surgiu = !std::mem::replace(&mut self.satelite_visivel, true);
        let tamanho = (
            (sat.largura * p.s * 0.5).round() as u32 * 2,
            p.px(SATELITE_H) as u32,
        );
        let conteudo = Conteudo {
            itens: &sat.itens,
            origem: sat.x,
            split: Some(sat.x + sat.largura - 34.0),
            tamanho,
            simbolo: None,
            anel: Some(sat.anel),
            andamento: None,
            certo: None,
        };
        let modo = if surgiu { Modo::NaHora } else { Modo::Mesma };
        self.faixa_satelite.mostrar(p, &conteudo, modo, na_hora)?;
        self.satelite.redimensionar(p, tamanho, surgiu || na_hora)?;
        // O meio da ilha não se mexe, então o satélite também não.
        let esquerda = (p.px(SURFACE_W_LOGICO as f32) - p.px(self.disp.largura)) * 0.5;
        raiz.SetOffset(v3((esquerda + sat.x * p.s).round(), 0.0))?;
        if !surgiu {
            return Ok(());
        }
        raiz.StopAnimation(h!("Opacity"))?;
        raiz.StopAnimation(h!("Scale"))?;
        raiz.SetScale(Vector3 {
            x: 1.0,
            y: 1.0,
            z: 1.0,
        })?;
        if na_hora {
            return raiz.SetOpacity(1.0);
        }
        animar_opacidade(&p.compositor, &raiz, 0.0, 1.0, SATELITE_S, 0.0)?;
        animar_escala(
            &p.compositor,
            &raiz,
            v2(0.6, 1.0),
            MOLA_TAMANHO_RESPONSE,
            MOLA_LARGURA_DAMPING,
            0.0,
        )
    }

    /// Outra escala de tela: refaz a árvore inteira no tamanho novo, sem movimento.
    pub fn atualizar_escala(&mut self, scale: f32) -> Result<(), Error> {
        if (self.p.s - scale).abs() < 0.001 {
            return Ok(());
        }
        let Some(maquina) = self.maquina.clone() else {
            return Ok(());
        };
        self.raiz.Children()?.RemoveAll()?;
        let compositor = self.p.compositor.clone();
        *self = Self::criar(&compositor, &self.raiz.clone(), &maquina, scale)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luz_do_texto_e_branca_nas_pontas() {
        let tira = gerar_brilho();
        assert_eq!(tira.len(), BRILHO_W as usize * 4 * 4);
        let ponto = |larguras: f32| {
            let x = (larguras / BRILHO_LARGURAS * BRILHO_W as f32) as usize;
            [tira[x * 4 + 2], tira[x * 4 + 1], tira[x * 4]]
        };
        assert_eq!(ponto(0.05), [255; 3]);
        assert_eq!(ponto(BRILHO_LARGURAS - 0.05), [255; 3]);
        let [r, _, b] = ponto(BRILHO_CENTRO);
        assert!(r.abs_diff(BRILHO_COR[0]) <= 2 && b.abs_diff(BRILHO_COR[2]) <= 2);
        // No começo e no fim da volta a faixa está fora do texto, e a tira cobre ele inteiro.
        for offset in [-(0.5 + BRILHO_CENTRO), -(BRILHO_CENTRO - 2.5)] {
            let centro = BRILHO_CENTRO + offset;
            assert!(centro + BRILHO_MEIA < 0.0 || centro - BRILHO_MEIA > 1.0);
            assert!(offset < 0.0 && offset + BRILHO_LARGURAS > 1.0);
        }
    }
}
