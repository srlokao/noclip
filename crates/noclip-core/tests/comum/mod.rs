#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![allow(dead_code)] // Cada arquivo de teste usa uma parte.

pub mod acao;

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum Valor {
    Nulo,
    Bool(bool),
    Int(i64),
    Float(f64),
    Texto(String),
    Lista(Vec<Valor>),
    Tupla(Vec<Valor>),
    Conjunto(Vec<Valor>),
    Frozenset(Vec<Valor>),
    Mapa(Vec<(Valor, Valor)>),
    Regex {
        padrao: String,
        flags: i64,
    },
    Dataclass {
        modulo: String,
        classe: String,
        campos: HashMap<String, Valor>,
    },
}

impl Valor {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Valor::Texto(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Valor::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Valor::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Valor::Float(f) => Some(*f),
            Valor::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    pub fn as_lista(&self) -> Option<&[Valor]> {
        match self {
            Valor::Lista(v) => Some(v.as_slice()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ResultadoProva {
    Saida(Valor),
    Erro { tipo: String, mensagem: String },
}

#[derive(Debug, Clone)]
pub struct CasoProva {
    pub funcao: String,
    pub entrada: HashMap<String, Valor>,
    pub resultado: ResultadoProva,
}

fn decodificar_valor(val: &Value) -> Valor {
    match val {
        Value::Null => Valor::Nulo,
        Value::Bool(b) => Valor::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Valor::Int(i)
            } else {
                Valor::Float(n.as_f64().expect("número JSON fora de f64"))
            }
        }
        Value::String(s) => Valor::Texto(s.clone()),
        Value::Array(itens) => Valor::Lista(itens.iter().map(decodificar_valor).collect()),
        Value::Object(map) => {
            if let Some(tag) = map.get("$tipo").and_then(Value::as_str) {
                match tag {
                    "float" => {
                        let s = map
                            .get("valor")
                            .and_then(Value::as_str)
                            .expect("$tipo=float sem 'valor'");
                        let f = match s {
                            "NaN" => f64::NAN,
                            "Infinity" => f64::INFINITY,
                            "-Infinity" => f64::NEG_INFINITY,
                            outro => panic!("float especial desconhecido: {outro}"),
                        };
                        Valor::Float(f)
                    }
                    "tupla" => {
                        let itens = map
                            .get("itens")
                            .and_then(Value::as_array)
                            .expect("$tipo=tupla sem 'itens'");
                        Valor::Tupla(itens.iter().map(decodificar_valor).collect())
                    }
                    "conjunto" => {
                        let itens = map
                            .get("itens")
                            .and_then(Value::as_array)
                            .expect("$tipo=conjunto sem 'itens'");
                        Valor::Conjunto(itens.iter().map(decodificar_valor).collect())
                    }
                    "frozenset" => {
                        let itens = map
                            .get("itens")
                            .and_then(Value::as_array)
                            .expect("$tipo=frozenset sem 'itens'");
                        Valor::Frozenset(itens.iter().map(decodificar_valor).collect())
                    }
                    "regex" => {
                        let padrao = map
                            .get("padrao")
                            .and_then(Value::as_str)
                            .expect("$tipo=regex sem 'padrao'")
                            .to_string();
                        let flags = map
                            .get("flags")
                            .and_then(Value::as_i64)
                            .expect("$tipo=regex sem 'flags'");
                        Valor::Regex { padrao, flags }
                    }
                    "dataclass" => {
                        let modulo = map
                            .get("modulo")
                            .and_then(Value::as_str)
                            .expect("$tipo=dataclass sem 'modulo'")
                            .to_string();
                        let classe = map
                            .get("classe")
                            .and_then(Value::as_str)
                            .expect("$tipo=dataclass sem 'classe'")
                            .to_string();
                        let campos_obj = map
                            .get("campos")
                            .and_then(Value::as_object)
                            .expect("$tipo=dataclass sem 'campos'");
                        let campos = campos_obj
                            .iter()
                            .map(|(k, v)| (k.clone(), decodificar_valor(v)))
                            .collect();
                        Valor::Dataclass {
                            modulo,
                            classe,
                            campos,
                        }
                    }
                    "dict" => {
                        let pares = map
                            .get("pares")
                            .and_then(Value::as_array)
                            .expect("$tipo=dict sem 'pares'");
                        let mut out = Vec::with_capacity(pares.len());
                        for par in pares {
                            let arr = par.as_array().expect("par inválido em $tipo=dict");
                            assert_eq!(arr.len(), 2, "par em $tipo=dict deve ter 2 elementos");
                            out.push((decodificar_valor(&arr[0]), decodificar_valor(&arr[1])));
                        }
                        Valor::Mapa(out)
                    }
                    outro => panic!("$tipo desconhecido nas provas: {outro}"),
                }
            } else {
                let pares = map
                    .iter()
                    .map(|(k, v)| (Valor::Texto(k.clone()), decodificar_valor(v)))
                    .collect();
                Valor::Mapa(pares)
            }
        }
    }
}

fn ler_arquivo_jsonl(caminho: &Path, destino: &mut Vec<CasoProva>) {
    let conteudo = fs::read_to_string(caminho)
        .unwrap_or_else(|e| panic!("falha ao ler {}: {e}", caminho.display()));

    for (idx, linha) in conteudo.lines().enumerate() {
        if linha.trim().is_empty() {
            continue;
        }
        let obj: Value = serde_json::from_str(linha).unwrap_or_else(|e| {
            panic!(
                "JSON inválido em {} linha {}: {e}",
                caminho.display(),
                idx + 1
            )
        });
        let map = obj.as_object().unwrap_or_else(|| {
            panic!(
                "linha {} de {} não é um objeto JSON",
                idx + 1,
                caminho.display()
            )
        });

        let funcao = map
            .get("funcao")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("falta 'funcao' em {} linha {}", caminho.display(), idx + 1))
            .to_string();

        let entrada_obj = map
            .get("entrada")
            .and_then(Value::as_object)
            .unwrap_or_else(|| {
                panic!("falta 'entrada' em {} linha {}", caminho.display(), idx + 1)
            });
        let entrada = entrada_obj
            .iter()
            .map(|(k, v)| (k.clone(), decodificar_valor(v)))
            .collect();

        let resultado = if let Some(erro_val) = map.get("erro") {
            let erro_obj = erro_val.as_object().expect("'erro' deve ser um objeto");
            let tipo = erro_obj
                .get("tipo")
                .and_then(Value::as_str)
                .expect("'erro' sem 'tipo'")
                .to_string();
            let mensagem = erro_obj
                .get("mensagem")
                .and_then(Value::as_str)
                .expect("'erro' sem 'mensagem'")
                .to_string();
            ResultadoProva::Erro { tipo, mensagem }
        } else {
            let saida = map.get("saida").unwrap_or_else(|| {
                panic!(
                    "falta 'saida' ou 'erro' em {} linha {}",
                    caminho.display(),
                    idx + 1
                )
            });
            ResultadoProva::Saida(decodificar_valor(saida))
        };

        destino.push(CasoProva {
            funcao,
            entrada,
            resultado,
        });
    }
}

fn pasta_provas_padrao() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("provas")
}

/// Lê `provas/<modulo>.jsonl` (quando existir) e também `<NOCLIP_PROVAS_EXTRA>/<modulo>.jsonl`
/// quando a variável de ambiente `NOCLIP_PROVAS_EXTRA` estiver definida e o arquivo existir.
pub fn ler_provas(modulo: &str) -> Vec<CasoProva> {
    let mut casos = Vec::new();
    let nome_arquivo = format!("{modulo}.jsonl");

    let padrao = pasta_provas_padrao().join(&nome_arquivo);
    if padrao.is_file() {
        ler_arquivo_jsonl(&padrao, &mut casos);
    }

    if let Ok(extra_dir) = std::env::var("NOCLIP_PROVAS_EXTRA")
        && !extra_dir.is_empty()
    {
        let extra = PathBuf::from(extra_dir).join(&nome_arquivo);
        if extra.is_file() {
            ler_arquivo_jsonl(&extra, &mut casos);
        }
    }

    casos
}

/// As provas gravadas do módulo mais as de `<modulo>_unicode.jsonl` (caracteres incomuns ao lado
/// das palavras das regras). Falha se o segundo arquivo sumir ou encolher.
pub fn ler_provas_com_unicode(modulo: &str) -> Vec<CasoProva> {
    let mut casos = ler_provas(modulo);
    let unicode = ler_provas(&format!("{modulo}_unicode"));
    assert!(
        unicode.len() >= 2_500,
        "faltam casos em {modulo}_unicode.jsonl"
    );
    casos.extend(unicode);
    casos
}
