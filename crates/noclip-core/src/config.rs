use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::{Map, Value};

use crate::contrato::Provedor;
use crate::estado::gravar_atomico;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub enable_uia: bool,
    pub enable_mss: bool,
    pub enable_dxcam: bool,
    pub enable_overlay: bool,
    pub enable_audio: bool,
    pub enable_batch_steps: bool,
    pub enable_local_shortcuts: bool,
    pub reduced_motion: bool,
    pub glass_live: bool,
    pub use_system_prompt_append: bool,
    pub som_enabled: bool,
    pub mode_default: String,
    pub hotkey: String,
    pub max_actions: i64,
    pub max_internal_steps: i64,
    pub max_seconds: i64,
    pub max_batch_steps: i64,
    pub max_failures: i64,
    pub frame_ttl_seconds: i64,
    pub capture_format: String,
    pub capture_quality: i64,
    pub capture_scope: String,
    pub pre_click_warn_ms: i64,
    pub glide_ms: i64,
    pub settle_max_ms: i64,
    pub settle_poll_ms: i64,
    pub auto_resume_ms: i64,
    pub mouse_override_px: i64,
    pub new_session_per_task: bool,
    pub max_turns_per_session: i64,
    pub uia_max_ms: i64,
    pub uia_max_nodes: i64,
    pub preview_width: i64,
    pub enable_decisions: bool,
    pub enable_decisions_vision: bool,
    pub decisions_vision_timeout_ms: i64,
    pub decisions_provider: String,
    pub decisions_timeout_ms: i64,
    pub agent_provider: String,
    pub agent_model: String,
    pub agent_effort: String,
    desconhecidas: BTreeMap<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enable_uia: true,
            enable_mss: true,
            enable_dxcam: false,
            enable_overlay: true,
            enable_audio: true,
            enable_batch_steps: true,
            enable_local_shortcuts: true,
            reduced_motion: false,
            glass_live: true,
            use_system_prompt_append: true,
            som_enabled: true,
            mode_default: "fazer".to_owned(),
            hotkey: "ctrl+alt+m".to_owned(),
            max_actions: 0,
            max_internal_steps: 0,
            max_seconds: 7200,
            max_batch_steps: 5,
            max_failures: 4,
            frame_ttl_seconds: 90,
            capture_format: "jpeg".to_owned(),
            capture_quality: 82,
            capture_scope: "window".to_owned(),
            pre_click_warn_ms: 0,
            glide_ms: 110,
            settle_max_ms: 600,
            settle_poll_ms: 45,
            auto_resume_ms: 1500,
            mouse_override_px: 18,
            new_session_per_task: true,
            max_turns_per_session: 12,
            uia_max_ms: 400,
            uia_max_nodes: 120,
            preview_width: 1280,
            enable_decisions: false,
            enable_decisions_vision: false,
            decisions_vision_timeout_ms: 850,
            decisions_provider: "openai".to_owned(),
            decisions_timeout_ms: 500,
            agent_provider: "claude".to_owned(),
            agent_model: String::new(),
            agent_effort: String::new(),
            desconhecidas: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn ler(texto: &str) -> Config {
        let Some(objeto) = parse_objeto_json(texto) else {
            return Config::default();
        };

        let mut cfg = Config::default();

        for (chave, valor) in objeto {
            match chave.as_str() {
                "enable_uia" => aplicar_bool(&mut cfg.enable_uia, &valor),
                "enable_mss" => aplicar_bool(&mut cfg.enable_mss, &valor),
                "enable_dxcam" => aplicar_bool(&mut cfg.enable_dxcam, &valor),
                "enable_overlay" => aplicar_bool(&mut cfg.enable_overlay, &valor),
                "enable_audio" => aplicar_bool(&mut cfg.enable_audio, &valor),
                "enable_batch_steps" => aplicar_bool(&mut cfg.enable_batch_steps, &valor),
                "enable_local_shortcuts" => aplicar_bool(&mut cfg.enable_local_shortcuts, &valor),
                "reduced_motion" => aplicar_bool(&mut cfg.reduced_motion, &valor),
                "glass_live" => aplicar_bool(&mut cfg.glass_live, &valor),
                "use_system_prompt_append" => {
                    aplicar_bool(&mut cfg.use_system_prompt_append, &valor)
                }
                "som_enabled" => aplicar_bool(&mut cfg.som_enabled, &valor),
                "mode_default" => aplicar_str(&mut cfg.mode_default, &valor),
                "hotkey" => aplicar_str(&mut cfg.hotkey, &valor),
                "max_actions" => aplicar_i64(&mut cfg.max_actions, &valor),
                "max_internal_steps" => aplicar_i64(&mut cfg.max_internal_steps, &valor),
                "max_seconds" => aplicar_i64(&mut cfg.max_seconds, &valor),
                "max_batch_steps" => aplicar_i64(&mut cfg.max_batch_steps, &valor),
                "max_failures" => aplicar_i64(&mut cfg.max_failures, &valor),
                "frame_ttl_seconds" => aplicar_i64(&mut cfg.frame_ttl_seconds, &valor),
                "capture_format" => aplicar_str(&mut cfg.capture_format, &valor),
                "capture_quality" => aplicar_i64(&mut cfg.capture_quality, &valor),
                "capture_scope" => aplicar_str(&mut cfg.capture_scope, &valor),
                "pre_click_warn_ms" => aplicar_i64(&mut cfg.pre_click_warn_ms, &valor),
                "glide_ms" => aplicar_i64(&mut cfg.glide_ms, &valor),
                "settle_max_ms" => aplicar_i64(&mut cfg.settle_max_ms, &valor),
                "settle_poll_ms" => aplicar_i64(&mut cfg.settle_poll_ms, &valor),
                "auto_resume_ms" => aplicar_i64(&mut cfg.auto_resume_ms, &valor),
                "mouse_override_px" => aplicar_i64(&mut cfg.mouse_override_px, &valor),
                "new_session_per_task" => aplicar_bool(&mut cfg.new_session_per_task, &valor),
                "max_turns_per_session" => aplicar_i64(&mut cfg.max_turns_per_session, &valor),
                "uia_max_ms" => aplicar_i64(&mut cfg.uia_max_ms, &valor),
                "uia_max_nodes" => aplicar_i64(&mut cfg.uia_max_nodes, &valor),
                "preview_width" => aplicar_i64(&mut cfg.preview_width, &valor),
                "enable_decisions" => aplicar_bool(&mut cfg.enable_decisions, &valor),
                "enable_decisions_vision" => aplicar_bool(&mut cfg.enable_decisions_vision, &valor),
                "decisions_vision_timeout_ms" => {
                    aplicar_i64(&mut cfg.decisions_vision_timeout_ms, &valor)
                }
                "decisions_provider" => aplicar_str(&mut cfg.decisions_provider, &valor),
                "decisions_timeout_ms" => aplicar_i64(&mut cfg.decisions_timeout_ms, &valor),
                "agent_provider" => aplicar_str(&mut cfg.agent_provider, &valor),
                "agent_model" => aplicar_str(&mut cfg.agent_model, &valor),
                "agent_effort" => aplicar_str(&mut cfg.agent_effort, &valor),
                _ => {
                    cfg.desconhecidas.insert(chave, valor);
                }
            }
        }

        cfg.normalizar();
        cfg
    }

    pub fn carregar(caminho: &Path) -> Config {
        match fs::read_to_string(caminho) {
            Ok(texto) => Self::ler(&texto),
            Err(_) => Config::default(),
        }
    }

    /// `config.json` já diz qual IA usar? Sem isso, o Noclip usa a que encontrar no PC.
    pub fn ia_escolhida(caminho: &Path) -> bool {
        fs::read_to_string(caminho)
            .ok()
            .and_then(|t| parse_objeto_json(&t))
            .is_some_and(|m| m.contains_key("agent_provider"))
    }

    /// Troca só a IA em `config.json`. Modelo e esforço eram da anterior e voltam ao padrão.
    /// Arquivo que não dá para entender fica como está.
    pub fn trocar_ia(caminho: &Path, ia: Provedor) -> io::Result<()> {
        let mut mapa = match fs::read_to_string(caminho) {
            Ok(texto) => parse_objeto_json(&texto).ok_or(io::ErrorKind::InvalidData)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Map::new(),
            Err(e) => return Err(e),
        };
        mapa.insert("agent_provider".to_owned(), Value::from(ia.nome()));
        mapa.remove("agent_model");
        mapa.remove("agent_effort");
        gravar_atomico(caminho, format!("{:#}", Value::Object(mapa)).as_bytes())
    }

    pub fn desconhecidas(&self) -> &BTreeMap<String, Value> {
        &self.desconhecidas
    }

    pub fn escrever(&self) -> String {
        let mut mapa = Map::new();
        mapa.insert("enable_uia".to_owned(), Value::Bool(self.enable_uia));
        mapa.insert("enable_mss".to_owned(), Value::Bool(self.enable_mss));
        mapa.insert("enable_dxcam".to_owned(), Value::Bool(self.enable_dxcam));
        mapa.insert(
            "enable_overlay".to_owned(),
            Value::Bool(self.enable_overlay),
        );
        mapa.insert("enable_audio".to_owned(), Value::Bool(self.enable_audio));
        mapa.insert(
            "enable_batch_steps".to_owned(),
            Value::Bool(self.enable_batch_steps),
        );
        mapa.insert(
            "enable_local_shortcuts".to_owned(),
            Value::Bool(self.enable_local_shortcuts),
        );
        mapa.insert(
            "reduced_motion".to_owned(),
            Value::Bool(self.reduced_motion),
        );
        mapa.insert("glass_live".to_owned(), Value::Bool(self.glass_live));
        mapa.insert(
            "use_system_prompt_append".to_owned(),
            Value::Bool(self.use_system_prompt_append),
        );
        mapa.insert("som_enabled".to_owned(), Value::Bool(self.som_enabled));
        mapa.insert(
            "mode_default".to_owned(),
            Value::String(self.mode_default.clone()),
        );
        mapa.insert("hotkey".to_owned(), Value::String(self.hotkey.clone()));
        mapa.insert("max_actions".to_owned(), Value::from(self.max_actions));
        mapa.insert(
            "max_internal_steps".to_owned(),
            Value::from(self.max_internal_steps),
        );
        mapa.insert("max_seconds".to_owned(), Value::from(self.max_seconds));
        mapa.insert(
            "max_batch_steps".to_owned(),
            Value::from(self.max_batch_steps),
        );
        mapa.insert("max_failures".to_owned(), Value::from(self.max_failures));
        mapa.insert(
            "frame_ttl_seconds".to_owned(),
            Value::from(self.frame_ttl_seconds),
        );
        mapa.insert(
            "capture_format".to_owned(),
            Value::String(self.capture_format.clone()),
        );
        mapa.insert(
            "capture_quality".to_owned(),
            Value::from(self.capture_quality),
        );
        mapa.insert(
            "capture_scope".to_owned(),
            Value::String(self.capture_scope.clone()),
        );
        mapa.insert(
            "pre_click_warn_ms".to_owned(),
            Value::from(self.pre_click_warn_ms),
        );
        mapa.insert("glide_ms".to_owned(), Value::from(self.glide_ms));
        mapa.insert("settle_max_ms".to_owned(), Value::from(self.settle_max_ms));
        mapa.insert(
            "settle_poll_ms".to_owned(),
            Value::from(self.settle_poll_ms),
        );
        mapa.insert(
            "auto_resume_ms".to_owned(),
            Value::from(self.auto_resume_ms),
        );
        mapa.insert(
            "mouse_override_px".to_owned(),
            Value::from(self.mouse_override_px),
        );
        mapa.insert(
            "new_session_per_task".to_owned(),
            Value::Bool(self.new_session_per_task),
        );
        mapa.insert(
            "max_turns_per_session".to_owned(),
            Value::from(self.max_turns_per_session),
        );
        mapa.insert("uia_max_ms".to_owned(), Value::from(self.uia_max_ms));
        mapa.insert("uia_max_nodes".to_owned(), Value::from(self.uia_max_nodes));
        mapa.insert("preview_width".to_owned(), Value::from(self.preview_width));
        mapa.insert(
            "enable_decisions".to_owned(),
            Value::Bool(self.enable_decisions),
        );
        mapa.insert(
            "enable_decisions_vision".to_owned(),
            Value::Bool(self.enable_decisions_vision),
        );
        mapa.insert(
            "decisions_vision_timeout_ms".to_owned(),
            Value::from(self.decisions_vision_timeout_ms),
        );
        mapa.insert(
            "decisions_provider".to_owned(),
            Value::String(self.decisions_provider.clone()),
        );
        mapa.insert(
            "decisions_timeout_ms".to_owned(),
            Value::from(self.decisions_timeout_ms),
        );
        mapa.insert(
            "agent_provider".to_owned(),
            Value::String(self.agent_provider.clone()),
        );
        mapa.insert(
            "agent_model".to_owned(),
            Value::String(self.agent_model.clone()),
        );
        mapa.insert(
            "agent_effort".to_owned(),
            Value::String(self.agent_effort.clone()),
        );

        for (chave, valor) in &self.desconhecidas {
            mapa.entry(chave.clone()).or_insert_with(|| valor.clone());
        }

        serde_json::to_string_pretty(&Value::Object(mapa)).unwrap_or_else(|_| "{}".to_owned())
    }

    fn normalizar(&mut self) {
        let mut fmt = py_strip(&self.capture_format.to_lowercase()).to_owned();
        if fmt == "jpg" {
            fmt = "jpeg".to_owned();
        }
        if !matches!(fmt.as_str(), "webp" | "jpeg" | "png") {
            fmt = "jpeg".to_owned();
        }
        self.capture_format = fmt;
        self.capture_quality = self.capture_quality.clamp(1, 100);

        let scope = py_strip(&self.capture_scope.to_lowercase()).to_owned();
        self.capture_scope = if matches!(scope.as_str(), "window" | "monitor") {
            scope
        } else {
            "window".to_owned()
        };

        let mode = py_strip(&self.mode_default.to_lowercase()).to_owned();
        self.mode_default = if matches!(mode.as_str(), "fazer" | "mostrar" | "manual") {
            mode
        } else {
            "fazer".to_owned()
        };

        let hotkey = self.hotkey.to_lowercase().replace(' ', "");
        self.hotkey = if hotkey_valido(&hotkey) {
            hotkey
        } else {
            "ctrl+alt+m".to_owned()
        };

        self.max_actions = self.max_actions.max(0);
        self.max_internal_steps = self.max_internal_steps.max(0);
        self.max_seconds = if self.max_seconds > 0 {
            self.max_seconds.max(5)
        } else {
            0
        };
        self.max_batch_steps = self.max_batch_steps.max(1);
        self.max_failures = self.max_failures.max(1);
        self.frame_ttl_seconds = self.frame_ttl_seconds.max(5);
        self.pre_click_warn_ms = self.pre_click_warn_ms.max(0);
        self.glide_ms = self.glide_ms.clamp(0, 1000);
        self.settle_max_ms = self.settle_max_ms.max(40);
        self.settle_poll_ms = self.settle_poll_ms.max(10);
        self.auto_resume_ms = self.auto_resume_ms.max(200);
        self.mouse_override_px = self.mouse_override_px.max(4);
        self.max_turns_per_session = self.max_turns_per_session.max(1);
        self.uia_max_ms = self.uia_max_ms.max(20);
        self.uia_max_nodes = self.uia_max_nodes.max(1);
        self.preview_width = self.preview_width.clamp(800, 2560);

        self.decisions_provider = py_strip(&self.decisions_provider).to_lowercase();
        if !matches!(self.decisions_provider.as_str(), "openai" | "openrouter") {
            self.enable_decisions = false;
        }
        self.decisions_timeout_ms = self.decisions_timeout_ms.clamp(50, 800);
        self.decisions_vision_timeout_ms = self.decisions_vision_timeout_ms.clamp(100, 2000);

        let provider = py_strip(&self.agent_provider).to_lowercase();
        self.agent_provider = if matches!(provider.as_str(), "gemini" | "claude" | "codex") {
            provider
        } else {
            "claude".to_owned()
        };

        self.agent_model = py_strip(&self.agent_model).chars().take(64).collect();

        let effort = py_strip(&self.agent_effort).to_lowercase();
        self.agent_effort = if matches!(
            effort.as_str(),
            "" | "none" | "minimal" | "low" | "medium" | "high"
        ) {
            effort
        } else {
            String::new()
        };
    }
}

