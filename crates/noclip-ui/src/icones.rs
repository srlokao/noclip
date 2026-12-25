//! Ícones de traço da cápsula e o símbolo do Noclip, desenhados com Direct2D.

use windows::{
    Foundation::Numerics::Vector2,
    Win32::Graphics::Direct2D::{
        Common::{
            D2D_RECT_F, D2D_SIZE_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN, D2D1_FIGURE_BEGIN_FILLED,
            D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END, D2D1_FIGURE_END_CLOSED,
            D2D1_FIGURE_END_OPEN,
        },
        D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
        D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
        D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, ID2D1DeviceContext, ID2D1Factory1,
        ID2D1GeometrySink, ID2D1PathGeometry1, ID2D1StrokeStyle1,
    },
    core::Error,
};

/// Lado da grade em que os ícones foram desenhados.
const GRADE: f32 = 24.0;
const ESPESSURA: f32 = 1.9;

/// Contorno do cursor do símbolo, na grade de 1000 por 1000 da marca.
pub const CONTORNO: [(f32, f32); 7] = [
    (138.5, 35.0),
    (717.4, 623.4),
    (461.2, 623.4),
    (582.2, 908.1),
    (449.3, 965.0),
    (326.0, 675.6),
    (138.5, 851.1),
];
/// O traço que arredonda os cantos do símbolo.
pub const CONTORNO_TRACO: f32 = 46.0;
/// O meio do quadro da marca.
pub const CONTORNO_CENTRO: (f32, f32) = (460.0, 500.0);
pub const CONTORNO_LADO: f32 = 1000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Traco {
    Mic,
    Enviar,
    Ok,
    Fechar,
    Seta,
    Volta,
    Alerta,
    Mais,
    Pausar,
    Tocar,
    Parar,
}

impl Traco {
    pub const TODOS: &[Self] = &[
        Self::Mic,
        Self::Enviar,
        Self::Ok,
        Self::Fechar,
        Self::Seta,
        Self::Volta,
        Self::Alerta,
        Self::Mais,
        Self::Pausar,
        Self::Tocar,
        Self::Parar,
    ];

    /// Linhas quebradas do ícone, na grade.
    fn linhas(self) -> &'static [&'static [(f32, f32)]] {
        match self {
            Self::Mic => &[&[(12.0, 17.5), (12.0, 21.0)]],
            Self::Enviar => &[
                &[(12.0, 19.0), (12.0, 5.0)],
                &[(6.0, 11.0), (12.0, 5.0), (18.0, 11.0)],
            ],
            Self::Ok => &[&OK],
            Self::Fechar => &[&[(6.5, 6.5), (17.5, 17.5)], &[(17.5, 6.5), (6.5, 17.5)]],
            Self::Seta => &[&[(9.5, 6.0), (15.5, 12.0), (9.5, 18.0)]],
            Self::Volta => &[&[(14.5, 6.0), (8.5, 12.0), (14.5, 18.0)]],
            Self::Alerta => &[&[(12.0, 7.6), (12.0, 12.6)], &[(12.0, 16.2), (12.0, 16.3)]],
            Self::Mais | Self::Pausar | Self::Tocar | Self::Parar => &[],
        }
    }
}

/// O certo, também desenhado aos poucos pela cena.
pub const OK: [(f32, f32); 3] = [(5.0, 12.8), (9.4, 17.2), (19.0, 7.6)];

/// Ponta e junta redondas.
pub fn estilo_redondo(d2d: &ID2D1Factory1) -> Result<ID2D1StrokeStyle1, Error> {
    let props = D2D1_STROKE_STYLE_PROPERTIES1 {
        startCap: D2D1_CAP_STYLE_ROUND,
        endCap: D2D1_CAP_STYLE_ROUND,
        dashCap: D2D1_CAP_STYLE_ROUND,
        lineJoin: D2D1_LINE_JOIN_ROUND,
        miterLimit: 10.0,
        ..Default::default()
    };
    // SAFETY: `props` está preenchida e não há tracejado.
    unsafe { d2d.CreateStrokeStyle(&props, None) }
}

fn caminho(
    d2d: &ID2D1Factory1,
    montar: impl FnOnce(&ID2D1GeometrySink) -> Result<(), Error>,
) -> Result<ID2D1PathGeometry1, Error> {
    // SAFETY: a geometria só é usada depois de o sink fechar.
    unsafe {
        let g = d2d.CreatePathGeometry()?;
        let sink = g.Open()?;
        montar(&sink)?;
        sink.Close()?;
        Ok(g)
    }
}

fn linha_quebrada(
    sink: &ID2D1GeometrySink,
    pontos: &[(f32, f32)],
    leva: impl Fn((f32, f32)) -> Vector2,
    comeco: D2D1_FIGURE_BEGIN,
    fim: D2D1_FIGURE_END,
) {
    let Some((primeiro, resto)) = pontos.split_first() else {
        return;
    };
    // SAFETY: chamadas em ordem num sink aberto.
    unsafe {
        sink.BeginFigure(leva(*primeiro), comeco);
        for p in resto {
            sink.AddLine(leva(*p));
        }
        sink.EndFigure(fim);
    }
}

