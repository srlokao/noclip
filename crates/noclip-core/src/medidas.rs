//! Métricas sanitizadas e seguras entre threads (`Metrics` do Python).
//! Etapas e contadores aceitam apenas `&'static str`, impedindo que texto da pessoa seja gravado.

use std::collections::VecDeque;
use std::sync::Mutex;

/// Máximo de amostras mantidas por etapa (igual a `Metrics._MAX_SAMPLES_PER_STAGE`).
pub const MAX_AMOSTRAS_POR_ETAPA: usize = 4096;

/// Resumo estatístico de uma etapa medida em milissegundos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResumoEtapa {
    pub contagem: usize,
    pub mediana_ms: f64,
    pub p95_ms: f64,
}

/// Fotografia consistente das métricas acumuladas.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResumoMedidas {
    pub etapas: Vec<(&'static str, ResumoEtapa)>,
    pub contadores: Vec<(&'static str, i64)>,
    pub motivo_ia: Option<&'static str>,
}

#[derive(Debug, Default)]
struct EstadoMedidas {
    etapas: Vec<(&'static str, VecDeque<f64>)>,
    contadores: Vec<(&'static str, i64)>,
    motivo_ia: Option<&'static str>,
}

/// Coletor de métricas seguro entre threads.
#[derive(Debug, Default)]
pub struct Medidas {
    estado: Mutex<EstadoMedidas>,
}

impl Medidas {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registra uma medição de latência em milissegundos para a `etapa`.
    pub fn record(&self, etapa: &'static str, ms: f64) {
        if etapa.is_empty() || !ms.is_finite() {
            return;
        }
        let val = ms.max(0.0);
        let mut guard = match self.estado.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some((_, amostras)) = guard.etapas.iter_mut().find(|(k, _)| *k == etapa) {
            if amostras.len() >= MAX_AMOSTRAS_POR_ETAPA {
                amostras.pop_front();
            }
            amostras.push_back(val);
        } else {
            let mut amostras = VecDeque::with_capacity(64);
            amostras.push_back(val);
            guard.etapas.push((etapa, amostras));
        }
    }

    /// Incrementa o contador `nome` em `n`.
    pub fn inc(&self, nome: &'static str, n: i64) {
        if nome.is_empty() {
            return;
        }
        let mut guard = match self.estado.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some((_, total)) = guard.contadores.iter_mut().find(|(k, _)| *k == nome) {
            *total = total.saturating_add(n);
        } else {
            guard.contadores.push((nome, n));
        }
    }

    /// Registra o último motivo técnico pelo qual a IA foi acionada (`gemini_reason`).
    pub fn motivo_ia(&self, motivo: &'static str) {
        let mut guard = match self.estado.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard.motivo_ia = if motivo.is_empty() {
            None
        } else {
            Some(motivo)
        };
    }

    /// Gera o resumo com mediana e p95 arredondados a 3 casas (igual a `Metrics.summary`).
    pub fn resumo(&self) -> ResumoMedidas {
        let guard = match self.estado.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut etapas = Vec::with_capacity(guard.etapas.len());
        for (nome, amostras) in &guard.etapas {
            if amostras.is_empty() {
                continue;
            }
            let mut ordenadas: Vec<f64> = amostras.iter().copied().collect();
            ordenadas.sort_by(f64::total_cmp);
            let contagem = ordenadas.len();
            let meio = contagem / 2;
            let mediana = if contagem % 2 == 1 {
                ordenadas[meio]
            } else {
                (ordenadas[meio - 1] + ordenadas[meio]) / 2.0
            };
            let p95_idx = ((0.95 * contagem as f64).ceil() as isize - 1)
                .clamp(0, (contagem - 1) as isize) as usize;
            let p95 = ordenadas[p95_idx];
            etapas.push((
                *nome,
                ResumoEtapa {
                    contagem,
                    mediana_ms: arredondar_3(mediana),
                    p95_ms: arredondar_3(p95),
                },
            ));
        }
        ResumoMedidas {
            etapas,
            contadores: guard.contadores.clone(),
            motivo_ia: guard.motivo_ia,
        }
    }
}

/// Arredondamento `round(x, 3)` com empate para o par, equivalente ao Python.
pub fn arredondar_3(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    // `format!("{x:.3}")` usa formatação decimal exata com arredondamento half-to-even.
    let s = format!("{x:.3}");
    let v = s.parse::<f64>().unwrap_or(x);
    if v == 0.0 { 0.0 } else { v }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn record_inc_e_motivo() {
        let m = Medidas::new();
        m.record("capture", 10.0);
        m.record("capture", 20.0);
        m.record("capture", 30.0);
        m.record("capture", -5.0); // vira 0.0
        m.record("capture", f64::NAN);
        m.record("capture", f64::INFINITY);
        m.record("", 12.0);
        m.inc("local_hit", 2);
        m.inc("local_hit", 3);
        m.inc("", 1);
        m.motivo_ia("complex");

        let r = m.resumo();
        assert_eq!(r.etapas.len(), 1);
        assert_eq!(r.etapas[0].0, "capture");
        assert_eq!(r.etapas[0].1.contagem, 4);
        assert_eq!(r.etapas[0].1.mediana_ms, 15.0);
        assert_eq!(r.etapas[0].1.p95_ms, 30.0);
        assert_eq!(r.contadores, vec![("local_hit", 5)]);
        assert_eq!(r.motivo_ia, Some("complex"));
    }

    #[test]
    fn limita_4096_amostras_por_etapa() {
        let m = Medidas::new();
        for i in 0..(MAX_AMOSTRAS_POR_ETAPA + 100) {
            m.record("act", i as f64);
        }
        let r = m.resumo();
        assert_eq!(r.etapas[0].1.contagem, MAX_AMOSTRAS_POR_ETAPA);
        // Primeiras 100 amostras (0..100) foram descartadas; intervalo é 100..4195.
        assert_eq!(r.etapas[0].1.mediana_ms, 2147.5);
    }

    #[test]
    fn seguro_entre_threads() {
        let m = Arc::new(Medidas::new());
        let mut handles = Vec::new();
        for _ in 0..4 {
            let mc = Arc::clone(&m);
            handles.push(thread::spawn(move || {
                for i in 1..=50 {
                    mc.record("uia", i as f64);
                    mc.inc("gemini_calls", 1);
                }
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let r = m.resumo();
        assert_eq!(r.etapas[0].1.contagem, 200);
        assert_eq!(r.contadores, vec![("gemini_calls", 200)]);
    }
}
