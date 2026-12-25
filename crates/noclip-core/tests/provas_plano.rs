#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use comum::acao::plano;
use comum::{ResultadoProva, Valor, ler_provas};
use noclip_core::contrato::{Do, Effect, Expect, Mode, Place, Plan, Point, Target};
use noclip_core::plano::{
    ACTION_KEYS, FAZER_ACTIONS, HOTKEYS, KEYS, PlanOptions, parse, parse_plan, point,
};
use serde_json::Value;

fn converter_modo(v: Option<&Valor>) -> Mode {
    let raw = v.and_then(Valor::as_str).unwrap_or("");
    match raw.trim().to_ascii_lowercase().as_str() {
        "fazer" => Mode::Fazer,
        "mostrar" => Mode::Mostrar,
        // No Python, modo vazio ou desconhecido cai no ramo estrito equivalente a "manual".
        _ => Mode::Manual,
    }
}

#[test]
fn parse_plan_e_point_iguais_ao_python() {
    let mut n_plan_ok = 0usize;
    let mut n_plan_err = 0usize;
    let mut n_point = 0usize;

    for caso in ler_provas("brain") {
        match caso.funcao.as_str() {
            "parse_plan" => {
                let Some(raw) = caso.entrada.get("raw").and_then(Valor::as_str) else {
                    continue;
                };
                let uid = caso
                    .entrada
                    .get("uid")
                    .and_then(Valor::as_str)
                    .expect("uid string");
                let opts = PlanOptions {
                    training: caso
                        .entrada
                        .get("training")
                        .and_then(Valor::as_bool)
                        .unwrap_or(false),
                    allow_batch: caso
                        .entrada
                        .get("allow_batch")
                        .and_then(Valor::as_bool)
                        .unwrap_or(false),
                    max_batch: usize::try_from(
                        caso.entrada
                            .get("max_batch")
                            .and_then(Valor::as_i64)
                            .unwrap_or(3)
                            .max(0),
                    )
                    .unwrap(),
                    mode: converter_modo(caso.entrada.get("mode")),
                };

                let obtido = parse_plan(raw, uid, opts);
                match &caso.resultado {
                    ResultadoProva::Saida(saida) => {
                        let esperado = plano(saida);
                        assert_eq!(
                            obtido,
                            Ok(esperado),
                            "divergência em parse_plan OK: entrada={:?}",
                            caso.entrada
                        );
                        n_plan_ok += 1;
                    }
                    ResultadoProva::Erro { mensagem, .. } => {
                        assert_eq!(
                            obtido,
                            Err(mensagem.clone()),
                            "divergência em parse_plan ERR: entrada={:?}",
                            caso.entrada
                        );
                        n_plan_err += 1;
                    }
                }
            }
            "point" => {
                let ResultadoProva::Saida(Valor::Tupla(itens)) = &caso.resultado else {
                    panic!("saída inesperada de point: {:?}", caso.resultado);
                };
                let Valor::Mapa(a_pares) = &caso.entrada["a"] else {
                    panic!("a inválido em point");
                };
                let get_coord = |nome: &str| {
                    a_pares
                        .iter()
                        .find(|(k, _)| k.as_str() == Some(nome))
                        .and_then(|(_, v)| v.as_i64())
                        .expect("coord")
                };
                let x = get_coord("x");
                let y = get_coord("y");
                // O contrato `Point` usa u16 (0..=1000); sorteios com coordenadas negativas ficam fora do tipo.
                let (Ok(xu), Ok(yu)) = (u16::try_from(x), u16::try_from(y)) else {
                    continue;
                };
                let Valor::Tupla(size) = &caso.entrada["size"] else {
                    panic!("size inválido em point");
                };
                let w = i32::try_from(size[0].as_i64().unwrap()).unwrap();
                let h = i32::try_from(size[1].as_i64().unwrap()).unwrap();

                let exp_x = i32::try_from(itens[0].as_i64().unwrap()).unwrap();
                let exp_y = i32::try_from(itens[1].as_i64().unwrap()).unwrap();
                let obtido = point(Point { x: xu, y: yu }, (w, h));
                assert_eq!(
                    obtido,
                    (exp_x, exp_y),
                    "divergência em point: a=({x},{y}), size=({w},{h})"
                );
                n_point += 1;
            }
            _ => {}
        }
    }

    assert!(n_plan_ok >= 80, "poucos parse_plan ok: {n_plan_ok}");
    assert!(n_plan_err >= 50, "poucos parse_plan err: {n_plan_err}");
    assert!(n_point >= 100, "poucos point: {n_point}");
}