/// Desenha o ícone com o meio em `(cx, cy)`, em pixels físicos, dentro de `BeginDraw`/`EndDraw`.
pub fn desenhar_traco(
    dc: &ID2D1DeviceContext,
    d2d: &ID2D1Factory1,
    traco: Traco,
    (cx, cy): (f32, f32),
    tamanho: f32,
    cor: D2D1_COLOR_F,
) -> Result<(), Error> {
    let e = tamanho / GRADE;
    let leva = |(x, y): (f32, f32)| Vector2 {
        x: cx + (x - GRADE / 2.0) * e,
        y: cy + (y - GRADE / 2.0) * e,
    };
    let caixa = |x: f32, y: f32, w: f32, h: f32, r: f32| {
        let a = leva((x, y));
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: a.x,
                top: a.y,
                right: a.x + w * e,
                bottom: a.y + h * e,
            },
            radiusX: r * e,
            radiusY: r * e,
        }
    };
    let circulo = |x: f32, y: f32, r: f32| D2D1_ELLIPSE {
        point: leva((x, y)),
        radiusX: r * e,
        radiusY: r * e,
    };
    let estilo = estilo_redondo(d2d)?;
    let largura = ESPESSURA * e;
    // SAFETY: `dc` está entre `BeginDraw` e `EndDraw`; pincel e formas vivem até o fim do bloco.
    unsafe {
        let pincel = dc.CreateSolidColorBrush(&cor, None)?;
        match traco {
            Traco::Mic => {
                dc.DrawRoundedRectangle(
                    &caixa(9.0, 3.0, 6.0, 11.0, 3.0),
                    &pincel,
                    largura,
                    &estilo,
                );
                let arco = caminho(d2d, |sink| {
                    sink.BeginFigure(leva((5.5, 11.0)), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: leva((18.5, 11.0)),
                        size: D2D_SIZE_F {
                            width: 6.5 * e,
                            height: 6.5 * e,
                        },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    Ok(())
                })?;
                dc.DrawGeometry(&arco, &pincel, largura, &estilo);
            }
            Traco::Alerta => dc.DrawEllipse(&circulo(12.0, 12.0, 9.0), &pincel, largura, None),
            Traco::Mais => {
                for x in [5.0, 12.0, 19.0] {
                    dc.FillEllipse(&circulo(x, 12.0, 1.9), &pincel);
                }
            }
            Traco::Pausar => {
                for x in [7.0, 13.6] {
                    dc.FillRoundedRectangle(&caixa(x, 5.5, 3.4, 13.0, 1.2), &pincel);
                }
            }
            Traco::Parar => {
                dc.FillRoundedRectangle(&caixa(0.0, 0.0, GRADE, GRADE, GRADE * 0.26), &pincel);
            }
            Traco::Tocar => {
                let g = caminho(d2d, |sink| {
                    linha_quebrada(
                        sink,
                        &[(8.4, 6.4), (18.0, 12.0), (8.4, 17.6)],
                        leva,
                        D2D1_FIGURE_BEGIN_FILLED,
                        D2D1_FIGURE_END_CLOSED,
                    );
                    Ok(())
                })?;
                dc.FillGeometry(&g, &pincel, None);
                dc.DrawGeometry(&g, &pincel, 2.4 * e, &estilo);
            }
            Traco::Enviar | Traco::Ok | Traco::Fechar | Traco::Seta | Traco::Volta => {}
        }
        if !traco.linhas().is_empty() {
            let g = caminho(d2d, |sink| {
                for linha in traco.linhas() {
                    linha_quebrada(
                        sink,
                        linha,
                        leva,
                        D2D1_FIGURE_BEGIN_HOLLOW,
                        D2D1_FIGURE_END_OPEN,
                    );
                }
                Ok(())
            })?;
            dc.DrawGeometry(&g, &pincel, largura, &estilo);
        }
    }
    Ok(())
}

/// Desenha o cursor do símbolo num quadro de lado `tamanho` com o meio em `(cx, cy)`.
pub fn desenhar_simbolo(
    dc: &ID2D1DeviceContext,
    d2d: &ID2D1Factory1,
    (cx, cy): (f32, f32),
    tamanho: f32,
    cor: D2D1_COLOR_F,
) -> Result<(), Error> {
    let e = tamanho / CONTORNO_LADO;
    let g = caminho(d2d, |sink| {
        linha_quebrada(
            sink,
            &CONTORNO,
            |(x, y)| Vector2 {
                x: cx + (x - CONTORNO_CENTRO.0) * e,
                y: cy + (y - CONTORNO_CENTRO.1) * e,
            },
            D2D1_FIGURE_BEGIN_FILLED,
            D2D1_FIGURE_END_CLOSED,
        );
        Ok(())
    })?;
    let estilo = estilo_redondo(d2d)?;
    // SAFETY: `dc` está entre `BeginDraw` e `EndDraw`.
    unsafe {
        let pincel = dc.CreateSolidColorBrush(&cor, None)?;
        dc.FillGeometry(&g, &pincel, None);
        dc.DrawGeometry(&g, &pincel, CONTORNO_TRACO * e, &estilo);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icones_cabem_na_grade() {
        for &t in Traco::TODOS {
            for (x, y) in t.linhas().iter().flat_map(|l| l.iter()) {
                assert!(
                    (2.0..=22.0).contains(x) && (2.0..=22.0).contains(y),
                    "{t:?}"
                );
            }
        }
        let meia = CONTORNO_LADO / 2.0 - CONTORNO_TRACO / 2.0;
        for (x, y) in CONTORNO {
            assert!((x - CONTORNO_CENTRO.0).abs() <= meia && (y - CONTORNO_CENTRO.1).abs() <= meia);
        }
    }
}
