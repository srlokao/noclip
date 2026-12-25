#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod comum;

use std::collections::HashMap;
use std::fs;
use std::path::Path;

use comum::{CasoProva, ResultadoProva, Valor, acao};
use noclip_core::decisoes::{
    CHOICES, HINT_PATTERN, INSTRUCTIONS, OPENROUTER_MODEL, SKIP_PATTERN, candidate, choose_payload,
    parse, payload, selected,
};
use serde_json::{Map, Number, Value, json};

fn exigir_saida(caso: &CasoProva) -> &Valor {
    match &caso.resultado {
        ResultadoProva::Saida(v) => v,
        ResultadoProva::Erro { tipo, mensagem } => panic!(
            "função={} entrada={:?}: o Python deu erro ({tipo}: {mensagem})",
            caso.funcao, caso.entrada
        ),
    }
}

fn valor_para_json(v: &Valor) -> Value {
    match v {
        Valor::Nulo => Value::Null,
        Valor::Bool(b) => Value::Bool(*b),
        Valor::Int(i) => Value::Number(Number::from(*i)),
        Valor::Float(f) => Number::from_f64(*f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        Valor::Texto(s) => Value::String(s.clone()),
        Valor::Lista(itens)
        | Valor::Tupla(itens)
        | Valor::Conjunto(itens)
        | Valor::Frozenset(itens) => Value::Array(itens.iter().map(valor_para_json).collect()),
        Valor::Mapa(pares) => {
            let mut map = Map::new();
            for (k, val) in pares {
                let chave = match k {
                    Valor::Texto(s) => s.clone(),
                    outro => format!("{outro:?}"),
                };
                map.insert(chave, valor_para_json(val));
            }
            Value::Object(map)
        }
        Valor::Regex { padrao, flags } => json!({ "padrao": padrao, "flags": flags }),
        Valor::Dataclass {
            modulo,
            classe,
            campos,
        } => {
            let mut map = Map::new();
            for (k, val) in campos {
                map.insert(k.clone(), valor_para_json(val));
            }
            json!({ "modulo": modulo, "classe": classe, "campos": map })
        }
    }
}

fn ler_constantes_decisoes() -> HashMap<String, Value> {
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
        if obj.get("modulo").and_then(Value::as_str) == Some("decisoes") {
            let nome = obj["constante"].as_str().unwrap().to_owned();
            mapa.insert(nome, obj["valor"].clone());
        }
    }
    mapa
}

#[test]
fn confere_provas_gravadas_de_decisoes() {
    let mut contagem_candidate = 0usize;
    let mut contagem_payload = 0usize;
    let mut contagem_selected = 0usize;
    let mut contagem_parse = 0usize;

    for caso in comum::ler_provas("decisoes") {
        match caso.funcao.as_str() {
            "candidate" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let esperado = exigir_saida(&caso).as_bool().unwrap();
                let obtido = candidate(task);
                assert_eq!(obtido, esperado, "divergência em candidate | task={task:?}");
                contagem_candidate += 1;
            }
            "payload" => {
                let task = caso.entrada.get("task").and_then(Valor::as_str).unwrap();
                let provider = caso
                    .entrada
                    .get("provider")
                    .and_then(Valor::as_str)
                    .unwrap();
                let esperado = valor_para_json(exigir_saida(&caso));
                let obtido = payload(task, provider);
                assert_eq!(
                    obtido, esperado,
                    "divergência em payload | task={task:?} | provider={provider:?}"
                );
                contagem_payload += 1;
            }
            "selected" => {
                let data = valor_para_json(caso.entrada.get("data").unwrap());
                let provider = caso
                    .entrada
                    .get("provider")
                    .and_then(Valor::as_str)
                    .unwrap();
                let choices: Vec<String> = match caso.entrada.get("choices").unwrap() {
                    Valor::Mapa(pares) => pares
                        .iter()
                        .filter_map(|(k, _)| k.as_str().map(str::to_owned))
                        .collect(),
                    outro => panic!("choices inesperado: {outro:?}"),
                };
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    Valor::Texto(s) => Some(s.clone()),
                    outro => panic!("saída inesperada de selected: {outro:?}"),
                };
                let obtido = selected(&data, provider, &choices);
                assert_eq!(
                    obtido, esperado,
                    "divergência em selected | data={data:?} | provider={provider:?}"
                );
                contagem_selected += 1;
            }
            "parse" => {
                let data = valor_para_json(caso.entrada.get("data").unwrap());
                let provider = caso
                    .entrada
                    .get("provider")
                    .and_then(Valor::as_str)
                    .unwrap();
                let esperado = match exigir_saida(&caso) {
                    Valor::Nulo => None,
                    outro => Some(acao::acao(outro)),
                };
                let obtido = parse(&data, provider);
                assert_eq!(
                    obtido, esperado,
                    "divergência em parse | data={data:?} | provider={provider:?}"
                );
                contagem_parse += 1;
            }
            _ => {}
        }
    }

    assert!(contagem_candidate > 0, "nenhum caso de candidate foi lido");
    assert!(contagem_payload > 0, "nenhum caso de payload foi lido");
    assert!(contagem_selected > 0, "nenhum caso de selected foi lido");
    assert!(contagem_parse > 0, "nenhum caso de parse foi lido");
}

