use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Map, Value};

use crate::config::{Config, parse_objeto_json, py_strip, valor_para_i64};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Estado {
    pub logged_in: bool,
    pub x: Option<i32>,
    pub y: Option<i32>,
    /// `None` quando a pessoa ainda não escolheu: vale o `mode_default` da configuração.
    pub mode: Option<String>,
    pub visible_in_capture: bool,
    /// `None` quando a pessoa ainda não escolheu: vale o `reduced_motion` da configuração.
    pub reduced_motion: Option<bool>,
    desconhecidas: BTreeMap<String, Value>,
}

impl Estado {
    pub fn ler(texto: &str) -> Estado {
        let Some(objeto) = parse_objeto_json(texto) else {
            return Estado::default();
        };

        let mut estado = Estado::default();

        for (chave, valor) in objeto {
            match chave.as_str() {
                "logged_in" => {
                    if let Some(b) = valor.as_bool() {
                        estado.logged_in = b;
                    }
                }
                "x" => {
                    if let Some(n) = valor_para_i64(&valor) {
                        estado.x = Some(saturar_i32(n));
                    }
                }
                "y" => {
                    if let Some(n) = valor_para_i64(&valor) {
                        estado.y = Some(saturar_i32(n));
                    }
                }
                "mode" => {
                    if let Some(s) = valor.as_str() {
                        let normalizado = py_strip(&s.to_lowercase()).to_owned();
                        if matches!(normalizado.as_str(), "fazer" | "mostrar" | "manual") {
                            estado.mode = Some(normalizado);
                        }
                    }
                }
                "visible_in_capture" => {
                    if let Some(b) = valor.as_bool() {
                        estado.visible_in_capture = b;
                    }
                }
                "reduced_motion" => {
                    if let Some(b) = valor.as_bool() {
                        estado.reduced_motion = Some(b);
                    }
                }
                _ => {
                    estado.desconhecidas.insert(chave, valor);
                }
            }
        }

        estado
    }

    pub fn carregar(caminho: &Path) -> Estado {
        match fs::read_to_string(caminho) {
            Ok(texto) => Self::ler(&texto),
            Err(_) => Estado::default(),
        }
    }

    pub fn desconhecidas(&self) -> &BTreeMap<String, Value> {
        &self.desconhecidas
    }

    pub fn modo<'a>(&'a self, config: &'a Config) -> &'a str {
        self.mode.as_deref().unwrap_or(&config.mode_default)
    }

    pub fn movimento_reduzido(&self, config: &Config) -> bool {
        self.reduced_motion.unwrap_or(config.reduced_motion)
    }

    pub fn escrever(&self) -> String {
        let mut mapa = Map::new();
        mapa.insert("logged_in".to_owned(), Value::Bool(self.logged_in));
        if let Some(x) = self.x {
            mapa.insert("x".to_owned(), Value::from(x));
        }
        if let Some(y) = self.y {
            mapa.insert("y".to_owned(), Value::from(y));
        }
        if let Some(mode) = &self.mode {
            mapa.insert("mode".to_owned(), Value::String(mode.clone()));
        }
        mapa.insert(
            "visible_in_capture".to_owned(),
            Value::Bool(self.visible_in_capture),
        );
        if let Some(reduzido) = self.reduced_motion {
            mapa.insert("reduced_motion".to_owned(), Value::Bool(reduzido));
        }

        for (chave, valor) in &self.desconhecidas {
            mapa.entry(chave.clone()).or_insert_with(|| valor.clone());
        }

        serde_json::to_string_pretty(&Value::Object(mapa)).unwrap_or_else(|_| "{}".to_owned())
    }

    pub fn salvar(&self, caminho: &Path) -> io::Result<()> {
        let conteudo = self.escrever();
        gravar_atomico(caminho, conteudo.as_bytes())
    }
}

