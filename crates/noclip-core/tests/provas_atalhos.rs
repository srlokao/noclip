#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use comum::{CasoProva, ResultadoProva, Valor, acao};
use noclip_core::atalhos::{
    ALIASES, CHAINED_PATTERN, CLICK_LABEL_PATTERN, COMPOUND_PATTERN, COUNT_WORDS, ControlKind,
    GO_PATTERN, KEYBOARD_PHRASES_DEF, MAX_QUERY, MAX_TASK, OPEN_PATTERN, PREFIX_PATTERN,
    SCROLL_PATTERN, SEARCH, SEARCH_FORM_PATTERN, SEARCH_VERB, SEARCH_WORDS, SITES, SUFFIX_PATTERN,
    TAB_MOVE, TAB_TITLE_PATTERN, TargetRequest, URL_PATTERN, WEB_FIRST, asks_active_title,
    control_steps, ends_with_site_pattern, multi_new_tab_pattern, resolve, search_prefix,
    search_site_first_pattern, search_site_last_pattern, site_name_pattern, tab_step, target,
};
use noclip_core::contrato::{Action, Do};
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

fn ler_lista_strings(v: &Valor) -> Vec<String> {
    v.as_lista()
        .expect("lista de strings")
        .iter()
        .map(|item| item.as_str().expect("item string").to_owned())
        .collect()
}

fn ler_windows(v: &Valor) -> Vec<(u32, String)> {
    v.as_lista()
        .expect("lista de janelas")
        .iter()
        .map(|item| match item {
            Valor::Tupla(t) | Valor::Lista(t) => {
                assert_eq!(t.len(), 2);
                let id = u32::try_from(t[0].as_i64().unwrap()).unwrap();
                let title = t[1].as_str().unwrap().to_owned();
                (id, title)
            }
            outro => panic!("janela inválida: {outro:?}"),
        })
        .collect()
}

fn valor_para_target(v: &Valor) -> Option<TargetRequest> {
    match v {
        Valor::Nulo => None,
        Valor::Tupla(itens) | Valor::Lista(itens) => {
            assert_eq!(itens.len(), 3);
            let kind = itens[0].as_str().unwrap();
            let a = itens[1].as_str().unwrap().to_owned();
            let b = itens[2].as_str().unwrap().to_owned();
            match kind {
                "tab" => Some(TargetRequest::Tab { title: a }),
                "click" => {
                    let ck = match b.as_str() {
                        "botao" => ControlKind::Button,
                        "link" => ControlKind::Link,
                        "" => ControlKind::Any,
                        outro => panic!("tipo de controle desconhecido: {outro:?}"),
                    };
                    Some(TargetRequest::Click { label: a, kind: ck })
                }
                "search" => Some(TargetRequest::Search {
                    button: a,
                    query: b,
                }),
                outro => panic!("tipo de target desconhecido: {outro:?}"),
            }
        }
        outro => panic!("saída inesperada de target: {outro:?}"),
    }
}

fn ler_constantes_atalhos() -> HashMap<String, Value> {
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
        if obj.get("modulo").and_then(Value::as_str) == Some("atalhos") {
            let nome = obj["constante"].as_str().unwrap().to_owned();
            mapa.insert(nome, obj["valor"].clone());
        }
    }
    mapa
}

