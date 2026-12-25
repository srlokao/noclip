use std::f64::consts::PI;

use windows::{
    Foundation::{
        IReference,
        Numerics::{Vector2, Vector3},
        TimeSpan,
    },
    UI::Composition::{AnimationIterationBehavior, CompositionObject, Compositor, Visual},
    core::{Error, h},
};

/// Período padrão das molas em segundos (igual a `ilha.py`).
pub const MOLA_RESPONSE_PADRAO: f64 = 0.34;
/// Razão de amortecimento padrão das molas (igual a `ilha.py`).
pub const MOLA_DAMPING_PADRAO: f64 = 0.86;

/// Período das molas da ilha, em segundos.
pub const MOLA_TAMANHO_RESPONSE: f64 = 0.40;
/// Amortecimento da mola da largura: passa um pouco e volta.
pub const MOLA_LARGURA_DAMPING: f32 = 0.74;
/// Amortecimento da mola da altura.
pub const MOLA_ALTURA_DAMPING: f32 = 0.74;

pub fn clamp01(p: f64) -> f64 {
    p.clamp(0.0, 1.0)
}

pub fn ease_out(p: f64) -> f64 {
    let q = 1.0 - clamp01(p);
    1.0 - q * q * q
}

pub fn ease_in_out(p: f64) -> f64 {
    let p = clamp01(p);
    if p < 0.5 {
        4.0 * p * p * p
    } else {
        let q = -2.0 * p + 2.0;
        1.0 - (q * q * q) / 2.0
    }
}

pub fn shake(p: f64, amplitude: f64) -> f64 {
    let p = clamp01(p);
    amplitude * (1.0 - p) * (p * PI * 5.0).sin()
}

/// Mola amortecida resolvida de forma analítica, idêntica à `Spring` de `ilha.py`.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f64,
    pub target: f64,
    pub velocity: f64,
    pub omega: f64,
    pub zeta: f64,
}

impl Spring {
    pub fn new(value: f64, response: f64, damping: f64) -> Self {
        Self {
            value,
            target: value,
            velocity: 0.0,
            omega: 2.0 * PI / response,
            zeta: damping.clamp(0.05, 1.0),
        }
    }

    pub fn padrao(value: f64) -> Self {
        Self::new(value, MOLA_RESPONSE_PADRAO, MOLA_DAMPING_PADRAO)
    }

    pub fn settled(&self) -> bool {
        (self.target - self.value).abs() < 0.12 && self.velocity.abs() < 2.0
    }

    pub fn step(&mut self, dt: f64) -> f64 {
        if dt > 0.0 && !self.settled() {
            let w = self.omega;
            let z = self.zeta;
            let mut x = self.value - self.target;
            let mut v = self.velocity;
            if z < 1.0 {
                let wd = w * (1.0 - z * z).sqrt();
                let a = z * w;
                let b = (v + a * x) / wd;
                let decay = (-a * dt).exp();
                let c = (wd * dt).cos();
                let s = (wd * dt).sin();
                let nx = decay * (x * c + b * s);
                let nv = decay * (v * c - (a * b + x * wd) * s);
                x = nx;
                v = nv;
            } else {
                let b = v + w * x;
                let decay = (-w * dt).exp();
                x = (x + b * dt) * decay;
                v = (v - w * b * dt) * decay;
            }
            self.value = self.target + x;
            self.velocity = v;
        }
        if self.settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
        self.value
    }
}

/// Converte segundos para `TimeSpan` do WinRT (unidades de 100 ns).
pub fn timespan_segundos(segundos: f64) -> TimeSpan {
    TimeSpan {
        duration: (segundos.max(0.0) * 10_000_000.0).round() as i64,
    }
}

/// Leva `Size` até `destino` com uma mola por eixo, a partir de onde o visual estiver.
///
/// Os dois eixos passam um pouco do lugar e voltam.
pub fn animar_mola_tamanho(
    compositor: &Compositor,
    visual: &Visual,
    destino: Vector2,
) -> Result<(), Error> {
    for (eixo, valor, damping) in [
        (h!("Size.X"), destino.x, MOLA_LARGURA_DAMPING),
        (h!("Size.Y"), destino.y, MOLA_ALTURA_DAMPING),
    ] {
        let mola = compositor.CreateSpringScalarAnimation()?;
        let fim: IReference<f32> = IReference::from(valor);
        mola.SetFinalValue(&fim)?;
        // No compositor o período vale o `response` de `ilha.Spring` dividido por 2π; sem
        // dividir, a mola leva mais de um segundo e meio para assentar.
        mola.SetPeriod(timespan_segundos(MOLA_TAMANHO_RESPONSE / (2.0 * PI)))?;
        mola.SetDampingRatio(damping)?;
        visual.StartAnimation(eixo, &mola)?;
    }
    Ok(())
}

