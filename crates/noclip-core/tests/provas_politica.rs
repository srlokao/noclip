#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use comum::acao::acao;
use comum::{ResultadoProva, Valor, ler_provas_com_unicode};
use noclip_core::contrato::{Decision, Level};
use noclip_core::politica::{Pergunta, decide, prova_constantes};
use noclip_core::texto::norm_politica;
use serde_json::Value;

fn mapa_tem_chave(v: &Valor, chave: &str) -> bool {
    match v {
        Valor::Mapa(pares) => pares.iter().any(|(k, _)| k.as_str() == Some(chave)),
        _ => false,
    }
}

fn extrair_decision(v: &Valor) -> (String, String, String, String, String, String) {
    let Valor::Dataclass {
        modulo,
        classe,
        campos,
    } = v
    else {
        panic!("esperava dataclass Decision, veio {v:?}");
    };
    assert_eq!(modulo, "politica");
    assert_eq!(classe, "Decision");
    let campo = |k: &str| {
        campos
            .get(k)
            .and_then(Valor::as_str)
            .unwrap_or_else(|| panic!("campo {k} ausente em Decision"))
            .to_owned()
    };
    (
        campo("level"),
        campo("question"),
        campo("detail"),
        campo("ok_label"),
        campo("icon"),
        campo("effect"),
    )
}

fn campos_decision(d: &Decision) -> (String, String, String, String, String, String) {
    (
        d.level.nome().to_owned(),
        d.question.clone(),
        d.detail.clone(),
        d.ok_label.clone(),
        d.icon.nome().to_owned(),
        d.effect.nome().to_owned(),
    )
}

#[test]
fn decide_e_norm_iguais_ao_python() {
    let mut decididos = 0usize;
    let mut pulados_steps = 0usize;
    let mut erros_python_keyerror = 0usize;
    let mut norm_casos = 0usize;
    let mut por_nivel = [0usize; 4]; // allow, confirm, user, block

    let casos = ler_provas_com_unicode("politica");
    for (idx, caso) in casos.into_iter().enumerate() {
        match caso.funcao.as_str() {
            "_norm" => {
                let ResultadoProva::Saida(saida) = &caso.resultado else {
                    panic!("erro inesperado em _norm #{idx}: {:?}", caso.resultado);
                };
                let texto = caso.entrada["text"].as_str().unwrap_or("");
                let obtido = norm_politica(texto);
                assert_eq!(
                    Some(obtido.as_str()),
                    saida.as_str(),
                    "_norm divergiu no caso #{idx}: entrada={:?}",
                    caso.entrada
                );
                norm_casos += 1;
            }
            "decide" => {
                let raw_action = &caso.entrada["action"];
                if mapa_tem_chave(raw_action, "steps") {
                    assert!(
                        matches!(
                            &caso.resultado,
                            ResultadoProva::Erro { tipo, .. } if tipo == "ValueError"
                        ),
                        "ação 'steps' deveria lançar ValueError no Python: {:?}",
                        caso.resultado
                    );
                    pulados_steps += 1;
                    continue;
                }
                let act = acao(raw_action);
                let pergunta = Pergunta {
                    action: &act,
                    app: caso.entrada["app"].as_str().unwrap_or(""),
                    title: caso.entrada["title"].as_str().unwrap_or(""),
                    control_name: caso.entrada["control_name"].as_str().unwrap_or(""),
                    control_role: caso.entrada["control_role"].as_str().unwrap_or(""),
                    is_password: caso.entrada["is_password"].as_bool().unwrap_or(false),
                    focused_name: caso.entrada["focused_name"].as_str().unwrap_or(""),
                    focused_role: caso.entrada["focused_role"].as_str().unwrap_or(""),
                    focused_is_password: caso.entrada["focused_is_password"]
                        .as_bool()
                        .unwrap_or(false),
                    task: caso.entrada["task"].as_str().unwrap_or(""),
                    typed: caso.entrada["typed"].as_str().unwrap_or(""),
                    confirm_all: caso.entrada["confirm_all"].as_bool().unwrap_or(false),
                };
                match &caso.resultado {
                    ResultadoProva::Erro { tipo, .. } if tipo == "KeyError" => {
                        // No sorteio, `confirm_all=true` em ação sem `x`/`y` lança KeyError em
                        // `brain.describe` no Python; no Rust o contrato já exige campos válidos.
                        let obtido = decide(&pergunta);
                        assert_eq!(
                            obtido.level,
                            Level::Confirm,
                            "KeyError do Python em confirm_all deveria virar Confirm no Rust: {:?}",
                            caso.entrada
                        );
                        erros_python_keyerror += 1;
                        continue;
                    }
                    ResultadoProva::Erro { .. } => {
                        panic!(
                            "erro inesperado no Python em decide #{idx}: entrada={:?}, erro={:?}",
                            caso.entrada, caso.resultado
                        );
                    }
                    ResultadoProva::Saida(saida) => {
                        let obtido = decide(&pergunta);
                        let esperado = extrair_decision(saida);
                        assert_eq!(
                            campos_decision(&obtido),
                            esperado,
                            "decide divergiu no caso #{idx}:\n  entrada: {:?}\n  obtido:   {obtido:?}\n  esperado: {esperado:?}",
                            caso.entrada
                        );
                        match obtido.level {
                            Level::Allow => por_nivel[0] += 1,
                            Level::Confirm => por_nivel[1] += 1,
                            Level::User => por_nivel[2] += 1,
                            Level::Block => por_nivel[3] += 1,
                        }
                        decididos += 1;
                    }
                }
            }
            outra => panic!("função desconhecida nas provas de politica: {outra}"),
        }
    }

    assert!(
        decididos >= 650,
        "esperava pelo menos 650 casos de decide, rodou {decididos}"
    );
    assert!(
        pulados_steps >= 1,
        "esperava pelo menos 1 caso 'steps' pulado"
    );
    assert!(
        norm_casos >= 337,
        "esperava pelo menos 337 casos de _norm, rodou {norm_casos}"
    );
    eprintln!(
        "politica: decididos={decididos} (allow={}, confirm={}, user={}, block={}), pulados_steps={pulados_steps}, keyerror_py={erros_python_keyerror}, norm={norm_casos}",
        por_nivel[0], por_nivel[1], por_nivel[2], por_nivel[3]
    );
}