#[test]
fn confere_constantes_de_decisoes() {
    let constantes = ler_constantes_decisoes();

    assert_eq!(
        constantes["OPENROUTER_MODEL"].as_str(),
        Some(OPENROUTER_MODEL)
    );
    assert_eq!(constantes["_INSTRUCTIONS"].as_str(), Some(INSTRUCTIONS));

    let hint = &constantes["_HINT"];
    assert_eq!(hint["$tipo"].as_str(), Some("regex"));
    assert_eq!(hint["padrao"].as_str(), Some(HINT_PATTERN));
    assert_eq!(hint["flags"].as_i64(), Some(32));

    let skip = &constantes["_SKIP"];
    assert_eq!(skip["$tipo"].as_str(), Some("regex"));
    assert_eq!(skip["padrao"].as_str(), Some(SKIP_PATTERN));
    assert_eq!(skip["flags"].as_i64(), Some(32));

    // Compara `_CHOICES` item a item (chaves, textos e quantidade).
    let py_choices = constantes["_CHOICES"].as_object().unwrap();
    assert_eq!(py_choices.len(), CHOICES.len());
    for &(k, (frase, desc)) in CHOICES {
        let item = py_choices
            .get(k)
            .unwrap_or_else(|| panic!("chave {k:?} ausente em _CHOICES do Python"));
        assert_eq!(item["$tipo"].as_str(), Some("tupla"));
        let itens = item["itens"].as_array().unwrap();
        assert_eq!(itens.len(), 2);
        assert_eq!(itens[0].as_str(), Some(frase));
        assert_eq!(itens[1].as_str(), Some(desc));
    }

    // Confere também a ordem exata no payload OpenAI (que preserva a ordem de `_CHOICES`).
    let p = payload("teste", "openai");
    let ordem_choices: Vec<&str> = p["questions"][0]["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["value"].as_str().unwrap())
        .collect();
    assert_eq!(
        ordem_choices,
        vec![
            "next", "previous", "new", "last", "find", "top", "bottom", "down", "up", "other"
        ]
    );
}

#[test]
fn recusas_dirigidas_de_selected() {
    let choices = ["next", "previous"];

    // true no lugar de número
    let bool_conf = json!({"answers": [{"type": "choice", "name": "navigation", "choice": "next", "confidence": true}]});
    assert_eq!(selected(&bool_conf, "openai", &choices), None);

    // probabilidade negativa ou > 1
    let neg_prob = json!({"answers": {"navigation": {"type": "choice", "choice": "next", "probabilities": {"next": 0.99, "other": -0.01}}}});
    assert_eq!(selected(&neg_prob, "openrouter", &choices), None);

    let gt1_prob = json!({"answers": {"navigation": {"type": "choice", "choice": "next", "probabilities": {"next": 1.0001}}}});
    assert_eq!(selected(&gt1_prob, "openrouter", &choices), None);

    // soma > 1.001
    let sum_over = json!({"answers": {"navigation": {"type": "choice", "choice": "next", "probabilities": {"next": 0.99, "other": 0.02}}}});
    assert_eq!(selected(&sum_over, "openrouter", &choices), None);

    // soma exatamente 1.001 é aceita
    let sum_ok = json!({"answers": {"navigation": {"type": "choice", "choice": "next", "probabilities": {"next": 0.99, "other": 0.011}}}});
    assert_eq!(
        selected(&sum_ok, "openrouter", &choices).as_deref(),
        Some("next")
    );

    // chave a mais em answers do openrouter
    let extra_key = json!({"answers": {"navigation": {"type": "choice", "choice": "next", "confidence": 0.99}, "extra": {}}});
    assert_eq!(selected(&extra_key, "openrouter", &choices), None);

    // campo error presente (mesmo null)
    let has_error = json!({"error": null, "answers": [{"type": "choice", "name": "navigation", "choice": "next", "confidence": 0.99}]});
    assert_eq!(selected(&has_error, "openai", &choices), None);
}

#[test]
fn choose_payload_com_e_sem_imagem_e_recusas() {
    let vazio: &[(&str, &str)] = &[];
    assert_eq!(choose_payload("t", vazio, "inst", None), None);
    assert_eq!(choose_payload("t", &[("other", "x")], "inst", None), None);
    let demais: Vec<(String, String)> = (0..65)
        .map(|i| (format!("k{i}"), format!("v{i}")))
        .collect();
    assert_eq!(choose_payload("t", &demais, "inst", None), None);

    let sem_img = choose_payload("abrir", &[("1", "Botão A")], "Escolha um", None).unwrap();
    assert_eq!(sem_img["model"], OPENROUTER_MODEL);
    assert_eq!(sem_img["state"], "abrir");
    assert_eq!(
        sem_img["questions"]["navigation"]["criteria"]["other"],
        "Incerto, ambíguo ou nenhum corresponde"
    );
    assert_eq!(
        sem_img["questions"]["navigation"]["criteria"]["1"],
        "Botão A"
    );
    assert_eq!(
        sem_img["questions"]["navigation"]["instructions"],
        "Escolha um"
    );

    let com_img_vazia =
        choose_payload("abrir", &[("1", "Botão A")], "Escolha um", Some("")).unwrap();
    assert_eq!(com_img_vazia, sem_img);

    let com_img = choose_payload("abrir", &[("1", "Botão A")], "Escolha um", Some("AAAA")).unwrap();
    assert_eq!(
        com_img["state"],
        json!([
            "abrir",
            {"type": "image_url", "image_url": {"url": "data:image/jpeg;base64,AAAA"}}
        ])
    );
}