#[test]
fn confere_provas_gravadas_de_atalhos() {
    let mut c_resolve = 0usize;
    let mut c_target = 0usize;
    let mut c_tab_step = 0usize;
    let mut c_control_steps = 0usize;
    let mut c_search_prefix = 0usize;
    let mut c_asks_active_title = 0usize;

    for caso in comum::ler_provas_com_unicode("atalhos") {
        match caso.funcao.as_str() {
            "resolve" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let apps = ler_lista_strings(caso.entrada.get("apps").unwrap());
                let windows = ler_windows(caso.entrada.get("windows").unwrap());
                let esperado: Option<Vec<Action>> = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    outro => Some(acao::acoes(outro)),
                };
                let obtido = resolve(task, || apps.clone(), || windows.clone());
                assert_eq!(
                    obtido, esperado,
                    "divergência em resolve | task={task:?} | apps={apps:?} | windows={windows:?}"
                );
                c_resolve += 1;
            }
            "target" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let esperado = valor_para_target(exigir_saida(&caso));
                let obtido = target(task);
                assert_eq!(obtido, esperado, "divergência em target | task={task:?}");
                c_target += 1;
            }
            "tab_step" => {
                let title = caso.entrada.get("title").and_then(Valor::as_str).unwrap();
                let tabs: Vec<_> = caso
                    .entrada
                    .get("tabs")
                    .unwrap()
                    .as_lista()
                    .unwrap()
                    .iter()
                    .map(acao::aba)
                    .collect();
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    outro => Some(acao::acao(outro)),
                };
                let obtido = tab_step(title, &tabs);
                assert_eq!(
                    obtido, esperado,
                    "divergência em tab_step | title={title:?} | tabs={tabs:?}"
                );
                c_tab_step += 1;
            }
            "control_steps" => {
                let request = valor_para_target(caso.entrada.get("request").unwrap())
                    .expect("request não nulo");
                let elements: Vec<_> = caso
                    .entrada
                    .get("elements")
                    .unwrap()
                    .as_lista()
                    .unwrap()
                    .iter()
                    .map(acao::elemento)
                    .collect();
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    outro => Some(acao::acoes(outro)),
                };
                let obtido = control_steps(&request, &elements);
                assert_eq!(
                    obtido, esperado,
                    "divergência em control_steps | request={request:?}"
                );
                c_control_steps += 1;
            }
            "search_prefix" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    Valor::Texto(s) => Some(s.clone()),
                    outro => panic!("saída inesperada de search_prefix: {outro:?}"),
                };
                let obtido = search_prefix(task);
                assert_eq!(
                    obtido, esperado,
                    "divergência em search_prefix | task={task:?}"
                );
                c_search_prefix += 1;
            }
            "asks_active_title" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let esperado = exigir_saida(&caso).as_bool().unwrap();
                let obtido = asks_active_title(task);
                assert_eq!(
                    obtido, esperado,
                    "divergência em asks_active_title | task={task:?}"
                );
                c_asks_active_title += 1;
            }
            "_fold" | "_key" => {}
            outra => panic!("função inesperada em atalhos.jsonl: {outra}"),
        }
    }

    assert!(c_resolve > 0);
    assert!(c_target > 0);
    assert!(c_tab_step > 0);
    assert!(c_control_steps > 0);
    assert!(c_search_prefix > 0);
    assert!(c_asks_active_title > 0);
}