fn saturar_i32(n: i64) -> i32 {
    n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

pub fn gravar_atomico(caminho: &Path, dados: &[u8]) -> io::Result<()> {
    if let Some(pasta) = caminho.parent()
        && !pasta.as_os_str().is_empty()
    {
        fs::create_dir_all(pasta)?;
    }

    let nome_base = caminho
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("noclip.tmp");
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let nome_tmp = format!("{nome_base}.{}.{seq}.tmp", std::process::id());
    let temporario = caminho.with_file_name(nome_tmp);

    let resultado = (|| -> io::Result<()> {
        let mut arquivo = fs::File::create(&temporario)?;
        arquivo.write_all(dados)?;
        arquivo.flush()?;
        // Sem `sync_all`: com o disco ocupado ele segura a cápsula por centenas de milissegundos.
        drop(arquivo);
        fs::rename(&temporario, caminho)?;
        Ok(())
    })();

    if resultado.is_err() {
        let _ = fs::remove_file(&temporario);
    }

    resultado
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn pasta_temp(nome: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "noclip_core_estado_{nome}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn ler_invalido_e_tipos_errados() {
        assert_eq!(Estado::ler("quebrado"), Estado::default());
        assert_eq!(Estado::ler("[1, 2]"), Estado::default());

        let est = Estado::ler(
            r#"{
                "logged_in": "sim",
                "x": true,
                "y": 12.5,
                "mode": "invalido",
                "visible_in_capture": 1,
                "reduced_motion": true
            }"#,
        );
        assert!(!est.logged_in);
        assert_eq!(est.x, None);
        assert_eq!(est.y, None);
        assert_eq!(est.mode, None);
        assert!(!est.visible_in_capture);
        assert_eq!(est.reduced_motion, Some(true));
        assert!(est.desconhecidas().is_empty());
    }

    #[test]
    fn sem_escolha_salva_vale_a_configuracao() {
        let config = Config::ler(r#"{"mode_default": "manual", "reduced_motion": true}"#);
        let vazio = Estado::ler("{}");
        assert_eq!(vazio.modo(&config), "manual");
        assert!(vazio.movimento_reduzido(&config));

        // Salvar outra coisa não pode congelar uma escolha que a pessoa não fez.
        let relido = Estado::ler(&vazio.escrever());
        assert_eq!(relido.mode, None);
        assert_eq!(relido.reduced_motion, None);

        let escolhido = Estado::ler(r#"{"mode": "mostrar", "reduced_motion": false}"#);
        assert_eq!(escolhido.modo(&config), "mostrar");
        assert!(!escolhido.movimento_reduzido(&config));
        assert_eq!(Estado::ler(&escolhido.escrever()), escolhido);
    }

    #[test]
    fn ler_valido_com_bom_coordenadas_negativas_e_chaves_desconhecidas() {
        let est = Estado::ler(
            "\u{FEFF}{\"logged_in\": true, \"x\": -200, \"y\": 40, \"mode\": \" Mostrar \", \"visible_in_capture\": true, \"extra\": \"ok\"}",
        );
        assert!(est.logged_in);
        assert_eq!(est.x, Some(-200));
        assert_eq!(est.y, Some(40));
        assert_eq!(est.mode.as_deref(), Some("mostrar"));
        assert!(est.visible_in_capture);
        assert_eq!(est.desconhecidas().get("extra"), Some(&Value::from("ok")));
    }

    #[test]
    fn salvar_cria_pasta_e_faz_ida_e_volta() {
        let dir = pasta_temp("salvar");
        let caminho = dir.join("sub").join("estado.json");

        let est = Estado::ler(
            r#"{"logged_in": true, "x": 100, "y": -50, "mode": "manual", "visible_in_capture": true, "reduced_motion": false}"#,
        );
        est.salvar(&caminho).unwrap();

        let relido = Estado::carregar(&caminho);
        assert_eq!(relido, est);

        let sobras: Vec<_> = fs::read_dir(dir.join("sub"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(sobras.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn gravacao_que_falha_nao_estraga_arquivo_anterior_nem_deixa_temporario() {
        let dir = pasta_temp("falha");
        let caminho = dir.join("estado.json");
        let original = r#"{"logged_in": true, "x": 10, "y": 20, "mode": "fazer", "visible_in_capture": false}"#;
        fs::write(&caminho, original).unwrap();

        // Impede a troca no Windows marcando o destino como somente leitura.
        let perms_originais = fs::metadata(&caminho).unwrap().permissions();
        let mut perms = perms_originais.clone();
        perms.set_readonly(true);
        fs::set_permissions(&caminho, perms).unwrap();

        let novo = Estado {
            logged_in: false,
            x: Some(999),
            y: Some(888),
            mode: Some("manual".to_owned()),
            visible_in_capture: true,
            reduced_motion: None,
            desconhecidas: BTreeMap::new(),
        };
        let err = novo.salvar(&caminho);
        assert!(err.is_err());

        // Restaura permissão original para leitura e limpeza.
        fs::set_permissions(&caminho, perms_originais).unwrap();

        let depois = fs::read_to_string(&caminho).unwrap();
        assert_eq!(depois, original);

        let sobras: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(sobras.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
