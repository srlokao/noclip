#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use comum::{CasoProva, ResultadoProva, Valor};
use noclip_core::catalogo::{
    UNINSTALLER_EXE_PATTERN, UNINSTALLER_PATTERN, best_match, build_catalog,
};
use serde_json::Value;

fn exigir_saida(caso: &CasoProva) -> &Valor {
    match &caso.resultado {
        ResultadoProva::Saida(v) => v,
        ResultadoProva::Erro { tipo, mensagem } => panic!(
            "função={} entrada={:?}: o Python deu erro ({tipo}: {mensagem})",
            caso.funcao, caso.entrada
        ),
    }
}

fn ler_constantes_janelas() -> HashMap<String, Value> {
    let caminho = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("provas")
        .join("constantes.jsonl");
    let conteudo = fs::read_to_string(&caminho).unwrap();
    let mut mapa = HashMap::new();
    for linha in conteudo.lines() {
        if linha.trim().is_empty() {
            continue;
        }
        let obj: Value = serde_json::from_str(linha).unwrap();
        if obj.get("modulo").and_then(Value::as_str) == Some("janelas") {
            let nome = obj["constante"].as_str().unwrap().to_owned();
            mapa.insert(nome, obj["valor"].clone());
        }
    }
    mapa
}

fn mapa_para_pares(v: &Valor) -> Vec<(String, String)> {
    match v {
        Valor::Mapa(pares) => pares
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str()
                        .expect("chave de catálogo deve ser texto")
                        .to_owned(),
                    v.as_str()
                        .expect("valor de catálogo deve ser texto")
                        .to_owned(),
                )
            })
            .collect(),
        outro => panic!("esperava mapa de catálogo, veio {outro:?}"),
    }
}

#[test]
fn confere_provas_gravadas_de_catalogo() {
    let mut contagem_best_match = 0usize;
    let mut contagem_build_catalog = 0usize;

    for caso in comum::ler_provas_com_unicode("janelas") {
        match caso.funcao.as_str() {
            "_best_match" => {
                let query = caso.entrada.get("query").and_then(Valor::as_str).unwrap();
                let catalog = mapa_para_pares(caso.entrada.get("catalog").unwrap());
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    Valor::Texto(s) => Some(s.clone()),
                    outro => panic!("saída inesperada de _best_match: {outro:?}"),
                };
                let obtido = best_match(query, &catalog);
                assert_eq!(
                    obtido, esperado,
                    "divergência em _best_match | query={query:?} | catalog={catalog:?}"
                );
                contagem_best_match += 1;
            }
            "_build_catalog" => {
                let entries_val = caso.entrada.get("entries").unwrap().as_lista().unwrap();
                let entries: Vec<(String, String)> = entries_val
                    .iter()
                    .map(|item| match item {
                        Valor::Tupla(t) | Valor::Lista(t) => {
                            assert_eq!(t.len(), 2);
                            (
                                t[0].as_str().unwrap().to_owned(),
                                t[1].as_str().unwrap().to_owned(),
                            )
                        }
                        outro => panic!("entrada inválida em entries: {outro:?}"),
                    })
                    .collect();
                let esperado: std::collections::BTreeMap<String, String> =
                    mapa_para_pares(exigir_saida(&caso)).into_iter().collect();
                let obtido_vec = build_catalog(&entries);
                let obtido: std::collections::BTreeMap<String, String> =
                    obtido_vec.iter().cloned().collect();
                assert_eq!(
                    obtido_vec.len(),
                    obtido.len(),
                    "chaves duplicadas em build_catalog"
                );
                assert_eq!(
                    obtido, esperado,
                    "divergência em _build_catalog | entries={entries:?}"
                );
                contagem_build_catalog += 1;
            }
            _ => {}
        }
    }

    assert!(
        contagem_best_match > 0,
        "nenhum caso de _best_match foi lido"
    );
    assert!(
        contagem_build_catalog > 0,
        "nenhum caso de _build_catalog foi lido"
    );
}

#[test]
fn confere_constantes_de_catalogo() {
    let constantes = ler_constantes_janelas();

    // Exceções de grafia na compilação em Rust:
    // - `_UNINSTALLER_EXE`: o padrão literal é idêntico ao Python, mas na compilação em Rust
    //   usa `(?i)` e `\n?\z` no lugar de `$` para replicar a semântica de `$` + `re.I` do Python.
    let excecoes_compilacao: &[(&str, &str)] = &[(
        "_UNINSTALLER_EXE",
        "compilada com (?i) e \\n?\\z para replicar re.I e $ antes de \\n final do Python",
    )];
    assert_eq!(excecoes_compilacao.len(), 1);

    let uninst = constantes
        .get("_UNINSTALLER")
        .expect("_UNINSTALLER ausente");
    assert_eq!(uninst["$tipo"].as_str(), Some("regex"));
    assert_eq!(uninst["padrao"].as_str(), Some(UNINSTALLER_PATTERN));
    assert_eq!(uninst["flags"].as_i64(), Some(32));

    let uninst_exe = constantes
        .get("_UNINSTALLER_EXE")
        .expect("_UNINSTALLER_EXE ausente");
    assert_eq!(uninst_exe["$tipo"].as_str(), Some("regex"));
    assert_eq!(uninst_exe["padrao"].as_str(), Some(UNINSTALLER_EXE_PATTERN));
    assert_eq!(uninst_exe["flags"].as_i64(), Some(34));
}

#[test]
fn casos_dirigidos_de_catalogo() {
    // Ordem de inserção no catálogo decide empate de nome dobrado em `min()`.
    let cat = vec![
        ("Café".to_owned(), "shell:AppsFolder\\a".to_owned()),
        ("cafe".to_owned(), "shell:AppsFolder\\b".to_owned()),
    ];
    assert_eq!(best_match("cafe", &cat).as_deref(), Some("Café"));

    // `$` antes de `\n` final em `_UNINSTALLER_EXE` (semântica do Python).
    let entries = vec![
        ("App Bom".to_owned(), "C:\\App\\app.exe".to_owned()),
        ("Limpar".to_owned(), "C:\\App\\UNINS000.EXE\n".to_owned()),
        ("Limpar2".to_owned(), "C:\\App\\uninst_x.exe\n".to_owned()),
    ];
    let built = build_catalog(&entries);
    assert_eq!(
        built,
        vec![("App Bom".to_owned(), "C:\\App\\app.exe".to_owned())]
    );

    // `stem` com `\n` final e extensão `.LNK`.
    let cat_lnk = vec![("Editor".to_owned(), "C:\\Dir\\MyApp.LNK\n".to_owned())];
    assert_eq!(best_match("myapp", &cat_lnk).as_deref(), Some("Editor"));

    // Empate no score difflib: `max((score, name))` escolhe maior `name` lexicograficamente.
    let cat_empate = vec![
        ("abca".to_owned(), "a".to_owned()),
        ("abcb".to_owned(), "b".to_owned()),
    ];
    // "abcc" tem ratio 0.75 (< 0.82); usar 6 chars: "abcdefa" vs "abcdefb" para "abcdefc" -> ratio 6/7 = 0.857
    let _ = cat_empate;
    let cat_empate2 = vec![
        ("abcdefa".to_owned(), "a".to_owned()),
        ("abcdefb".to_owned(), "b".to_owned()),
    ];
    assert_eq!(
        best_match("abcdefc", &cat_empate2).as_deref(),
        Some("abcdefb")
    );
}