#[test]
fn confere_constantes_de_atalhos() {
    let c = ler_constantes_atalhos();

    // Tabela explícita de exceções de grafia na compilação em Rust:
    // Os padrões literais exportados são idênticos ao Python; na compilação com `regex`:
    // 1. Expressões usadas com `.fullmatch()` no Python recebem `\A(?:...)\z`.
    // 2. Expressões com `re.I` (`_COMPOUND`, `_URL`, `_SUFFIX`) recebem `(?i)`.
    // 3. `_ENDS_WITH_SITE` substitui `$` por `\z` (sempre aplicada em `folded` sem `\n`).
    let excecoes_compilacao: &[(&str, &str)] = &[
        ("_COMPOUND", "compilada com (?i) para replicar re.I"),
        (
            "_URL",
            "compilada com \\A(?:(?i)...)\\z para fullmatch + re.I",
        ),
        ("_SUFFIX", "compilada com (?i) para replicar re.I"),
        (
            "_ENDS_WITH_SITE",
            "compilada com \\z no lugar de $ (aplicada em texto sem \\n)",
        ),
        (
            "fullmatch_patterns",
            "expressões usadas com fullmatch no Python são compiladas com \\A(?:...)\\z",
        ),
    ];
    assert_eq!(excecoes_compilacao.len(), 5);

    assert_eq!(c["_MAX_TASK"].as_u64(), Some(MAX_TASK as u64));
    assert_eq!(c["_MAX_QUERY"].as_u64(), Some(MAX_QUERY as u64));
    assert_eq!(c["_SEARCH_VERB"].as_str(), Some(SEARCH_VERB));
    assert_eq!(c["_TAB_MOVE"].as_str(), Some(TAB_MOVE));
    assert_eq!(c["_SITE_NAME"].as_str(), Some(site_name_pattern().as_str()));

    // _WEB_FIRST
    let py_web_first: Vec<&str> = c["_WEB_FIRST"]["itens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(py_web_first, WEB_FIRST);

    // _SEARCH_WORDS
    let py_search_words: Vec<&str> = c["_SEARCH_WORDS"]["itens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(py_search_words, SEARCH_WORDS);

    // _SITES
    let py_sites = c["_SITES"].as_object().unwrap();
    assert_eq!(py_sites.len(), SITES.len());
    for &(k, (label, url)) in SITES {
        let itens = py_sites[k]["itens"].as_array().unwrap();
        assert_eq!(itens[0].as_str(), Some(label));
        assert_eq!(itens[1].as_str(), Some(url));
    }

    // _SEARCH
    let py_search = c["_SEARCH"].as_object().unwrap();
    assert_eq!(py_search.len(), SEARCH.len());
    for &(k, (where_label, tmpl)) in SEARCH {
        let itens = py_search[k]["itens"].as_array().unwrap();
        assert_eq!(itens[0].as_str(), Some(where_label));
        assert_eq!(itens[1].as_str(), Some(tmpl));
    }

    // _ALIASES
    let py_aliases = c["_ALIASES"].as_object().unwrap();
    assert_eq!(py_aliases.len(), ALIASES.len());
    for &(k, v) in ALIASES {
        assert_eq!(py_aliases[k].as_str(), Some(v));
    }

    // _COUNT_WORDS
    let py_counts = c["_COUNT_WORDS"].as_object().unwrap();
    assert_eq!(py_counts.len(), COUNT_WORDS.len());
    for &(k, v) in COUNT_WORDS {
        assert_eq!(py_counts[k].as_u64(), Some(v as u64));
    }

    // _KEYBOARD_PHRASES (com ordem!)
    let py_kb = c["_KEYBOARD_PHRASES"]["itens"].as_array().unwrap();
    assert_eq!(py_kb.len(), KEYBOARD_PHRASES_DEF.len());
    for (idx, &(pat, keys, reason)) in KEYBOARD_PHRASES_DEF.iter().enumerate() {
        let item = py_kb[idx]["itens"].as_array().unwrap();
        assert_eq!(item[0]["padrao"].as_str(), Some(pat));
        assert_eq!(item[0]["flags"].as_i64(), Some(32));
        assert_eq!(item[1].as_str(), Some(keys));
        assert_eq!(item[2].as_str(), Some(reason));
    }

    // Expressões regulares
    let regexes: &[(&str, String, i64)] = &[
        ("_SEARCH_SITE_LAST", search_site_last_pattern(), 32),
        ("_SEARCH_SITE_FIRST", search_site_first_pattern(), 32),
        ("_ENDS_WITH_SITE", ends_with_site_pattern(), 32),
        ("_CHAINED", CHAINED_PATTERN.to_owned(), 32),
        ("_COMPOUND", COMPOUND_PATTERN.to_owned(), 34),
        ("_OPEN", OPEN_PATTERN.to_owned(), 32),
        ("_GO", GO_PATTERN.to_owned(), 32),
        ("_MULTI_NEW_TAB", multi_new_tab_pattern(), 32),
        ("_SCROLL", SCROLL_PATTERN.to_owned(), 32),
        ("_URL", URL_PATTERN.to_owned(), 34),
        ("_PREFIX", PREFIX_PATTERN.to_owned(), 32),
        ("_SUFFIX", SUFFIX_PATTERN.to_owned(), 34),
        ("_TAB_TITLE", TAB_TITLE_PATTERN.to_owned(), 32),
        ("_CLICK_LABEL", CLICK_LABEL_PATTERN.to_owned(), 32),
        ("_SEARCH_FORM", SEARCH_FORM_PATTERN.to_owned(), 32),
    ];
    for (nome, padrao, flags) in regexes {
        let py_re = c
            .get(*nome)
            .unwrap_or_else(|| panic!("constante {nome} ausente em constantes.jsonl"));
        assert_eq!(py_re["$tipo"].as_str(), Some("regex"));
        assert_eq!(
            py_re["padrao"].as_str(),
            Some(padrao.as_str()),
            "padrão diferente em {nome}"
        );
        assert_eq!(
            py_re["flags"].as_i64(),
            Some(*flags),
            "flags diferentes em {nome}"
        );
    }
}

#[test]
fn avaliacao_preguicosa_de_apps_e_windows() {
    // 1. Atalho de teclado não consulta apps nem windows.
    let apps_calls = Cell::new(0usize);
    let win_calls = Cell::new(0usize);
    let res = resolve(
        "próxima aba",
        || {
            apps_calls.set(apps_calls.get() + 1);
            vec!["Google Chrome".to_owned()]
        },
        || {
            win_calls.set(win_calls.get() + 1);
            vec![(1, "Google Chrome".to_owned())]
        },
    );
    assert!(res.is_some());
    assert_eq!(apps_calls.get(), 0);
    assert_eq!(win_calls.get(), 0);

    // 2. "abre o youtube" (sem app YouTube instalado): consulta apps 1x, não consulta windows.
    let apps_calls = Cell::new(0usize);
    let win_calls = Cell::new(0usize);
    let res = resolve(
        "abre o youtube",
        || {
            apps_calls.set(apps_calls.get() + 1);
            vec!["Calculadora".to_owned()]
        },
        || {
            win_calls.set(win_calls.get() + 1);
            vec![(1, "Calculadora".to_owned())]
        },
    );
    assert_eq!(
        res,
        Some(vec![Action::new(
            Do::OpenUrl("https://www.youtube.com".to_owned()),
            "Abrindo YouTube"
        )])
    );
    assert_eq!(apps_calls.get(), 1);
    assert_eq!(win_calls.get(), 0);

    // 3. "abre o youtube e pesquisa lo-fi" (WEB_FIRST): não consulta apps nem windows.
    let apps_calls = Cell::new(0usize);
    let win_calls = Cell::new(0usize);
    let res = resolve(
        "abre o youtube e pesquisa lo-fi",
        || {
            apps_calls.set(apps_calls.get() + 1);
            vec!["YouTube".to_owned()]
        },
        || {
            win_calls.set(win_calls.get() + 1);
            vec![(1, "YouTube".to_owned())]
        },
    );
    assert!(res.is_some());
    assert_eq!(apps_calls.get(), 0);
    assert_eq!(win_calls.get(), 0);

    // 4. "vai pra janela do spotify": consulta windows 1x e não consulta apps.
    let apps_calls = Cell::new(0usize);
    let win_calls = Cell::new(0usize);
    let res = resolve(
        "vai pra janela do spotify",
        || {
            apps_calls.set(apps_calls.get() + 1);
            vec!["Spotify".to_owned()]
        },
        || {
            win_calls.set(win_calls.get() + 1);
            vec![(7, "Spotify Premium".to_owned())]
        },
    );
    assert_eq!(
        res,
        Some(vec![Action::new(
            Do::FocusWindow(7),
            "Indo para a janela do spotify"
        )])
    );
    assert_eq!(apps_calls.get(), 0);
    assert_eq!(win_calls.get(), 1);

    // 5. Frase encadeada consulta apps e windows no máximo 1 vez cada.
    let apps_calls = Cell::new(0usize);
    let win_calls = Cell::new(0usize);
    let res = resolve(
        "abre o chrome e abre o notepad",
        || {
            apps_calls.set(apps_calls.get() + 1);
            vec!["Google Chrome".to_owned(), "Bloco de Notas".to_owned()]
        },
        || {
            win_calls.set(win_calls.get() + 1);
            vec![
                (1, "YouTube - Google Chrome".to_owned()),
                (2, "Sem título - Bloco de Notas".to_owned()),
            ]
        },
    );
    assert_eq!(res.as_ref().map(Vec::len), Some(2));
    assert_eq!(apps_calls.get(), 1);
    assert_eq!(win_calls.get(), 1);
}

#[test]
fn fatiamento_utf8_com_acentos_emojis_e_mudanca_de_tamanho() {
    // 'É' (2 bytes) -> 'e' (1 byte); 'İ' (2 bytes) -> 'i' (1 byte); 'K' (3 bytes) -> 'k' (1 byte);
    // emoji '🔥' (4 bytes) antes do trecho cortado.
    let res = resolve(
        "Olá Noclip, pesquisa no google por Café 🔥 Épico",
        Vec::new,
        Vec::new,
    );
    assert_eq!(
        res,
        Some(vec![Action::new(
            Do::OpenUrl(
                "https://www.google.com/search?q=Caf%C3%A9+%F0%9F%94%A5+%C3%89pico".to_owned()
            ),
            "Pesquisando Café 🔥 Épico no Google"
        )])
    );

    // Prefixo com acento e mudança de tamanho UTF-8 antes do alvo + sufixo "aí".
    let res2 = resolve("Olá, você pode abre o YouTube aí", Vec::new, Vec::new);
    assert_eq!(
        res2,
        Some(vec![Action::new(
            Do::OpenUrl("https://www.youtube.com".to_owned()),
            "Abrindo YouTube"
        )])
    );

    // Caractere que muda tamanho em UTF-8: 'K' (U+212A, 3 bytes) -> 'k' (1 byte) em _fold.
    // E emoji antes de um separador " e " em pedido encadeado.
    let res3 = resolve(
        "pesquisa 🔥 Café no youtube e vai pra próxima aba",
        Vec::new,
        Vec::new,
    );
    assert_eq!(
        res3,
        Some(vec![
            Action::new(
                Do::OpenUrl(
                    "https://www.youtube.com/results?search_query=%F0%9F%94%A5+Caf%C3%A9"
                        .to_owned()
                ),
                "Pesquisando 🔥 Café no YouTube"
            ),
            Action::new(Do::Hotkey("ctrl+tab".to_owned()), "Indo para a próxima aba"),
        ])
    );

    // Formulário de busca com acentos, emoji e letras que mudam de tamanho em UTF-8
    // antes do trecho cortado: 'Ḁ' (3B -> 1B), 'Ⱥ' (2B -> 3B), 'É' (2B -> 1B), '🔥' (4B).
    let t = target("Olá Noclip, digite \"ḀȺÉ🔥 Café\" no campo de pesquisa e clique em buscar");
    assert_eq!(
        t,
        Some(TargetRequest::Search {
            button: "buscar".to_owned(),
            query: "ḀȺÉ🔥 Café".to_owned(),
        })
    );

    // Também em `pesquisa <q> no google` com 'Ḁ' (3B->1B) e 'Ⱥ' (2B->3B) antes e dentro do trecho.
    let res4 = resolve("pesquisa ḀȺ🔥 no google", Vec::new, Vec::new);
    assert_eq!(
        res4,
        Some(vec![Action::new(
            Do::OpenUrl("https://www.google.com/search?q=%E1%B8%80%C8%BA%F0%9F%94%A5".to_owned()),
            "Pesquisando ḀȺ🔥 no Google"
        )])
    );
}

#[test]
fn recusas_fixas_de_atalhos() {
    // Limite de 25 passos em frase encadeada (20 + 6 = 26 -> None; 20 + 5 = 25 -> Some)
    assert_eq!(
        resolve("abre 20 abas e abre 6 abas", Vec::new, Vec::new),
        None
    );
    assert_eq!(
        resolve("abre 20 abas e abre 5 abas", Vec::new, Vec::new).map(|v| v.len()),
        Some(25)
    );

    // Limites de tamanho: MAX_TASK = 160 e MAX_QUERY = 100
    let q100 = "a".repeat(100);
    let q101 = "a".repeat(101);
    assert!(resolve(&format!("pesquisa {q100} no google"), Vec::new, Vec::new).is_some());
    assert_eq!(
        resolve(&format!("pesquisa {q101} no google"), Vec::new, Vec::new),
        None
    );
    // Frase válida com cada busca <= 100 chars, mas total > 160 chars (205 chars): só MAX_TASK recusa.
    let long_valid_task = format!(
        "pesquisa {} no google e pesquisa {} no youtube",
        "a".repeat(80),
        "b".repeat(80)
    );
    assert!(long_valid_task.chars().count() > MAX_TASK);
    assert_eq!(resolve(&long_valid_task, Vec::new, Vec::new), None);

    // Empate entre nomes parecidos (< 0.12 de diferença)
    let apps = vec!["Alpha1".to_owned(), "Alpha2".to_owned()];
    assert_eq!(resolve("abre o Alpha3", || apps.clone(), Vec::new), None);

    // Recusa por _CHAINED dentro de busca
    assert_eq!(
        resolve(
            "pesquisa rust depois abre gmail no google",
            Vec::new,
            Vec::new
        ),
        None
    );

    // Recusa por _COMPOUND em busca com site primeiro
    assert_eq!(
        resolve("pesquisa no google por rust, python", Vec::new, Vec::new),
        None
    );

    // Recusa por palavras de negação/condição em frase encadeada onde cada parte isolada é válida:
    // "pesquisa sem sal no google" (válida) + "abre 2 abas" (válida) -> só NEGATIVE_OR_CONDITIONAL recusa.
    assert!(resolve("pesquisa sem sal no google", Vec::new, Vec::new).is_some());
    assert_eq!(
        resolve(
            "pesquisa sem sal no google e abre 2 abas",
            Vec::new,
            Vec::new
        ),
        None
    );
}

#[test]
#[ignore]
fn benchmark_resolve_release() {
    use std::hint::black_box;
    use std::time::Instant;

    // 1. Primeira chamada (inclui inicialização de LazyLock das regexes)
    let t0 = Instant::now();
    let r0 = resolve(black_box("abre o youtube"), Vec::new, Vec::new);
    let primeira = t0.elapsed();
    assert!(r0.is_some());

    // 2. Frase comum depois da primeira (média de 10.000 chamadas)
    let n_comum = 10_000u32;
    let t1 = Instant::now();
    for _ in 0..n_comum {
        let r = resolve(
            black_box("abre o youtube e pesquisa lo-fi"),
            Vec::new,
            Vec::new,
        );
        black_box(r);
    }
    let media_comum = t1.elapsed() / n_comum;

    // 3. Com 300 programas no catálogo (média de 1.000 chamadas, incluindo busca aproximada e exata)
    let apps_300: Vec<String> = (0..300)
        .map(|i| format!("Programa Exemplo {i:03}"))
        .collect();
    let wins: Vec<(u32, String)> = (1..=10)
        .map(|i| (i, format!("Documento {i} - Programa Exemplo {i:03}")))
        .collect();
    let n_cat = 1_000u32;
    let t2 = Instant::now();
    for _ in 0..n_cat {
        let r = resolve(
            black_box("abre o Programa Exemplo 250"),
            || apps_300.clone(),
            || wins.clone(),
        );
        black_box(r);
    }
    let media_300_exato = t2.elapsed() / n_cat;

    let t3 = Instant::now();
    for _ in 0..n_cat {
        let r = resolve(
            black_box("abre o Programa Examplo 250"),
            || apps_300.clone(),
            || wins.clone(),
        );
        black_box(r);
    }
    let media_300_fuzzy = t3.elapsed() / n_cat;

    println!("BENCH primeira={primeira:?}");
    println!("BENCH comum_media={media_comum:?}");
    println!("BENCH cat300_exato_media={media_300_exato:?}");
    println!("BENCH cat300_fuzzy_media={media_300_fuzzy:?}");

    assert!(
        media_comum.as_secs_f64() * 1000.0 < 0.1,
        "comum >= 0.1 ms: {media_comum:?}"
    );
    assert!(
        media_300_exato.as_secs_f64() * 1000.0 < 1.0,
        "cat300_exato >= 1 ms: {media_300_exato:?}"
    );
    assert!(
        media_300_fuzzy.as_secs_f64() * 1000.0 < 1.0,
        "cat300_fuzzy >= 1 ms: {media_300_fuzzy:?}"
    );
}

#[test]
fn atende_pelo_nome() {
    let pedir = |p: &str| resolve(p, Vec::new, Vec::new);
    let certo = pedir("pesquisa café no google");
    assert!(certo.is_some());
    for nome in ["Noclip,", "Oi Noclip,"] {
        assert_eq!(pedir(&format!("{nome} pesquisa café no google")), certo);
    }
}