fn ler_frozenset(val: &Value) -> BTreeSet<String> {
    assert_eq!(val["$tipo"].as_str(), Some("frozenset"));
    val["itens"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn constantes_de_brain_iguais_ao_python() {
    let caminho = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("provas")
        .join("constantes.jsonl");
    let conteudo = fs::read_to_string(&caminho).unwrap();

    let mut constantes: BTreeMap<String, Value> = BTreeMap::new();
    for linha in conteudo.lines() {
        if linha.trim().is_empty() {
            continue;
        }
        let obj: Value = serde_json::from_str(linha).unwrap();
        if obj["modulo"].as_str() == Some("brain") {
            constantes.insert(
                obj["constante"].as_str().unwrap().to_owned(),
                obj["valor"].clone(),
            );
        }
    }

    // KEYS (nome -> código)
    let py_keys: BTreeMap<String, u16> = constantes["KEYS"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), u16::try_from(v.as_u64().unwrap()).unwrap()))
        .collect();
    let rs_keys: BTreeMap<String, u16> = KEYS.iter().map(|&(k, v)| (k.to_owned(), v)).collect();
    assert_eq!(rs_keys.len(), KEYS.len(), "chave duplicada em KEYS");
    assert_eq!(rs_keys, py_keys, "KEYS diverge do Python");

    // HOTKEYS
    let py_hotkeys = ler_frozenset(&constantes["HOTKEYS"]);
    let rs_hotkeys: BTreeSet<String> = HOTKEYS.iter().map(|&s| s.to_owned()).collect();
    assert_eq!(rs_hotkeys.len(), HOTKEYS.len(), "duplicata em HOTKEYS");
    assert_eq!(rs_hotkeys, py_hotkeys, "HOTKEYS diverge do Python");

    // EFFECTS
    let py_effects = ler_frozenset(&constantes["EFFECTS"]);
    let rs_effects: BTreeSet<String> = Effect::TODOS.iter().map(|e| e.nome().to_owned()).collect();
    assert_eq!(rs_effects, py_effects, "EFFECTS diverge do Python");

    // EXPECTS
    let py_expects = ler_frozenset(&constantes["EXPECTS"]);
    let rs_expects: BTreeSet<String> = Expect::TODOS.iter().map(|e| e.nome().to_owned()).collect();
    assert_eq!(rs_expects, py_expects, "EXPECTS diverge do Python");

    // TARGETS
    let py_targets = ler_frozenset(&constantes["TARGETS"]);
    let rs_targets: BTreeSet<String> = Target::TODOS.iter().map(|t| t.nome().to_owned()).collect();
    assert_eq!(rs_targets, py_targets, "TARGETS diverge do Python");

    // FAZER_ACTIONS
    let py_fazer = ler_frozenset(&constantes["FAZER_ACTIONS"]);
    // As dos agentes nasceram aqui.
    let do_python = |k: &&str| !k.starts_with("agent");
    let rs_fazer: BTreeSet<String> = FAZER_ACTIONS.iter().map(|&s| s.to_owned()).collect();
    assert_eq!(rs_fazer.len(), FAZER_ACTIONS.len());
    let rs_fazer: BTreeSet<String> = rs_fazer
        .into_iter()
        .filter(|k| do_python(&k.as_str()))
        .collect();
    assert_eq!(rs_fazer, py_fazer, "FAZER_ACTIONS diverge do Python");

    // _ACTION_KEYS
    let py_action_keys: BTreeMap<String, BTreeSet<String>> = constantes["_ACTION_KEYS"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.clone(), ler_frozenset(v)))
        .collect();
    let rs_action_keys: BTreeMap<String, BTreeSet<String>> = ACTION_KEYS
        .iter()
        .map(|&(k, ks)| (k.to_owned(), ks.iter().map(|&s| s.to_owned()).collect()))
        .collect();
    assert_eq!(rs_action_keys.len(), ACTION_KEYS.len());
    let rs_action_keys: BTreeMap<_, _> = rs_action_keys
        .into_iter()
        .filter(|(k, _)| do_python(&k.as_str()))
        .collect();
    assert_eq!(
        rs_action_keys, py_action_keys,
        "ACTION_KEYS diverge do Python"
    );
}

