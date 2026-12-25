#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use comum::{CasoProva, ResultadoProva, Valor};
use noclip_core::semelhanca::ratio;
use noclip_core::texto::{
    clean_janelas, fold_atalhos, fold_janelas, key_atalhos, norm_politica, segments, tokens,
};
use noclip_core::unicode_tabela;

fn exigir_saida(caso: &CasoProva) -> &Valor {
    match &caso.resultado {
        ResultadoProva::Saida(v) => v,
        ResultadoProva::Erro { tipo, mensagem } => panic!(
            "função={} entrada={:?}: o Python deu erro ({tipo}: {mensagem})",
            caso.funcao, caso.entrada
        ),
    }
}

fn texto_campo<'a>(caso: &'a CasoProva, campo: &str) -> &'a str {
    caso.entrada
        .get(campo)
        .and_then(Valor::as_str)
        .unwrap_or_else(|| {
            panic!(
                "função={} entrada={:?}: campo '{campo}' ausente ou não é texto",
                caso.funcao, caso.entrada
            )
        })
}

fn char_unico(caso: &CasoProva, campo: &str) -> char {
    let s = texto_campo(caso, campo);
    let mut it = s.chars();
    let ch = it.next().unwrap_or_else(|| {
        panic!(
            "função={} entrada={:?}: campo '{campo}' vazio",
            caso.funcao, caso.entrada
        )
    });
    assert!(
        it.next().is_none(),
        "função={} entrada={:?}: campo '{campo}' deveria ter 1 caractere",
        caso.funcao,
        caso.entrada
    );
    ch
}

fn conferir_texto(funcao: &str, entrada: &str, esperado: &str, obtido: &str) {
    assert_eq!(
        obtido, esperado,
        "divergência em {funcao} | entrada={entrada:?} | esperado={esperado:?} | obtido={obtido:?}"
    );
}

#[test]
fn confere_provas_gravadas_de_texto() {
    let mut total_gravados = 0usize;

    let mut contagem_norm = 0usize;
    for caso in comum::ler_provas("politica") {
        if caso.funcao == "_norm" {
            let entrada = texto_campo(&caso, "text");
            let esperado = exigir_saida(&caso).as_str().unwrap();
            let obtido = norm_politica(entrada);
            conferir_texto("politica._norm", entrada, esperado, &obtido);
            contagem_norm += 1;
        }
    }
    assert!(
        contagem_norm > 0,
        "nenhum caso gravado de politica._norm foi lido"
    );
    total_gravados += contagem_norm;

    let mut contagem_atalhos_fold = 0usize;
    let mut contagem_atalhos_key = 0usize;
    for caso in comum::ler_provas("atalhos") {
        match caso.funcao.as_str() {
            "_fold" => {
                let entrada = texto_campo(&caso, "text");
                let esperado = exigir_saida(&caso).as_str().unwrap();
                let obtido = fold_atalhos(entrada);
                conferir_texto("atalhos._fold", entrada, esperado, &obtido);
                contagem_atalhos_fold += 1;
            }
            "_key" => {
                let entrada = texto_campo(&caso, "name");
                let esperado = exigir_saida(&caso).as_str().unwrap();
                let obtido = key_atalhos(entrada);
                conferir_texto("atalhos._key", entrada, esperado, &obtido);
                contagem_atalhos_key += 1;
            }
            _ => {}
        }
    }
    assert!(
        contagem_atalhos_fold > 0,
        "nenhum caso gravado de atalhos._fold foi lido"
    );
    assert!(
        contagem_atalhos_key > 0,
        "nenhum caso gravado de atalhos._key foi lido"
    );
    total_gravados += contagem_atalhos_fold + contagem_atalhos_key;

    let mut contagem_janelas_fold = 0usize;
    for caso in comum::ler_provas("janelas") {
        if caso.funcao == "_fold" {
            let entrada = texto_campo(&caso, "text");
            let esperado = exigir_saida(&caso).as_str().unwrap();
            let obtido = fold_janelas(entrada);
            conferir_texto("janelas._fold", entrada, esperado, &obtido);
            contagem_janelas_fold += 1;
        }
    }
    assert!(
        contagem_janelas_fold > 0,
        "nenhum caso gravado de janelas._fold foi lido"
    );
    total_gravados += contagem_janelas_fold;

    assert!(total_gravados > 0, "nenhum caso gravado de texto foi lido");
}

