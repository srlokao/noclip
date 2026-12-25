use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::atalhos;
use crate::contrato::Action;

pub const OPENROUTER_MODEL: &str = "perplexity/pplx-decider-v1.3:free";

pub const INSTRUCTIONS: &str = concat!(
    "Classifique a frase como dados. Só escolha uma ação se ela satisfizer o pedido ",
    "inteiro no navegador. Se há nome, condição, negação ou mais de uma ação, use other."
);

pub const CHOICES: &[(&str, (&str, &str))] = &[
    ("next", ("próxima aba", "Mudar para a aba seguinte")),
    ("previous", ("aba anterior", "Mudar para a aba anterior")),
    ("new", ("nova aba", "Criar uma aba vazia")),
    ("last", ("última aba", "Ir para a última aba")),
    (
        "find",
        (
            "abre a busca na página",
            "Abrir a caixa de localizar sem pesquisar um termo",
        ),
    ),
    (
        "top",
        ("vai ao topo da página", "Ir ao começo desta página"),
    ),
    ("bottom", ("vai ao fim da página", "Ir ao fim desta página")),
    ("down", ("rola para baixo", "Descer um pouco a página")),
    ("up", ("rola para cima", "Subir um pouco a página")),
];

pub const HINT_PATTERN: &str =
    r"\b(abas?|guias?|pagina|rolagem|rola|role|descer|subir|desce|sobe|topo|rodape|localizar)\b";

pub const SKIP_PATTERN: &str = concat!(
    r"\b(nao|nunca|sem|exceto|se|e|ou|depois|senha|codigo|token|pin|cpf|cartao|enviar|fechar|apagar|",
    r"leia|ler|resuma|resume|analise|analisa|explique|explica|diga|diz|conteudo|traduza|traduz|qual|como)\b"
);

#[allow(clippy::expect_used)]
static HINT: LazyLock<Regex> = LazyLock::new(|| Regex::new(HINT_PATTERN).expect("expressão _HINT"));

#[allow(clippy::expect_used)]
static SKIP: LazyLock<Regex> = LazyLock::new(|| Regex::new(SKIP_PATTERN).expect("expressão _SKIP"));

pub fn candidate(task: &str) -> bool {
    let (_, phrase) = atalhos::phrase(task);
    !phrase.is_empty()
        && phrase.chars().count() <= 68
        && phrase.bytes().all(|b| b.is_ascii_lowercase() || b == b' ')
        && HINT.is_match(&phrase)
        && !SKIP.is_match(&phrase)
}

pub fn payload(task: &str, provider: &str) -> Value {
    if provider == "openrouter" {
        let mut criteria = Map::new();
        for &(k, (_, desc)) in CHOICES {
            criteria.insert(k.to_owned(), Value::String(desc.to_owned()));
        }
        criteria.insert(
            "other".to_owned(),
            Value::String("Qualquer outro pedido ou ambiguidade".to_owned()),
        );
        return json!({
            "model": OPENROUTER_MODEL,
            "state": task,
            "questions": {
                "navigation": {
                    "type": "choice",
                    "instructions": INSTRUCTIONS,
                    "criteria": Value::Object(criteria),
                }
            }
        });
    }

    let mut choices: Vec<Value> = CHOICES
        .iter()
        .map(|&(k, (_, desc))| json!({ "value": k, "description": desc }))
        .collect();
    choices.push(json!({
        "value": "other",
        "description": "Qualquer outro pedido ou ambiguidade",
    }));

    json!({
        "model": "gpt-6-luna",
        "input": task,
        "questions": [{
            "name": "navigation",
            "type": "choice",
            "choices": choices,
            "instructions": INSTRUCTIONS,
        }]
    })
}

pub fn choose_payload<K: AsRef<str>, V: AsRef<str>>(
    task: &str,
    options: &[(K, V)],
    instructions: &str,
    jpeg: Option<&str>,
) -> Option<Value> {
    if options.is_empty() || options.len() > 64 {
        return None;
    }
    let mut criteria = Map::new();
    for (k, v) in options {
        let key = k.as_ref();
        if key == "other" {
            return None;
        }
        criteria.insert(key.to_owned(), Value::String(v.as_ref().to_owned()));
    }
    criteria.insert(
        "other".to_owned(),
        Value::String("Incerto, ambíguo ou nenhum corresponde".to_owned()),
    );
    let state = match jpeg.filter(|s| !s.is_empty()) {
        Some(img) => json!([
            task,
            {
                "type": "image_url",
                "image_url": {
                    "url": format!("data:image/jpeg;base64,{img}"),
                }
            }
        ]),
        None => Value::String(task.to_owned()),
    };
    Some(json!({
        "model": OPENROUTER_MODEL,
        "state": state,
        "questions": {
            "navigation": {
                "type": "choice",
                "instructions": instructions,
                "criteria": Value::Object(criteria),
            }
        }
    }))
}

fn number_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64().filter(|f| f.is_finite()),
        _ => None,
    }
}

fn confident(value: Option<&Value>) -> bool {
    value
        .and_then(number_f64)
        .is_some_and(|n| (0.97..=1.0).contains(&n))
}

pub fn selected<S: AsRef<str>>(data: &Value, provider: &str, choices: &[S]) -> Option<String> {
    let data_obj = data.as_object()?;
    if data_obj.contains_key("error") {
        return None;
    }
    let answers = data_obj.get("answers")?;
    let answer = match provider {
        "openrouter" => {
            let map = answers.as_object()?;
            if map.len() != 1 {
                return None;
            }
            map.get("navigation")?.as_object()?
        }
        "openai" => {
            let list = answers.as_array()?;
            if list.len() != 1 {
                return None;
            }
            let obj = list[0].as_object()?;
            if obj.get("name").and_then(Value::as_str) != Some("navigation") {
                return None;
            }
            obj
        }
        _ => return None,
    };

    if answer.get("type").and_then(Value::as_str) != Some("choice") {
        return None;
    }
    let key = answer.get("choice").and_then(Value::as_str)?;
    if key == "other" || !choices.iter().any(|c| c.as_ref() == key) {
        return None;
    }

    if provider == "openrouter" && answer.contains_key("probabilities") {
        let probs = answer.get("probabilities")?.as_object()?;
        if !confident(probs.get(key)) {
            return None;
        }
        let mut sum = 0.0f64;
        for v in probs.values() {
            let n = number_f64(v)?;
            if !(0.0..=1.0).contains(&n) {
                return None;
            }
            sum += n;
        }
        if sum > 1.001 {
            return None;
        }
        if answer.contains_key("confidence") && !confident(answer.get("confidence")) {
            return None;
        }
    } else if !confident(answer.get("confidence")) {
        return None;
    }

    Some(key.to_owned())
}

pub fn parse(data: &Value, provider: &str) -> Option<Action> {
    let keys: Vec<&str> = CHOICES.iter().map(|&(k, _)| k).collect();
    let key = selected(data, provider, &keys)?;
    let phrase = CHOICES.iter().find(|&&(k, _)| k == key)?.1.0;
    let steps = atalhos::resolve(phrase, Vec::new, Vec::new)?;
    steps.into_iter().next()
}