/// Inicia animação de mola em `Offset` (Vector3) no compositor.
pub fn animar_mola_offset(
    compositor: &Compositor,
    visual: &Visual,
    destino: Vector3,
    response: f64,
    damping: f32,
) -> Result<(), Error> {
    let mola = compositor.CreateSpringVector3Animation()?;
    let final_ref: IReference<Vector3> = IReference::from(destino);
    mola.SetFinalValue(&final_ref)?;
    // No compositor o período vale o `response` de `ilha.Spring` dividido por 2π; sem dividir,
    // a mola leva mais de um segundo e meio para assentar.
    mola.SetPeriod(timespan_segundos(response / (2.0 * PI)))?;
    mola.SetDampingRatio(damping.clamp(0.05, 1.0))?;
    visual.StartAnimation(h!("Offset"), &mola)
}

/// Inicia rotação contínua (0° → 360°) em `RotationAngleInDegrees` no compositor.
pub fn animar_rotacao_continua(
    compositor: &Compositor,
    visual: &Visual,
    periodo_s: f64,
) -> Result<(), Error> {
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let linear = compositor.CreateLinearEasingFunction()?;
    anim.InsertKeyFrameWithEasingFunction(0.0, 0.0, &linear)?;
    anim.InsertKeyFrameWithEasingFunction(1.0, 360.0, &linear)?;
    anim.SetDuration(timespan_segundos(periodo_s))?;
    anim.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    visual.StartAnimation(h!("RotationAngleInDegrees"), &anim)
}

/// A cópia de cor do símbolo salta de um lado para o outro, aos trancos, e encaixa.
///
/// `um` é o tamanho em pixels de uma unidade da grade da marca, e `lugar`, onde a cópia descansa
/// nela. O deslocamento é contado a partir desse descanso.
pub fn animar_glitch(
    compositor: &Compositor,
    visual: &Visual,
    um: f32,
    lugar: f32,
) -> Result<(), Error> {
    const DURACAO_S: f64 = 0.38;
    const PULOS: [(f32, f32); 4] = [(0.0, 300.0), (0.4, -120.0), (0.7, 190.0), (1.0, 86.0)];
    const TRANCOS: u8 = 4;
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let linear = compositor.CreateLinearEasingFunction()?;
    let por = |p: f32, x: f32| anim.InsertKeyFrameWithEasingFunction(p, (x - lugar) * um, &linear);
    for par in PULOS.windows(2) {
        let ((p0, x0), (p1, x1)) = (par[0], par[1]);
        for i in 0..TRANCOS {
            let (a, b) = (f32::from(i), f32::from(i + 1));
            let n = f32::from(TRANCOS);
            let x = x0 + (x1 - x0) * a / n;
            // Dois quadros-chave por tranco: parado, e só então o salto.
            por(p0 + (p1 - p0) * a / n, x)?;
            por(p0 + (p1 - p0) * b / n - 0.001, x)?;
        }
    }
    por(1.0, lugar)?;
    anim.SetDuration(timespan_segundos(DURACAO_S))?;
    visual.StartAnimation(h!("Offset.X"), &anim)
}

/// Leva `Scale` de `de` até o tamanho normal com uma mola.
pub fn animar_escala(
    compositor: &Compositor,
    visual: &Visual,
    de: Vector2,
    response: f64,
    damping: f32,
    atraso_s: f64,
) -> Result<(), Error> {
    for (eixo, inicio) in [(h!("Scale.X"), de.x), (h!("Scale.Y"), de.y)] {
        let mola = compositor.CreateSpringScalarAnimation()?;
        let (inicio, fim): (IReference<f32>, IReference<f32>) =
            (IReference::from(inicio), IReference::from(1.0f32));
        mola.SetInitialValue(&inicio)?;
        mola.SetFinalValue(&fim)?;
        mola.SetPeriod(timespan_segundos(response / (2.0 * PI)))?;
        mola.SetDampingRatio(damping)?;
        if atraso_s > 0.0 {
            mola.SetDelayTime(timespan_segundos(atraso_s))?;
        }
        visual.StartAnimation(eixo, &mola)?;
    }
    Ok(())
}

/// Leva `propriedade` de onde ela estiver até `para`, sem salto.
pub fn animar_para(
    compositor: &Compositor,
    objeto: &CompositionObject,
    propriedade: &windows::core::HSTRING,
    para: f32,
    duracao_s: f64,
) -> Result<(), Error> {
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let curva = compositor.CreateCubicBezierEasingFunction(
        Vector2 { x: 0.25, y: 0.1 },
        Vector2 { x: 0.25, y: 1.0 },
    )?;
    anim.InsertKeyFrameWithEasingFunction(1.0, para, &curva)?;
    anim.SetDuration(timespan_segundos(duracao_s))?;
    objeto.StartAnimation(propriedade, &anim)
}