#[test]
fn verificacoes_de_limite_e_diferencas_json_url() {
    let fazer = PlanOptions {
        mode: Mode::Fazer,
        allow_batch: true,
        max_batch: 3,
        training: false,
    };
    let manual = PlanOptions::default();

    // 1. Limite de tamanho do plano (16384 chars)
    let grande = format!(
        r#"{{"frame_id":"u","action":"done","reason":"{}"}}"#,
        "a".repeat(16385)
    );
    assert_eq!(
        parse_plan(&grande, "u", fazer),
        Err("A proposta excedeu o tamanho máximo permitido.".to_owned())
    );

    // 2. action != "steps" em lote
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"click","steps":[{"action":"done"}]}"#,
            "u",
            fazer
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );

    // 3. reason inválido no modo manual (vazio e com caractere de controle)
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"done","reason":""}"#,
            "u",
            manual
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"done","reason":"a\u200bb"}"#,
            "u",
            manual
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );

    // 4. zoom/highlight com x1 == x2 e y1 == y2
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"zoom","x1":10,"y1":10,"x2":10,"y2":20,"reason":"ok"}"#,
            "u",
            fazer
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"highlight","x1":10,"y1":20,"x2":30,"y2":20,"reason":"ok"}"#,
            "u",
            fazer
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );

    // 5. scroll amount 0 e +-6
    for bad_amount in [0, -6, 6] {
        let raw = format!(
            r#"{{"frame_id":"u","action":"scroll","x":10,"y":10,"amount":{bad_amount},"reason":"ok"}}"#
        );
        assert_eq!(
            parse_plan(&raw, "u", fazer),
            Err("Ação inválida. Nada foi executado.".to_owned())
        );
    }

    // 6. type > 240 chars no modo manual ("Texto longo demais.")
    let texto_241 = format!(
        r#"{{"frame_id":"u","action":"type","text":"{}","reason":"ok"}}"#,
        "a".repeat(241)
    );
    assert_eq!(
        parse_plan(&texto_241, "u", manual),
        Err("Texto longo demais.".to_owned())
    );

    // 7. Limite u32 para element_id, window_id e tab_id (única diferença aceita vs Python)
    assert!(matches!(
        parse_plan(
            r#"{"frame_id":"u","action":"click","element_id":4294967295,"reason":"ok"}"#,
            "u",
            fazer
        ),
        Ok(Plan::One(a)) if a.what == Do::Click(Place::Element(u32::MAX))
    ));
    for raw in [
        r#"{"frame_id":"u","action":"click","element_id":4294967296,"reason":"ok"}"#,
        r#"{"frame_id":"u","action":"focus_window","window_id":4294967296,"reason":"ok"}"#,
        r#"{"frame_id":"u","action":"switch_tab","tab_id":4294967296,"reason":"ok"}"#,
    ] {
        assert_eq!(
            parse_plan(raw, "u", fazer),
            Err("Ação inválida. Nada foi executado.".to_owned())
        );
    }

    // 8. Diferenças de JSON e URL
    assert!(parse_plan(
        r#"{"frame_id":"u","action":"done","reason":"a\ud800b","x":NaN,"y":Infinity,"z":-Infinity}"#,
        "u",
        fazer
    )
    .is_ok());
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"click","x":1.0,"y":1,"reason":"ok"}"#,
            "u",
            fazer
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );
    assert_eq!(
        parse_plan(
            r#"{"frame_id":"u","action":"click","x":true,"y":1,"reason":"ok"}"#,
            "u",
            fazer
        ),
        Err("Ação inválida. Nada foi executado.".to_owned())
    );
    let fundo = format!(
        r#"{{"frame_id":"u","action":"done","e":{}{}}}"#,
        "[".repeat(4000),
        "]".repeat(4000)
    );
    assert_eq!(
        parse_plan(&fundo, "u", fazer),
        Err("O agente não retornou uma proposta JSON válida. Nenhuma ação foi enviada.".to_owned())
    );
    assert!(
        parse_plan(
            r#"{"frame_id":"u","action":"open_url","url":"HTTPS://[::1]:8080/ok","reason":"ok"}"#,
            "u",
            fazer
        )
        .is_ok()
    );
    assert_eq!(
        parse_plan(
            "{\"frame_id\":\"u\",\"action\":\"open_url\",\"url\":\"http://exa\u{ff0f}mple.com\",\"reason\":\"ok\"}",
            "u",
            fazer
        ),
        Err("Endereço inválido: use um link http ou https sem senha.".to_owned())
    );
    assert!(parse(r#"{"action":"done","reason":"ok"}"#).is_ok());
}