fn aplicar_bool(destino: &mut bool, valor: &Value) {
    if let Some(b) = valor.as_bool() {
        *destino = b;
    }
}

fn aplicar_str(destino: &mut String, valor: &Value) {
    if let Some(s) = valor.as_str() {
        *destino = s.to_owned();
    }
}

fn aplicar_i64(destino: &mut i64, valor: &Value) {
    if let Some(n) = valor_para_i64(valor) {
        *destino = n;
    }
}

pub(crate) fn valor_para_i64(valor: &Value) -> Option<i64> {
    valor
        .as_i64()
        .or_else(|| valor.as_u64().map(|u| i64::try_from(u).unwrap_or(i64::MAX)))
}

/// Equivalente a `re.compile(r"(?:(?:ctrl|alt|shift|win)\+)+[a-z0-9]+").fullmatch(s)`.
fn hotkey_valido(s: &str) -> bool {
    let mut partes = s.split('+').peekable();
    let mut teve_modificador = false;

    while let Some(parte) = partes.next() {
        if partes.peek().is_some() {
            if !matches!(parte, "ctrl" | "alt" | "shift" | "win") {
                return false;
            }
            teve_modificador = true;
        } else {
            return teve_modificador
                && !parte.is_empty()
                && parte
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
        }
    }

    false
}