/// Tabela explícita de expressões regulares que mudaram de grafia entre Python e Rust.
/// Cada entrada traz (nome_constante, padrao_python_esperado, motivo).
const EXCECOES_GRAFIA: &[(&str, &str, &str)] = &[
    (
        "_HOST",
        r"(?:[^\s/?#@]+@)?(?:(?:[\w-]+\.)+(?:[^\W\d_]{2,}|xn--[\w-]+)|(?:\d{1,3}\.){3}\d{1,3})\.?(?::\d{1,5})?",
        "texto cru: \\w do Python exclui combinantes (\\p{M}) e \\s do Python inclui \\x1c-\\x1f",
    ),
    (
        "_SCRIPT_URL",
        r"(?:javascript:|vbscript:|data:(?!\s))",
        "texto cru com re.I: Python casa i com İ/ı e s com ſ, e \\s do Python inclui \\x1c-\\x1f",
    ),
];

fn set_de_json_frozenset(val: &Value) -> BTreeSet<String> {
    assert_eq!(val["$tipo"].as_str(), Some("frozenset"));
    val["itens"]
        .as_array()
        .expect("itens de frozenset")
        .iter()
        .map(|v| v.as_str().expect("item str").to_owned())
        .collect()
}

fn set_de_slice(s: &[&str]) -> BTreeSet<String> {
    s.iter().map(|&x| x.to_owned()).collect()
}

