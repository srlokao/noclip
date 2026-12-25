use std::{cell::RefCell, collections::HashMap};

use noclip_core::{contrato::Phase, texto::nfc, unicode_tabela::is_printable};
use windows::{
    Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_TEXT_METRICS, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    },
    core::{Error, w},
};

/// Medidor de largura de texto em pixels físicos, com `px` já escalado (igual a `_font(px, semibold).getlength`).
pub trait Medidor {
    fn largura(&self, texto: &str, px: f32, semibold: bool) -> f32;
}

/// Limite padrão de caracteres ao separar parágrafos (igual a `_paragraphs` em `ilha.py`).
pub const LIMITE_PARAGRAFOS: usize = 2000;

/// Degraus de largura lógica da vista trabalhando (igual a `_STEPS_W` em `ilha.py`).
pub const DEGRAUS_LARGURA: [i32; 3] = [300, 360, 420];

/// Altura lógica fixa da linha principal da cápsula (`ROW = 2 * RADIUS` em `ilha.py`).
pub const ALTURA_LINHA_LOGICA: i32 = 52;

/// Limite padrão de caracteres de uma linha (igual a `_clean` em `ilha.py`).
pub const LIMITE_LIMPEZA: usize = 600;

/// Uma linha só: NFC, sem controles e com espaços simples (igual a `_clean`).
pub fn limpar_texto(texto: &str, limite: usize) -> String {
    let limpo: String = nfc(texto)
        .chars()
        .take(limite)
        .map(|c| if is_printable(c) { c } else { ' ' })
        .collect();
    limpo.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Texto exibido na vista trabalhando quando o texto vem vazio (igual a `_working_text`).
pub fn texto_trabalhando(texto: &str, fase: Phase) -> String {
    let limpo = limpar_texto(texto, LIMITE_LIMPEZA);
    if !limpo.is_empty() {
        return limpo;
    }
    if fase == Phase::Pausado {
        "Pausado".to_owned()
    } else {
        "Pensando…".to_owned()
    }
}

/// Maior prefixo (em caracteres) que cabe com `sufixo` em `largura_max`, usando busca binária.
pub fn prefixo_que_cabe(
    texto: &str,
    largura_max: f32,
    sufixo: &str,
    medir: impl Fn(&str) -> f32,
) -> usize {
    let indices: Vec<usize> = texto.char_indices().map(|(i, _)| i).collect();
    let total = indices.len();
    let mut low = 0usize;
    let mut high = total;
    let mut buf = String::with_capacity(texto.len() + sufixo.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        let corte = if mid == total {
            texto.len()
        } else {
            indices[mid]
        };
        buf.clear();
        buf.push_str(texto[..corte].trim_end());
        buf.push_str(sufixo);
        if medir(&buf) <= largura_max {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    low
}

/// Encurta `texto` com `"…"` quando passa de `largura_max` (igual a `_ellipsize` em `ilha.py`).
pub fn elipsizar_com(texto: &str, largura_max: f32, medir: impl Fn(&str) -> f32) -> String {
    if largura_max <= 0.0 {
        return "…".to_owned();
    }
    if medir(texto) <= largura_max {
        return texto.to_owned();
    }
    let n = prefixo_que_cabe(texto, largura_max, "…", medir);
    let corte = texto
        .char_indices()
        .nth(n)
        .map_or(texto.len(), |(idx, _)| idx);
    let mut out = texto[..corte].trim_end().to_owned();
    out.push('…');
    out
}

/// Cria um `IDWriteTextFormat` em `Segoe UI` no tamanho em pixels físicos informado.
pub fn criar_formato_texto(
    dwrite: &IDWriteFactory,
    px: f32,
    semibold: bool,
) -> Result<IDWriteTextFormat, Error> {
    let peso = if semibold {
        DWRITE_FONT_WEIGHT_SEMI_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    // SAFETY: `dwrite` é válido e as strings literais são UTF-16 terminadas em NUL.
    let fmt = unsafe {
        dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            peso,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            px.max(1.0),
            w!("pt-BR"),
        )
    }?;
    // SAFETY: configura não quebrar linha no formato recém-criado.
    unsafe {
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
    }
    Ok(fmt)
}

/// Cria um `IDWriteTextFormat` em `Segoe UI` com quebra de linha automática (e opcionalmente centralizado).
pub fn criar_formato_texto_quebrado(
    dwrite: &IDWriteFactory,
    px: f32,
    semibold: bool,
    centralizado: bool,
) -> Result<IDWriteTextFormat, Error> {
    let fmt = criar_formato_texto(dwrite, px, semibold)?;
    // SAFETY: ajusta quebra de linha e alinhamento no formato recém-criado.
    unsafe {
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        if centralizado {
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        }
    }
    Ok(fmt)
}

/// Cria um `IDWriteTextLayout` de linha única e retorna também suas métricas.
pub fn criar_layout_texto(
    dwrite: &IDWriteFactory,
    formato: &IDWriteTextFormat,
    texto: &str,
    largura_max: f32,
    altura_max: f32,
) -> Result<(IDWriteTextLayout, DWRITE_TEXT_METRICS), Error> {
    let utf16: Vec<u16> = texto.encode_utf16().collect();
    // SAFETY: `dwrite`, `formato` e o slice `utf16` são válidos durante a chamada.
    let layout = unsafe {
        dwrite.CreateTextLayout(&utf16, formato, largura_max.max(1.0), altura_max.max(1.0))
    }?;
    let mut metricas = DWRITE_TEXT_METRICS::default();
    // SAFETY: `layout` é válido e `GetMetrics` preenche a struct de saída.
    unsafe { layout.GetMetrics(&mut metricas) }?;
    Ok((layout, metricas))
}

/// Mede a largura em pixels físicos de `texto` usando DirectWrite.
pub fn medir_largura_dwrite(
    dwrite: &IDWriteFactory,
    formato: &IDWriteTextFormat,
    texto: &str,
) -> f32 {
    if texto.is_empty() {
        return 0.0;
    }
    match criar_layout_texto(dwrite, formato, texto, 10_000.0, 200.0) {
        Ok((_, m)) => m.widthIncludingTrailingWhitespace,
        Err(_) => 0.0,
    }
}

/// Encurta `texto` com `"…"` usando medição real do DirectWrite.
pub fn elipsizar_dwrite(
    dwrite: &IDWriteFactory,
    formato: &IDWriteTextFormat,
    texto: &str,
    largura_max: f32,
) -> String {
    elipsizar_com(texto, largura_max, |s| {
        medir_largura_dwrite(dwrite, formato, s)
    })
}

/// Separa `texto` em parágrafos limpos e não vazios (igual a `_paragraphs` em `ilha.py`).
pub fn paragrafos(texto: &str, limite: usize) -> Vec<String> {
    let normalizado: String = nfc(texto).chars().take(limite).collect();
    normalizado
        .replace("\r\n", "\n")
        .split('\n')
        .map(|linha| limpar_texto(linha, limite))
        .filter(|p| !p.is_empty())
        .collect()
}

/// Quebra `texto` em até `max_linhas` linhas dentro de `largura_max`; palavra gigante é cortada
/// e sobra vira `"…"` (igual a `_wrap` em `ilha.py`).
pub fn quebrar_linhas(
    texto: &str,
    largura_max: f32,
    max_linhas: usize,
    medir: impl Fn(&str) -> f32,
) -> Vec<String> {
    let mut linhas: Vec<String> = Vec::new();
    for paragrafo in paragrafos(texto, LIMITE_PARAGRAFOS) {
        let mut palavras: std::collections::VecDeque<String> =
            paragrafo.split(' ').map(str::to_owned).collect();
        let mut linha = String::new();
        while let Some(palavra) = palavras.front() {
            let candidato = if linha.is_empty() {
                palavra.clone()
            } else {
                format!("{linha} {palavra}")
            };
            if medir(&candidato) <= largura_max {
                linha = candidato;
                palavras.pop_front();
                continue;
            }
            if !linha.is_empty() {
                linhas.push(std::mem::take(&mut linha));
            } else {
                let corte_chars = prefixo_que_cabe(palavra, largura_max, "", &medir).max(1);
                let byte_idx = palavra
                    .char_indices()
                    .nth(corte_chars)
                    .map_or(palavra.len(), |(idx, _)| idx);
                linhas.push(palavra[..byte_idx].to_owned());
                let resto = palavra[byte_idx..].to_owned();
                palavras.pop_front();
                if !resto.is_empty() {
                    palavras.push_front(resto);
                }
            }
        }
        if !linha.is_empty() {
            linhas.push(linha);
        }
    }
    if linhas.len() > max_linhas {
        linhas.truncate(max_linhas);
        if let Some(ultima) = linhas.last_mut() {
            let n = prefixo_que_cabe(ultima, largura_max, "…", &medir);
            let corte = ultima
                .char_indices()
                .nth(n)
                .map_or(ultima.len(), |(idx, _)| idx);
            let mut truncada = ultima[..corte].trim_end().to_owned();
            truncada.push('…');
            *ultima = truncada;
        }
    }
    linhas
}

/// Implementação de `Medidor` apoiada em DirectWrite, reutilizando os formatos já criados.
pub struct MedidorDirectWrite {
    dwrite: IDWriteFactory,
    formatos: RefCell<HashMap<(u32, bool), IDWriteTextFormat>>,
}

impl MedidorDirectWrite {
    pub fn new(dwrite: IDWriteFactory) -> Self {
        Self {
            dwrite,
            formatos: RefCell::new(HashMap::new()),
        }
    }

    /// Cria um medidor com uma `IDWriteFactory` compartilhada do Windows.
    pub fn criar() -> Result<Self, Error> {
        // SAFETY: cria factory DirectWrite compartilhada sem parâmetros extras.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        Ok(Self::new(dwrite))
    }

    fn formato(&self, px: f32, semibold: bool) -> Result<IDWriteTextFormat, Error> {
        let chave = (px.to_bits(), semibold);
        if let Some(fmt) = self.formatos.borrow().get(&chave) {
            return Ok(fmt.clone());
        }
        let fmt = criar_formato_texto(&self.dwrite, px, semibold)?;
        self.formatos.borrow_mut().insert(chave, fmt.clone());
        Ok(fmt)
    }
}

impl Medidor for MedidorDirectWrite {
    fn largura(&self, texto: &str, px: f32, semibold: bool) -> f32 {
        if texto.is_empty() {
            return 0.0;
        }
        match self.formato(px, semibold) {
            Ok(fmt) => medir_largura_dwrite(&self.dwrite, &fmt, texto),
            Err(_) => 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limpar_texto_colapsa_espacos_e_controles() {
        assert_eq!(
            limpar_texto("  Abrindo\t\no   YouTube  ", 600),
            "Abrindo o YouTube"
        );
        assert_eq!(limpar_texto("abcdef", 3), "abc");
        assert_eq!(
            limpar_texto("cafe\u{301}\u{200B}\u{202E}bom", 600),
            "café bom"
        );
    }

    #[test]
    fn texto_trabalhando_usa_padrao_quando_vazio() {
        assert_eq!(texto_trabalhando("   ", Phase::Pensando), "Pensando…");
        assert_eq!(texto_trabalhando("", Phase::Pausado), "Pausado");
        assert_eq!(texto_trabalhando("Abrindo", Phase::Agindo), "Abrindo");
    }

    #[test]
    fn elipsizar_mantem_curto_e_corta_longo_com_reticencias() {
        let medir = |s: &str| s.chars().count() as f32 * 8.0;
        assert_eq!(elipsizar_com("Curto", 80.0, medir), "Curto");
        // 80 px / 8 px = 10 chars (9 + "…"), com trim_end antes da reticência.
        let longo = "Pesquisando lo-fi no YouTube agora";
        let res = elipsizar_com(longo, 80.0, medir);
        assert!(res.ends_with('…'));
        assert!(medir(&res) <= 80.0);
        assert_eq!(res, "Pesquisan…");
    }

    #[test]
    fn elipsizar_nao_deixa_espaco_antes_da_reticencia() {
        let medir = |s: &str| s.chars().count() as f32 * 10.0;
        // "Abrindo o" = 9 chars, corte em 8 chars = "Abrindo " -> trim_end = "Abrindo…"
        assert_eq!(elipsizar_com("Abrindo o YouTube", 90.0, medir), "Abrindo…");
    }
}