/// Equivalente ao `str.strip()` do Python (inclui separadores ASCII 0x1C..=0x1F).
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{001c}'..='\u{001f}'))
}

pub(crate) fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{FEFF}').unwrap_or(s)
}

pub(crate) fn parse_objeto_json(texto: &str) -> Option<Map<String, Value>> {
    let sem_bom = strip_bom(texto);
    let preparado = saturar_inteiros_json(sem_bom);
    match serde_json::from_str::<Value>(&preparado) {
        Ok(Value::Object(mapa)) => Some(mapa),
        _ => None,
    }
}

/// Satura inteiros JSON que excedem `i64` antes do `serde_json`, evitando que virem `f64` ou erro.
fn saturar_inteiros_json(texto: &str) -> Cow<'_, str> {
    let bytes = texto.as_bytes();
    let mut i = 0;
    let mut em_string = false;
    let mut escape = false;
    let mut saida: Option<String> = None;
    let mut copiado_ate = 0;

    while i < bytes.len() {
        let b = bytes[i];
        if em_string {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                em_string = false;
            }
            i += 1;
            continue;
        }

        if b == b'"' {
            em_string = true;
            i += 1;
            continue;
        }

        if b == b'-' || b.is_ascii_digit() {
            let inicio = i;
            i += 1;
            while i < bytes.len()
                && matches!(bytes[i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
            {
                i += 1;
            }
            let token = &texto[inicio..i];
            if eh_inteiro_json(token) && token.parse::<i64>().is_err() {
                let buf = saida.get_or_insert_with(|| String::with_capacity(texto.len()));
                buf.push_str(&texto[copiado_ate..inicio]);
                if token.starts_with('-') {
                    buf.push_str("-9223372036854775808");
                } else {
                    buf.push_str("9223372036854775807");
                }
                copiado_ate = i;
            }
            continue;
        }

        i += 1;
    }

    match saida {
        Some(mut buf) => {
            buf.push_str(&texto[copiado_ate..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(texto),
    }
}

fn eh_inteiro_json(token: &str) -> bool {
    let digitos = token.strip_prefix('-').unwrap_or(token);
    if digitos.is_empty() || !digitos.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    digitos.len() == 1 || !digitos.starts_with('0')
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
            "noclip_core_cfg_{nome}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn json_invalido_ou_nao_objeto_retorna_padrao() {
        for entrada in ["", "{", "[]", "123", "\"abc\"", "true", "null"] {
            assert_eq!(Config::ler(entrada), Config::default());
        }
    }

    #[test]
    fn aceita_bom_no_comeco() {
        let cfg = Config::ler("\u{FEFF}{\"uia_max_ms\": 250, \"enable_uia\": false}");
        assert_eq!(cfg.uia_max_ms, 250);
        assert!(!cfg.enable_uia);
    }

    #[test]
    fn preserva_opcoes_desconhecidas_em_escrever() {
        let cfg = Config::ler(
            r#"{"enable_uia": false, "futura_opcao": 42, "aninhada": {"a": [1, true]}}"#,
        );
        assert!(!cfg.enable_uia);
        assert_eq!(
            cfg.desconhecidas().get("futura_opcao"),
            Some(&Value::from(42))
        );

        let escrito = cfg.escrever();
        let relido = Config::ler(&escrito);
        assert_eq!(relido, cfg);
        assert_eq!(
            relido.desconhecidas().get("aninhada"),
            Some(&serde_json::json!({"a": [1, true]}))
        );
    }

    #[test]
    fn carregar_ausente_da_padrao_e_existente_carrega() {
        let dir = pasta_temp("carregar");
        let ausente = dir.join("nao_existe.json");
        assert_eq!(Config::carregar(&ausente), Config::default());

        let arquivo = dir.join("config.json");
        fs::write(&arquivo, r#"{"capture_quality": 55}"#).unwrap();
        let cfg = Config::carregar(&arquivo);
        assert_eq!(cfg.capture_quality, 55);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inteiro_enorme_satura_e_decimal_e_ignorado() {
        let cfg = Config::ler(
            r#"{
                "max_actions": 999999999999999999999999999999999999999999,
                "max_internal_steps": -999999999999999999999999999999,
                "capture_quality": 999999999999999999999999999999,
                "uia_max_ms": 400.0,
                "glide_ms": true
            }"#,
        );
        assert_eq!(cfg.max_actions, i64::MAX);
        assert_eq!(cfg.max_internal_steps, 0);
        assert_eq!(cfg.capture_quality, 100);
        assert_eq!(cfg.uia_max_ms, 400);
        assert_eq!(cfg.glide_ms, 110);
    }
}