#[test]
fn constantes_iguais_ao_python() {
    prova_constantes::compilar_todas();

    let caminho = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("provas")
        .join("constantes.jsonl");
    let conteudo = fs::read_to_string(&caminho).expect("ler provas/constantes.jsonl");

    let mut regexes_rust: BTreeMap<&str, (&str, i64)> = BTreeMap::new();
    for &(nome, pat, flags) in prova_constantes::REGEXES {
        assert!(
            regexes_rust.insert(nome, (pat, flags)).is_none(),
            "regex duplicada em prova_constantes::REGEXES: {nome}"
        );
    }

    let mut verificadas = 0usize;
    for linha in conteudo.lines() {
        if linha.trim().is_empty() {
            continue;
        }
        let obj: Value = serde_json::from_str(linha).expect("JSON válido em constantes.jsonl");
        if obj["modulo"].as_str() != Some("politica") {
            continue;
        }
        let nome = obj["constante"].as_str().expect("constante");
        let valor = &obj["valor"];

        match nome {
            "_PASSIVE" => assert_eq!(
                set_de_slice(prova_constantes::passive()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_KEYBOARD" => assert_eq!(
                set_de_slice(prova_constantes::keyboard()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_TERMINAL_APPS" => assert_eq!(
                set_de_slice(prova_constantes::terminal_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_ADMIN_APPS" => assert_eq!(
                set_de_slice(prova_constantes::admin_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_CREDENTIAL_APPS" => assert_eq!(
                set_de_slice(prova_constantes::credential_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_VAULT_APPS" => assert_eq!(
                set_de_slice(prova_constantes::vault_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_BROWSERS" => assert_eq!(
                set_de_slice(prova_constantes::browsers()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_CHAT_APPS" => assert_eq!(
                set_de_slice(prova_constantes::chat_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_START_MENU" => assert_eq!(
                set_de_slice(prova_constantes::start_menu()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_SHELL_APPS" => assert_eq!(
                set_de_slice(prova_constantes::shell_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_REMOTE_APPS" => assert_eq!(
                set_de_slice(prova_constantes::remote_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_INPUT_ROLES" => assert_eq!(
                set_de_slice(prova_constantes::input_roles()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_CLICKABLE" => assert_eq!(
                set_de_slice(prova_constantes::clickable()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_SHORT_ROLES" => assert_eq!(
                set_de_slice(prova_constantes::short_roles()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_ACTIVATABLE" => assert_eq!(
                set_de_slice(prova_constantes::activatable()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_AFFIRMATIVE" => assert_eq!(
                set_de_slice(prova_constantes::affirmative()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_NEGATIVE" => assert_eq!(
                set_de_slice(prova_constantes::negative()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_FILE_DIALOGS" => assert_eq!(
                set_de_slice(prova_constantes::file_dialogs()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_ID_HOSTS" => assert_eq!(
                set_de_slice(prova_constantes::id_hosts()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_MAIL_APPS" => assert_eq!(
                set_de_slice(prova_constantes::mail_apps()),
                set_de_json_frozenset(valor),
                "{nome}"
            ),
            "_SEARCH_SITES" => {
                assert_eq!(valor["$tipo"].as_str(), Some("tupla"));
                let py: Vec<&str> = valor["itens"]
                    .as_array()
                    .expect("itens de _SEARCH_SITES")
                    .iter()
                    .map(|v| v.as_str().expect("site str"))
                    .collect();
                assert_eq!(prova_constantes::search_sites(), py.as_slice(), "{nome}");
            }
            "_POWER" => {
                let py: BTreeMap<&str, &str> = valor
                    .as_object()
                    .expect("_POWER objeto")
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str().expect("str")))
                    .collect();
                let rs: BTreeMap<&str, &str> = prova_constantes::power().iter().copied().collect();
                assert_eq!(rs, py, "{nome}");
            }
            "_ALLOW" => {
                let campos = valor["campos"].as_object().expect("_ALLOW campos");
                let d = prova_constantes::allow_decision();
                assert_eq!(d.level.nome(), campos["level"].as_str().unwrap());
                assert_eq!(d.question, campos["question"].as_str().unwrap());
                assert_eq!(d.detail, campos["detail"].as_str().unwrap());
                assert_eq!(d.ok_label, campos["ok_label"].as_str().unwrap());
                assert_eq!(d.icon.nome(), campos["icon"].as_str().unwrap());
                assert_eq!(d.effect.nome(), campos["effect"].as_str().unwrap());
            }
            "_BY_EFFECT" => {
                let py: BTreeMap<&str, (&str, &str, &str)> = valor
                    .as_object()
                    .expect("_BY_EFFECT objeto")
                    .iter()
                    .map(|(k, v)| {
                        let itens = v["itens"].as_array().expect("tupla");
                        (
                            k.as_str(),
                            (
                                itens[0].as_str().unwrap(),
                                itens[1].as_str().unwrap(),
                                itens[2].as_str().unwrap(),
                            ),
                        )
                    })
                    .collect();
                let rs: BTreeMap<&str, (&str, &str, &str)> = prova_constantes::by_effect()
                    .iter()
                    .map(|&(e, (q, ok, ic))| (e.nome(), (q, ok, ic.nome())))
                    .collect();
                assert_eq!(rs, py, "{nome}");
            }
            "_REASON_WORDS" => {
                let py: BTreeMap<&str, (&str, &str)> = valor
                    .as_object()
                    .expect("_REASON_WORDS objeto")
                    .iter()
                    .map(|(k, v)| {
                        let itens = v["itens"].as_array().expect("tupla");
                        (
                            k.as_str(),
                            (itens[0].as_str().unwrap(), itens[1].as_str().unwrap()),
                        )
                    })
                    .collect();
                let rs: BTreeMap<&str, (&str, &str)> = prova_constantes::reason_words()
                    .iter()
                    .map(|&(e, pair)| (e.nome(), pair))
                    .collect();
                assert_eq!(rs, py, "{nome}");
            }
            "_TOPIC_BROWSER" | "_TOPIC_APP" => {
                let py: BTreeMap<&str, (&str, i64)> = valor
                    .as_object()
                    .expect("topic objeto")
                    .iter()
                    .map(|(k, v)| {
                        assert_eq!(v["$tipo"].as_str(), Some("regex"));
                        (
                            k.as_str(),
                            (v["padrao"].as_str().unwrap(), v["flags"].as_i64().unwrap()),
                        )
                    })
                    .collect();
                let spec = if nome == "_TOPIC_BROWSER" {
                    prova_constantes::topic_browser()
                } else {
                    prova_constantes::topic_app()
                };
                let rs: BTreeMap<&str, (&str, i64)> =
                    spec.iter().map(|&(k, p)| (k, (p, 32))).collect();
                assert_eq!(rs, py, "{nome}");
            }
            "_VERBS" => {
                assert_eq!(valor["$tipo"].as_str(), Some("tupla"));
                let py: Vec<(&str, &str, i64)> = valor["itens"]
                    .as_array()
                    .expect("itens _VERBS")
                    .iter()
                    .map(|item| {
                        let par = item["itens"].as_array().expect("par _VERBS");
                        (
                            par[0].as_str().unwrap(),
                            par[1]["padrao"].as_str().unwrap(),
                            par[1]["flags"].as_i64().unwrap(),
                        )
                    })
                    .collect();
                let rs_owned = prova_constantes::verbs_patterns();
                let rs: Vec<(&str, &str, i64)> = rs_owned
                    .iter()
                    .map(|(cat, pat)| (*cat, pat.as_str(), 32))
                    .collect();
                assert_eq!(rs, py, "{nome}");
            }
            _ if valor["$tipo"].as_str() == Some("regex") => {
                let py_pat = valor["padrao"].as_str().expect("padrao");
                let py_flags = valor["flags"].as_i64().expect("flags");
                let (rs_pat, rs_flags) = regexes_rust
                    .remove(nome)
                    .unwrap_or_else(|| panic!("regex {nome} ausente em prova_constantes::REGEXES"));
                assert_eq!(rs_flags, py_flags, "flags diferentes em {nome}");
                if let Some(&(_, esperado_py, _motivo)) =
                    EXCECOES_GRAFIA.iter().find(|&&(k, _, _)| k == nome)
                {
                    assert_eq!(
                        py_pat, esperado_py,
                        "padrão Python de {nome} mudou; revise EXCECOES_GRAFIA"
                    );
                } else {
                    assert_eq!(rs_pat, py_pat, "padrão diferente em {nome}");
                }
            }
            outra => panic!("constante de politica não verificada: {outra}"),
        }
        verificadas += 1;
    }

    assert!(
        regexes_rust.is_empty(),
        "regexes sobrando em prova_constantes::REGEXES: {:?}",
        regexes_rust.keys().collect::<Vec<_>>()
    );
    assert_eq!(verificadas, 68, "esperava 68 constantes de politica");
}

#[test]
fn desempenho_decisao_comum() {
    use noclip_core::contrato::{Action, Do, Place, Point};
    use std::hint::black_box;
    use std::time::Instant;

    let clique = Action::new(
        Do::Click(Place::Point(Point { x: 400, y: 300 })),
        "Abrir item",
    );
    let pergunta = Pergunta {
        action: &clique,
        app: "chrome.exe",
        title: "Notícias - Google Chrome",
        control_name: "Ler mais",
        control_role: "Hyperlink",
        is_password: false,
        focused_name: "",
        focused_role: "",
        focused_is_password: false,
        task: "abre a primeira noticia",
        typed: "",
        confirm_all: false,
    };

    // Primeira chamada: inclui inicialização preguiçosa das expressões usadas no caminho comum.
    let t0 = Instant::now();
    let d0 = decide(black_box(&pergunta));
    let primeira = t0.elapsed();
    assert_eq!(d0.level, Level::Allow);

    // Compilação total de todas as expressões da política (pior caso de primeira chamada).
    let t_all = Instant::now();
    prova_constantes::compilar_todas();
    let todas_regexes = t_all.elapsed();

    let n = 10_000u32;
    let t1 = Instant::now();
    for _ in 0..n {
        let d = decide(black_box(&pergunta));
        black_box(d);
    }
    let total = t1.elapsed();
    let media_us = total.as_secs_f64() * 1_000_000.0 / f64::from(n);

    eprintln!(
        "desempenho politica: primeira={:.3} ms, compilar_todas={:.3} ms, media({n})={:.3} us ({:.6} ms)",
        primeira.as_secs_f64() * 1000.0,
        todas_regexes.as_secs_f64() * 1000.0,
        media_us,
        media_us / 1000.0
    );

    #[cfg(not(debug_assertions))]
    assert!(
        media_us < 100.0,
        "decisão comum em release levou {media_us:.3} us (>= 100 us / 0.1 ms)"
    );
}
