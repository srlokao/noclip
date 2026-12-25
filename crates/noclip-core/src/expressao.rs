//! Expressões regulares com o `\w` e o `\b` do Python.
//!
//! No Python `\w` é letra, número ou `_`. Nas crates `regex` e `fancy-regex` ele também aceita marcas
//! (o seletor invisível de emoji U+FE0F, as vogais do hindi), sinais como `‿` e letras de versões mais
//! novas do Unicode, e recusa números como `²` e `①`. Sem ajuste, "❤️pix" não teria borda antes de "pix"
//! e uma regra de segurança deixaria de valer.

use std::borrow::Cow;
use std::sync::LazyLock;

use fancy_regex::Regex as FancyRegex;
use regex::Regex;

use crate::unicode_tabela;

#[allow(clippy::expect_used)] // Expressão fixa: os testes a compilam.
static PALAVRA_DA_CRATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\w").expect("expressão fixa de palavra"));

/// O caractere que a crate classifica como o Python classifica `c`, com o mesmo tamanho em UTF-8.
/// `None` quando os dois já concordam.
fn substituto(c: char) -> Option<char> {
    if c.is_ascii() {
        return None;
    }
    let python = unicode_tabela::is_word_char(c);
    if python && c.is_alphabetic() {
        return None;
    }
    let mut espaco = [0u8; 4];
    if PALAVRA_DA_CRATE.is_match(c.encode_utf8(&mut espaco)) == python {
        return None;
    }
    Some(match (c.len_utf8(), python) {
        (2, true) => '\u{F1}',
        (2, false) => '\u{A1}',
        (3, true) => '\u{4E00}',
        (3, false) => '\u{FFFD}',
        (_, true) => '\u{20000}',
        (_, false) => '\u{1F600}',
    })
}

/// O texto pronto para uma expressão com `\w` ou `\b`. As posições em bytes são as do original.
pub fn neutro(texto: &str) -> Cow<'_, str> {
    if texto.is_ascii() || !texto.chars().any(|c| substituto(c).is_some()) {
        return Cow::Borrowed(texto);
    }
    Cow::Owned(texto.chars().map(|c| substituto(c).unwrap_or(c)).collect())
}

/// `regex::Regex` que lê `\w` e `\b` como o Python.
#[derive(Debug)]
pub struct Expressao(Regex);

impl Expressao {
    /// Compila o padrão.
    pub fn nova(padrao: &str) -> Result<Self, regex::Error> {
        Regex::new(padrao).map(Self)
    }

    /// Há casamento em algum ponto do texto?
    pub fn is_match(&self, texto: &str) -> bool {
        self.0.is_match(&neutro(texto))
    }

    /// O trecho original casado pelo grupo `n` no primeiro casamento.
    pub fn grupo<'t>(&self, texto: &'t str, n: usize) -> Option<&'t str> {
        let lido = neutro(texto);
        let faixa = self.0.captures(&lido)?.get(n)?.range();
        texto.get(faixa)
    }

    /// A expressão sem o ajuste, para padrões que não usam `\w` nem `\b`.
    pub fn crua(&self) -> &Regex {
        &self.0
    }
}

/// `fancy_regex::Regex` que lê `\w` e `\b` como o Python.
#[derive(Debug)]
pub struct ExpressaoFancy(FancyRegex);

impl ExpressaoFancy {
    /// Compila o padrão.
    pub fn nova(padrao: &str) -> Result<Self, Box<fancy_regex::Error>> {
        FancyRegex::new(padrao).map(Self).map_err(Box::new)
    }

    /// Há casamento? `na_duvida` responde quando a procura estoura o limite de retrocesso.
    pub fn casa_ou(&self, texto: &str, na_duvida: bool) -> bool {
        self.0.is_match(neutro(texto).as_ref()).unwrap_or(na_duvida)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn palavra_e_borda_iguais_ao_python_em_todo_o_unicode() {
        let palavra = Expressao::nova(r"\A\w\z").unwrap();
        let borda = Expressao::nova(r"\bpix\b").unwrap();
        let palavra_fancy = ExpressaoFancy::nova(r"\A(?!!)\w\z").unwrap();
        let borda_fancy = ExpressaoFancy::nova(r"(?<!!)\bpix\b(?![\w.])").unwrap();
        let mut trocados = 0usize;
        for c in ('\0'..=char::MAX).filter(|c| *c != '!') {
            let esperado = unicode_tabela::is_word_char(c);
            let so = c.to_string();
            let lido = neutro(&so);
            assert_eq!(lido.len(), so.len(), "U+{:04X} mudou de tamanho", c as u32);
            trocados += usize::from(lido != so);
            assert_eq!(palavra.is_match(&so), esperado, "\\w em U+{:04X}", c as u32);
            assert_eq!(
                palavra_fancy.casa_ou(&so, !esperado),
                esperado,
                "\\w fancy em U+{:04X}",
                c as u32
            );
            let junto = format!("{c}pix");
            assert_eq!(
                borda.is_match(&junto),
                !esperado,
                "\\b em U+{:04X}",
                c as u32
            );
            assert_eq!(
                borda_fancy.casa_ou(&junto, esperado),
                !esperado,
                "\\b fancy em U+{:04X}",
                c as u32
            );
        }
        assert!(trocados > 1000, "só {trocados} caracteres trocados");
    }

    #[test]
    fn grupo_devolve_o_texto_original() {
        let e = Expressao::nova(r"\bpara\b *(.+)").unwrap();
        assert_eq!(e.grupo("❤\u{FE0F}para ①na\u{FE0F}", 1), Some("①na\u{FE0F}"));
        assert_eq!(e.grupo("separa ana", 1), None);
    }
}
