//! Formas da ilha calculadas na CPU: raio dos cantos, sombra e as orelhas que a ligam ao topo.

/// Raio das orelhas: a curva para fora entre a ilha e o topo da tela.
pub const ORELHA: f32 = 11.0;

const SOMBRA_SIGMA: f32 = 17.0;
/// A sombra começa para dentro da ilha e desce um pouco.
const SOMBRA_RECUO: f32 = 12.0;
const SOMBRA_DESCE: f32 = 14.0;
const SOMBRA_ALFA: f32 = 0.55;
/// Quanto a sombra passa da ilha, de cada lado e embaixo.
pub const SOMBRA_LADO: f32 = 3.0 * SOMBRA_SIGMA - SOMBRA_RECUO;
pub const SOMBRA_BAIXO: f32 = SOMBRA_LADO + SOMBRA_DESCE;
/// Pixels lógicos por ponto da imagem da sombra: ela é toda desfocada, então sobra detalhe.
const SOMBRA_PASSO: f32 = 2.0;

/// Raio lógico dos cantos de baixo: pílula até a altura de uma linha e um pouco mais nos cartões.
pub fn raio_forma(altura: f32) -> f32 {
    let h = altura.max(0.0);
    (26.0 + 2.0 * ((h - 58.0) / 80.0).clamp(0.0, 1.0)).min(h * 0.5)
}

/// Sombra de uma ilha do tamanho lógico dado, em BGRA pré-multiplicado. Cobre a ilha mais
/// [`SOMBRA_LADO`] de cada lado e [`SOMBRA_BAIXO`] embaixo. Devolve largura e altura em pontos.
pub fn gerar_sombra(largura: f32, altura: f32) -> (u32, u32, Vec<u8>) {
    let pontos = |v: f32| (v / SOMBRA_PASSO).ceil().max(1.0) as usize;
    let (w, h) = (
        pontos(largura + 2.0 * SOMBRA_LADO),
        pontos(altura + SOMBRA_BAIXO),
    );
    // Uma caixa desfocada é o produto de dois perfis, um por eixo.
    let perfil = |n: usize, total: f32, inicio: f32, fim: f32| -> Vec<f32> {
        (0..n)
            .map(|i| {
                let v = (i as f32 + 0.5) * total / n as f32;
                gauss_cdf((v - inicio) / SOMBRA_SIGMA) - gauss_cdf((v - fim) / SOMBRA_SIGMA)
            })
            .collect()
    };
    let colunas = perfil(
        w,
        largura + 2.0 * SOMBRA_LADO,
        SOMBRA_LADO + SOMBRA_RECUO,
        SOMBRA_LADO + largura - SOMBRA_RECUO,
    );
    let linhas = perfil(
        h,
        altura + SOMBRA_BAIXO,
        SOMBRA_RECUO + SOMBRA_DESCE,
        altura - SOMBRA_RECUO + SOMBRA_DESCE,
    );
    let mut bgra = vec![0u8; w * h * 4];
    for (y, l) in linhas.iter().enumerate() {
        for (x, c) in colunas.iter().enumerate() {
            let a = SOMBRA_ALFA * (l * c).max(0.0);
            bgra[(y * w + x) * 4 + 3] = (a * 255.0).round() as u8;
        }
    }
    (w as u32, h as u32, bgra)
}

/// Orelha preta de `lado` pixels físicos. A da esquerda tem o canto cheio em cima, à direita.
pub fn gerar_orelha(lado: u32, esquerda: bool) -> Vec<u8> {
    let n = lado as usize;
    let r = lado as f32;
    let mut bgra = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let dx = if esquerda {
                x as f32
            } else {
                r - x as f32 - 1.0
            } + 0.5;
            let dy = r - (y as f32 + 0.5);
            let fora = (dx * dx + dy * dy).sqrt() - r + 0.5;
            bgra[(y * n + x) * 4 + 3] = (fora.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    bgra
}

/// Aproximação de Abramowitz e Stegun (erro menor que 1,5e-7).
fn gauss_cdf(x: f32) -> f32 {
    let z = x.abs() * std::f32::consts::FRAC_1_SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * z);
    let poly = t
        * (0.254_829_6
            + t * (-0.284_496_72 + t * (1.421_413_8 + t * (-1.453_152_1 + t * 1.061_405_4))));
    let erfc_z = poly * (-z * z).exp();
    if x >= 0.0 {
        1.0 - 0.5 * erfc_z
    } else {
        0.5 * erfc_z
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raio_segue_o_desenho() {
        for (altura, raio) in [
            (28.0, 14.0),
            (42.0, 21.0),
            (58.0, 26.0),
            (138.0, 28.0),
            (336.0, 28.0),
        ] {
            assert_eq!(raio_forma(altura), raio, "{altura}");
        }
        assert_eq!(raio_forma(-3.0), 0.0);
    }

    #[test]
    fn sombra_escurece_embaixo_e_some_na_borda() {
        let (w, h, bgra) = gerar_sombra(384.0, 138.0);
        let alfa = |x: u32, y: u32| bgra[((y * w + x) * 4 + 3) as usize];
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        // Logo abaixo do meio da ilha.
        let baixo = (142.0 / SOMBRA_PASSO) as u32;
        assert!(alfa(w / 2, baixo) > 50, "{}", alfa(w / 2, baixo));
        for (x, y) in [(0, baixo), (w - 1, baixo), (w / 2, h - 1)] {
            assert!(alfa(x, y) <= 1);
        }
        for (x, y) in [(3, 7), (40, 60)] {
            assert_eq!(alfa(x, y), alfa(w - 1 - x, y), "simétrica");
        }
        // A pílula parada quase não faz sombra.
        let (_, _, pequena) = gerar_sombra(78.0, 28.0);
        assert!(pequena.iter().max().is_some_and(|&a| a < 20));
    }

    #[test]
    fn orelha_e_cheia_so_no_canto_de_cima_junto_da_ilha() {
        let n = 11u32;
        for esquerda in [true, false] {
            let bgra = gerar_orelha(n, esquerda);
            let alfa = |x: u32, y: u32| bgra[((y * n + x) * 4 + 3) as usize];
            let (junto, longe) = if esquerda { (n - 1, 0) } else { (0, n - 1) };
            assert_eq!(alfa(junto, 0), 255);
            assert_eq!(alfa(longe, n - 1), 0);
            assert!(bgra.chunks(4).all(|p| p[..3] == [0, 0, 0]));
        }
        assert_ne!(gerar_orelha(n, true), gerar_orelha(n, false));
    }
}