/// Anima `Opacity` com curva ease-out cúbica (`1 - (1 - p)^3`).
pub fn animar_opacidade(
    compositor: &Compositor,
    visual: &Visual,
    de: f32,
    para: f32,
    duracao_s: f64,
    atraso_s: f64,
) -> Result<(), Error> {
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let curva = compositor.CreateCubicBezierEasingFunction(
        Vector2 {
            x: 1.0 / 3.0,
            y: 1.0,
        },
        Vector2 {
            x: 2.0 / 3.0,
            y: 1.0,
        },
    )?;
    anim.InsertKeyFrame(0.0, de)?;
    anim.InsertKeyFrameWithEasingFunction(1.0, para, &curva)?;
    anim.SetDuration(timespan_segundos(duracao_s))?;
    if atraso_s > 0.0 {
        anim.SetDelayTime(timespan_segundos(atraso_s))?;
    }
    visual.StartAnimation(h!("Opacity"), &anim)
}

/// Anima `Offset.Y` com curva ease-out cúbica (subida de texto).
pub fn animar_offset_y(
    compositor: &Compositor,
    visual: &Visual,
    de: f32,
    para: f32,
    duracao_s: f64,
    atraso_s: f64,
) -> Result<(), Error> {
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let curva = compositor.CreateCubicBezierEasingFunction(
        Vector2 {
            x: 1.0 / 3.0,
            y: 1.0,
        },
        Vector2 {
            x: 2.0 / 3.0,
            y: 1.0,
        },
    )?;
    anim.InsertKeyFrame(0.0, de)?;
    anim.InsertKeyFrameWithEasingFunction(1.0, para, &curva)?;
    anim.SetDuration(timespan_segundos(duracao_s))?;
    if atraso_s > 0.0 {
        anim.SetDelayTime(timespan_segundos(atraso_s))?;
    }
    visual.StartAnimation(h!("Offset.Y"), &anim)
}

/// Anima deslocamento linear contínuo em `Offset.X` (a luz que passa pelo texto).
pub fn animar_fluxo_x(
    compositor: &Compositor,
    objeto: &CompositionObject,
    de: f32,
    para: f32,
    periodo_s: f64,
) -> Result<(), Error> {
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let linear = compositor.CreateLinearEasingFunction()?;
    anim.InsertKeyFrameWithEasingFunction(0.0, de, &linear)?;
    anim.InsertKeyFrameWithEasingFunction(1.0, para, &linear)?;
    anim.SetDuration(timespan_segundos(periodo_s))?;
    anim.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    objeto.StartAnimation(h!("Offset.X"), &anim)
}

/// Anima `propriedade` seguindo `f(p)`, com `p` de 0 a 1 no tempo, em amostras ligadas por retas.
pub fn animar_curva(
    compositor: &Compositor,
    objeto: &CompositionObject,
    propriedade: &windows::core::HSTRING,
    duracao_s: f64,
    f: impl Fn(f64) -> f32,
) -> Result<(), Error> {
    const AMOSTRAS: u16 = 33;
    let anim = compositor.CreateScalarKeyFrameAnimation()?;
    let linear = compositor.CreateLinearEasingFunction()?;
    for i in 0..=AMOSTRAS {
        let p = f32::from(i) / f32::from(AMOSTRAS);
        anim.InsertKeyFrameWithEasingFunction(p, f(f64::from(p)), &linear)?;
    }
    anim.SetDuration(timespan_segundos(duracao_s))?;
    objeto.StartAnimation(propriedade, &anim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_assenta_no_alvo_e_bate_com_formula_analitica() {
        let mut s = Spring::padrao(300.0);
        s.target = 420.0;
        assert!(!s.settled());
        let v1 = s.step(0.05);
        assert!(v1 > 300.0 && v1 < 420.0);
        for _ in 0..100 {
            s.step(0.016);
        }
        assert!(s.settled());
        assert_eq!(s.value, 420.0);
        assert_eq!(s.velocity, 0.0);
    }

    #[test]
    fn spring_criticamente_amortecida_tambem_assenta() {
        let mut s = Spring::new(0.0, 0.34, 1.0);
        s.target = 100.0;
        let v = s.step(0.1);
        assert!(v > 0.0 && v <= 100.0);
        for _ in 0..80 {
            s.step(0.02);
        }
        assert!(s.settled());
        assert_eq!(s.value, 100.0);
    }

    #[test]
    fn curvas_respeitam_extremos() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert!(ease_out(0.5) > 0.5);
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(0.5), 0.5);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert_eq!(shake(0.0, 7.0), 0.0);
        assert_eq!(shake(1.0, 7.0), 0.0);
    }
}