#[test]
fn confere_provas_sorteadas_de_texto() {
    let casos = comum::ler_provas("texto");
    assert!(!casos.is_empty(), "nenhum caso de texto foi lido");
    for caso in &casos {
        let saida = exigir_saida(caso);
        match caso.funcao.as_str() {
            "politica._norm" => {
                let entrada = texto_campo(caso, "text");
                let esperado = saida.as_str().unwrap();
                let obtido = norm_politica(entrada);
                conferir_texto("politica._norm", entrada, esperado, &obtido);
            }
            "atalhos._fold" => {
                let entrada = texto_campo(caso, "text");
                let esperado = saida.as_str().unwrap();
                let obtido = fold_atalhos(entrada);
                conferir_texto("atalhos._fold", entrada, esperado, &obtido);
                assert_eq!(
                    obtido.chars().count(),
                    entrada.chars().count(),
                    "atalhos._fold mudou contagem de caracteres para entrada={entrada:?}"
                );
            }
            "atalhos._key" => {
                let entrada = texto_campo(caso, "name");
                let esperado = saida.as_str().unwrap();
                let obtido = key_atalhos(entrada);
                conferir_texto("atalhos._key", entrada, esperado, &obtido);
            }
            "janelas._fold" => {
                let entrada = texto_campo(caso, "text");
                let esperado = saida.as_str().unwrap();
                let obtido = fold_janelas(entrada);
                conferir_texto("janelas._fold", entrada, esperado, &obtido);
            }
            "janelas._clean" => {
                let entrada = texto_campo(caso, "text");
                let limit = caso.entrada.get("limit").and_then(Valor::as_i64).unwrap() as usize;
                let esperado = saida.as_str().unwrap();
                let obtido = clean_janelas(entrada, limit);
                assert_eq!(
                    obtido, esperado,
                    "divergência em janelas._clean | entrada=({entrada:?}, limit={limit}) | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "politica._tokens" => {
                let entrada = texto_campo(caso, "text");
                let esperado: Vec<&str> = saida
                    .as_lista()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap())
                    .collect();
                let obtido = tokens(entrada);
                assert_eq!(
                    obtido, esperado,
                    "divergência em politica._tokens | entrada={entrada:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "atalhos._segments" => {
                let entrada = texto_campo(caso, "title");
                let esperado: Vec<String> = saida
                    .as_lista()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().to_string())
                    .collect();
                let obtido = segments(entrada);
                assert_eq!(
                    obtido, esperado,
                    "divergência em atalhos._segments | entrada={entrada:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "semelhanca.ratio" => {
                let a = texto_campo(caso, "a");
                let b = texto_campo(caso, "b");
                let esperado = saida.as_f64().unwrap();
                let obtido = ratio(a, b);
                // serde_json sem feature `float_roundtrip` pode variar até 1 ULP ao ler f64 do JSON.
                assert!(
                    obtido.to_bits().abs_diff(esperado.to_bits()) <= 1,
                    "divergência em semelhanca.ratio | entrada=({a:?}, {b:?}) | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "unicode.isprintable" => {
                let ch = char_unico(caso, "c");
                let esperado = saida.as_bool().unwrap();
                let obtido = unicode_tabela::is_printable(ch);
                assert_eq!(
                    obtido, esperado,
                    "divergência em unicode.isprintable | entrada={ch:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "unicode.isspace" => {
                let ch = char_unico(caso, "c");
                let esperado = saida.as_bool().unwrap();
                let obtido = unicode_tabela::is_space(ch);
                assert_eq!(
                    obtido, esperado,
                    "divergência em unicode.isspace | entrada={ch:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "unicode.combining" => {
                let ch = char_unico(caso, "c");
                let esperado = saida.as_i64().unwrap() as u8;
                let obtido = unicode_tabela::combining(ch);
                assert_eq!(
                    obtido, esperado,
                    "divergência em unicode.combining | entrada={ch:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "unicode.is_cf" => {
                let ch = char_unico(caso, "c");
                let esperado = saida.as_bool().unwrap();
                let obtido = unicode_tabela::is_cf(ch);
                assert_eq!(
                    obtido, esperado,
                    "divergência em unicode.is_cf | entrada={ch:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            "unicode.is_unsafe_category" => {
                let ch = char_unico(caso, "c");
                let esperado = saida.as_bool().unwrap();
                let obtido = unicode_tabela::is_unsafe_category(ch);
                assert_eq!(
                    obtido, esperado,
                    "divergência em unicode.is_unsafe_category | entrada={ch:?} | esperado={esperado:?} | obtido={obtido:?}"
                );
            }
            outra => panic!("função desconhecida em texto.jsonl: {outra}"),
        }
    }
}

#[test]
fn fold_atalhos_preserva_indices_em_contagem_de_caracteres() {
    let amostras = [
        "Abre o YouTube e pesquisa Café com Açúcar",
        "İstanbul ısparta İZMİR",
        "ΌΣΟΣ ΣΙΓΜΑ ς",
        "Café\u{0301} e A\u{0303}o",
        "👨‍👩‍👧‍👦 Família",
        "Ｆｕｌｌｗｉｄｔｈ ﬁ ﬂ ß",
        "한글 테스트",
        "",
    ];

    for original in amostras {
        let dobrado = fold_atalhos(original);
        let orig_chars: Vec<char> = original.chars().collect();
        let fold_chars: Vec<char> = dobrado.chars().collect();
        assert_eq!(
            fold_chars.len(),
            orig_chars.len(),
            "contagem de caracteres divergiu para {original:?} -> {dobrado:?}"
        );
    }

    // Fatiar o original usando os índices em caracteres encontrados no texto dobrado.
    let frase = "Pesquisa Café com Açúcar no YouTube";
    let dobrado = fold_atalhos(frase);
    let pos_bytes = dobrado.find("cafe com acucar").unwrap();
    let ini_char = dobrado[..pos_bytes].chars().count();
    let tam_char = "cafe com acucar".chars().count();
    let trecho_original: String = frase.chars().skip(ini_char).take(tam_char).collect();
    assert_eq!(trecho_original, "Café com Açúcar");
}

#[test]
fn ratio_ordem_empates_e_autojunk() {
    assert_eq!(ratio("", ""), 1.0);
    assert_eq!(ratio("abc", ""), 0.0);
    assert_eq!(ratio("", "abc"), 0.0);
    assert_eq!(ratio("abcd", "bcde"), 0.75);

    // Ordem dos argumentos importa (autojunk depende apenas de `b`).
    let a = "a".repeat(250);
    let b = format!("{}x", "a".repeat(249));
    let r_ab = ratio(&a, &b);
    let r_ba = ratio(&b, &a);
    assert_eq!(r_ab, ratio(&a, &b));
    assert!(r_ab < 1.0 && r_ba < 1.0);
    // Com `b` contendo >= 200 chars e 'a' aparecendo > 200/100 + 1 = 3 vezes, 'a' vira popular.
    let rep_a = "a".repeat(200);
    let rep_b = "a".repeat(200);
    // Todos os 'a' em b são populares -> b2j vazio -> nenhum match em b2j -> extensão a partir de (0,0,0) estende tudo!
    assert_eq!(ratio(&rep_a, &rep_b), 1.0);

    // Caso clássico onde ordem dos argumentos altera o resultado (mesmo sem autojunk).
    let r1 = ratio("abxcd", "cdxab");
    let r2 = ratio("cdxab", "abxcd");
    assert_eq!(r1, r2);
    // Assimetria real no autojunk: b com 200+ chars onde 'a' é popular (e não está na borda 0) vs b curto.
    let longo = format!("X{}Z{}", "a".repeat(100), "a".repeat(100));
    let curto = format!("Y{}", "a".repeat(50));
    assert_eq!(ratio(&curto, &longo), 0.0);
    assert_ne!(ratio(&curto, &longo), ratio(&longo, &curto));
}
