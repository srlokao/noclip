//! Agente Gemini (`agy acp --process-per-session --disable-telemetry`): JSON-RPC 2.0 (ACP) sobre stdio.

use crate::processo::{Processo, Recebido};
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Turn},
    expressao::Expressao,
    prompt::SYSTEM_FAZER,
    quadro::base64,
    voz::zerar_bytes,
};
use serde_json::{Value, json};
use std::{
    fmt, fs,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    thread,
    time::{Duration, Instant},
};

const INIT: Duration = Duration::from_secs(90);
const SESSAO: Duration = Duration::from_secs(90);
const RESPOSTA: Duration = Duration::from_secs(90);
/// A pessoa ainda vai escolher a conta e digitar a senha no navegador.
const AUTH: Duration = Duration::from_secs(300);
const PASSO: Duration = Duration::from_millis(2);

const THOUGHT_LEVEL: &str = "medium";
const MAX_CHUNK_BYTES: usize = 65_536;
const MAX_CHUNKS: usize = 2_000;

const COTA: &str = "A cota do Gemini acabou. Dá para trocar de IA no menu.";
const SEM_IMAGEM: &str = "O agente não aceita imagens. Atualize o Antigravity e conecte de novo.";
const AVISO_LOGIN: &str = "Conclua o login do Google no navegador…";

static QUOTA_RE: LazyLock<Option<Expressao>> = LazyLock::new(|| {
    Expressao::nova(r"(?i)quota|resource[_ ]exhausted|rate limit|out of credits|\b429\b").ok()
});

static AUTH_RE: LazyLock<Option<Expressao>> = LazyLock::new(|| {
    Expressao::nova(r"(?i)unauthenticated|unauthorized|authentication required|\b401\b").ok()
});

#[derive(Clone, Copy)]
struct Prazos {
    init: Duration,
    sessao: Duration,
    resposta: Duration,
    auth: Duration,
}

impl Prazos {
    const PADRAO: Self = Self {
        init: INIT,
        sessao: SESSAO,
        resposta: RESPOSTA,
        auth: AUTH,
    };
}

enum ErroReq {
    Rpc { code: Option<i64>, erro: ModelError },
    Outro(ModelError),
}

impl ErroReq {
    fn into_model_error(self) -> ModelError {
        match self {
            Self::Rpc { erro, .. } | Self::Outro(erro) => erro,
        }
    }
}

enum Aquecimento {
    Nenhum,
    Pendente { req_id: u64 },
    Pronto { sessao: Value },
}

/// Cópia temporária dos bytes WAV que se zera na memória ao ser descartada.
struct AudioTemp(Vec<u8>);

impl Drop for AudioTemp {
    fn drop(&mut self) {
        zerar_bytes(&mut self.0);
    }
}

struct SessaoPronta {
    sid: String,
    model_confirmed: bool,
    thought_confirmed: bool,
    label: String,
}

struct EstadoTurno<'a> {
    sid: &'a str,
    texto: String,
    chunk_bytes: usize,
    chunk_count: usize,
    denied: bool,
    uso: Vec<(&'static str, u64)>,
}

fn gone() -> ModelError {
    ModelError::Gone("O agente foi encerrado. Conecte de novo.".into())
}

fn prazo() -> ModelError {
    ModelError::Retry("Tempo limite aguardando resposta do agente.".into())
}

fn retirar(p: Arc<Processo>) {
    thread::spawn(move || {
        p.encerrar();
        drop(p);
    });
}

fn texto_campo(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        outro => outro.to_string(),
    }
}

fn mensagem_rpc(code: Option<i64>) -> String {
    let sufixo = match code {
        Some(-32000) => "Entre com a conta Google e tente novamente.",
        Some(-32602) => "Parâmetros recusados pelo agente. Confira a versão do Antigravity.",
        _ => "Confira o login, o modelo e as permissões do agente.",
    };
    match code {
        Some(c) => format!("Antigravity ({c}) · {sufixo}"),
        None => format!("Antigravity (None) · {sufixo}"),
    }
}

fn mensagem_cota(texto: &str) -> String {
    static RESET: LazyLock<Option<Expressao>> = LazyLock::new(|| {
        Expressao::nova(r"(?i)resets in\s+(?:(\d+)d\s*)?(?:(\d+)h\s*)?(?:(\d+)m\s*)?(?:(\d+)s)?")
            .ok()
    });
    let Some(c) = RESET.as_ref().and_then(|r| r.crua().captures(texto)) else {
        return COTA.into();
    };
    let total = [86400, 3600, 60, 1]
        .into_iter()
        .enumerate()
        .map(|(i, f)| {
            c.get(i + 1)
                .and_then(|m| m.as_str().parse::<u32>().ok())
                .map_or(0, |v| u64::from(v) * f)
        })
        .sum::<u64>();
    if total == 0 {
        return COTA.into();
    }
    let (n, unidade) = if total >= 172800 {
        ((total + 43200) / 86400, "dia")
    } else if total >= 3600 {
        (total.div_ceil(3600), "hora")
    } else {
        (total.div_ceil(60), "minuto")
    };
    let plural = if n == 1 { "" } else { "s" };
    format!(
        "A cota do Gemini acabou e volta em {n} {unidade}{plural}. Dá para trocar de IA no menu."
    )
}

fn cota_na_resposta(texto: &str) -> Option<ModelError> {
    ((texto.trim_start().starts_with('⚠') || (!texto.contains('{') && texto.chars().count() < 400))
        && QUOTA_RE.as_ref().is_some_and(|r| r.is_match(texto)))
    .then(|| ModelError::Gone(mensagem_cota(texto)))
}

fn classificar_rpc(err: &Value, em_connect: bool) -> ErroReq {
    let code = err.get("code").and_then(Value::as_i64);
    let detail = format!(
        "{} {}",
        texto_campo(&err["message"]),
        texto_campo(&err["data"])
    );
    let quota = QUOTA_RE.as_ref().is_some_and(|r| r.is_match(&detail));
    let auth = code == Some(-32000) || AUTH_RE.as_ref().is_some_and(|r| r.is_match(&detail));
    let erro = if quota {
        ModelError::Gone(mensagem_cota(&detail))
    } else if auth || matches!(code, Some(-32601 | -32602)) || em_connect {
        ModelError::Gone(mensagem_rpc(code))
    } else {
        ModelError::Retry(mensagem_rpc(code))
    };
    ErroReq::Rpc { code, erro }
}

fn extrair_uso(usage: &Value) -> Vec<(&'static str, u64)> {
    let Some(obj) = usage.as_object() else {
        return Vec::new();
    };
    let mut uso = Vec::new();
    for k in [
        "inputTokens",
        "outputTokens",
        "totalTokens",
        "cachedTokens",
        "thoughtTokens",
        "prompt_tokens",
        "completion_tokens",
        "total_tokens",
    ] {
        if let Some(v) = obj.get(k)
            && !v.is_boolean()
            && let Some(f) = v.as_f64().filter(|f| *f >= 0.0)
        {
            uso.push((k, v.as_u64().unwrap_or(f as u64)));
        }
    }
    uso
}

fn flatten_items<'a>(option: &'a Value, out: &mut Vec<&'a Value>) {
    if let Some(arr) = option.get("options").and_then(Value::as_array) {
        for opt in arr {
            if opt.get("options").and_then(Value::as_array).is_some() {
                flatten_items(opt, out);
            } else if opt.get("value").is_some() {
                out.push(opt);
            }
        }
    }
}

fn find_option<'a>(
    opts: &'a [Value],
    key: &str,
    fragment: &str,
    effort: &str,
) -> (Option<&'a Value>, Option<&'a Value>) {
    let Some(option) = opts
        .iter()
        .find(|o| o.get("id").and_then(Value::as_str) == Some(key))
    else {
        return (None, None);
    };
    let mut values = Vec::new();
    flatten_items(option, &mut values);
    let mut matches: Vec<&Value> = values
        .into_iter()
        .filter(|v| {
            let texto = format!(
                "{} {}",
                texto_campo(&v["value"]),
                v.get("name").and_then(Value::as_str).unwrap_or("")
            )
            .to_ascii_lowercase();
            texto.contains(fragment)
        })
        .collect();
    if key == "model" {
        matches.sort_by_key(|v| {
            let texto = format!(
                "{} {}",
                texto_campo(&v["value"]),
                v.get("name").and_then(Value::as_str).unwrap_or("")
            )
            .to_ascii_lowercase();
            !texto.contains(effort)
        });
    }
    (Some(option), matches.into_iter().next())
}

fn capitalizar(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

/// Conversa ACP com o agente Gemini (`agy`).
///
/// De uma thread só (`&mut self`), sem travas: um único laço lê até a resposta que interessa,
/// tratando pedidos do servidor e recolhendo o aquecimento sem perder mensagens.
pub struct Gemini {
    exe: PathBuf,
    pasta: PathBuf,
    effort: String,
    limite: i64,
    new_session_per_task: bool,
    prazos: Prazos,
    proc: Option<Arc<Processo>>,
    sid: Option<String>,
    label: String,
    turns: u32,
    uso: Vec<(&'static str, u64)>,
    next_id: u64,
    can_image: bool,
    can_audio: bool,
    can_close: bool,
    tem_oauth_personal: bool,
    model_confirmed: bool,
    thought_confirmed: bool,
    aquecimento: Aquecimento,
}

impl fmt::Debug for Gemini {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gemini")
            .field("label", &self.label)
            .field("turns", &self.turns)
            .field("alive", &self.alive())
            .field("can_image", &self.can_image)
            .field("can_audio", &self.can_audio)
            .finish()
    }
}

impl Gemini {
    /// Abre o `agy`, negocia capacidades e prepara a primeira conversa.
    /// Se precisar de login (`-32000` com `oauth-personal` anunciado), chama `avisar` e executa `authenticate`.
    pub fn connect(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        mut avisar: impl FnMut(&str),
        c: &Cancelamento,
    ) -> Result<Self, ModelError> {
        Self::com_prazos(exe, cfg, pasta, Some(&mut avisar), c, Prazos::PADRAO)
    }

    /// Como `connect`, mas nunca pede login: precisar dele vira erro.
    pub fn reconnect(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        c: &Cancelamento,
    ) -> Result<Self, ModelError> {
        Self::com_prazos(exe, cfg, pasta, None, c, Prazos::PADRAO)
    }

    fn com_prazos(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        avisar: Option<&mut dyn FnMut(&str)>,
        c: &Cancelamento,
        prazos: Prazos,
    ) -> Result<Self, ModelError> {
        let raw_effort = cfg.agent_effort.trim().to_ascii_lowercase();
        let effort = match raw_effort.as_str() {
            "minimal" | "low" | "medium" | "high" => raw_effort,
            _ => THOUGHT_LEVEL.to_owned(),
        };
        let mut g = Self {
            exe: exe.into(),
            pasta: pasta.into(),
            effort,
            limite: cfg.max_turns_per_session,
            new_session_per_task: cfg.new_session_per_task,
            prazos,
            proc: None,
            sid: None,
            label: String::new(),
            turns: 0,
            uso: Vec::new(),
            next_id: 0,
            can_image: false,
            can_audio: false,
            can_close: false,
            tem_oauth_personal: false,
            model_confirmed: false,
            thought_confirmed: false,
            aquecimento: Aquecimento::Nenhum,
        };
        g.abrir_processo(c, avisar)?;
        Ok(g)
    }

    pub fn model_confirmed(&self) -> bool {
        self.model_confirmed
    }

    pub fn thought_confirmed(&self) -> bool {
        self.thought_confirmed
    }

    pub fn can_image(&self) -> bool {
        self.can_image
    }

    fn proximo_id(&mut self) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        self.next_id
    }

    fn retirar_proc(&mut self) {
        if let Some(p) = self.proc.take() {
            retirar(p);
        }
        self.sid = None;
        self.turns = 0;
        self.aquecimento = Aquecimento::Nenhum;
    }

    fn enviar(&mut self, msg: &Value) -> Result<(), ModelError> {
        let ok = self.proc.as_ref().ok_or_else(gone)?.enviar(msg).is_ok();
        if !ok {
            self.retirar_proc();
            return Err(gone());
        }
        Ok(())
    }

    fn responder_permissao(&self, id: &Value) {
        if let Some(p) = self.proc.as_ref() {
            let _ = p.enviar(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"outcome": {"outcome": "cancelled"}}
            }));
        }
    }

    fn recusar_pedido_servidor(&self, id: &Value) {
        if let Some(p) = self.proc.as_ref() {
            let _ = p.enviar(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {
                    "code": -32601,
                    "message": "Unsupported client method"
                }
            }));
        }
    }

    fn cancelar_sessao(&self, sid: &str) {
        if let Some(p) = self.proc.as_ref().filter(|p| p.vivo()) {
            let _ = p.enviar(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": {"sessionId": sid}
            }));
        }
    }

    fn fechar_sessao(&mut self, sid: &str) {
        if !self.can_close || !self.alive() {
            return;
        }
        let req_id = self.proximo_id();
        if let Some(p) = self.proc.as_ref() {
            let _ = p.enviar(&json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "session/close",
                "params": {"sessionId": sid}
            }));
        }
    }

    /// Trata qualquer mensagem recebida do servidor fora da resposta que o laço atual espera.
    fn tratar_mensagem(&mut self, msg: &Value, turno: Option<&mut EstadoTurno<'_>>) {
        if let Some(method) = msg.get("method").and_then(Value::as_str) {
            let params = &msg["params"];
            if method == "session/update" {
                let Some(st) = turno else {
                    return;
                };
                if params.get("sessionId").and_then(Value::as_str) != Some(st.sid) {
                    return;
                }
                let update = &params["update"];
                for cand in [
                    &update["usage"],
                    &update["turnUsage"],
                    &params["usage"],
                    &params["_meta"]["usage"],
                ] {
                    let u = extrair_uso(cand);
                    if !u.is_empty() {
                        st.uso = u;
                        break;
                    }
                }
                match update.get("sessionUpdate").and_then(Value::as_str) {
                    Some("agent_message_chunk") => {
                        let content = &update["content"];
                        if content.get("type").and_then(Value::as_str) == Some("text")
                            && let Some(text) = content.get("text").and_then(Value::as_str)
                        {
                            let bytes = text.len();
                            if st.chunk_count >= MAX_CHUNKS
                                || st.chunk_bytes.saturating_add(bytes) > MAX_CHUNK_BYTES
                            {
                                st.denied = true;
                            } else {
                                st.chunk_count += 1;
                                st.chunk_bytes += bytes;
                                st.texto.push_str(text);
                            }
                        }
                    }
                    Some("tool_call") => {
                        st.denied = true;
                    }
                    _ => {}
                }
                return;
            }
            if let Some(id) = msg.get("id") {
                if method == "session/request_permission" {
                    if let Some(st) = turno
                        && params
                            .get("sessionId")
                            .and_then(Value::as_str)
                            .is_none_or(|s| s == st.sid)
                    {
                        st.denied = true;
                    }
                    self.responder_permissao(id);
                } else {
                    self.recusar_pedido_servidor(id);
                }
            }
            return;
        }

        // Resposta assíncrona de `warm()` (`session/new` em andamento).
        if let Aquecimento::Pendente { req_id } = self.aquecimento
            && msg.get("id").and_then(Value::as_u64) == Some(req_id)
        {
            if msg.get("error").is_some() {
                self.aquecimento = Aquecimento::Nenhum;
            } else {
                self.aquecimento = Aquecimento::Pronto {
                    sessao: msg.get("result").cloned().unwrap_or_else(|| json!({})),
                };
            }
        }
    }

    /// Recolhe mensagens já presentes no pipe sem bloquear (ex: resposta de `warm()` já chegada).
    fn drenar_pendentes(&mut self, c: &Cancelamento) {
        loop {
            if c.cancelado() {
                return;
            }
            let Some(p) = self.proc.as_ref() else {
                return;
            };
            match p.receber(Duration::ZERO, c) {
                Recebido::Mensagem(msg) => self.tratar_mensagem(&msg, None),
                Recebido::Fim => {
                    self.retirar_proc();
                    return;
                }
                Recebido::Prazo | Recebido::Cancelado => return,
            }
        }
    }

    fn esperar_resposta(
        &mut self,
        req_id: u64,
        fim: Instant,
        c: &Cancelamento,
        em_connect: bool,
        mut turno: Option<&mut EstadoTurno<'_>>,
    ) -> Result<Value, ErroReq> {
        loop {
            if c.cancelado() {
                return Err(ErroReq::Outro(ModelError::Cancelled));
            }
            let restante = fim.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                return Err(ErroReq::Outro(prazo()));
            }
            let msg = match self
                .proc
                .as_ref()
                .ok_or_else(|| ErroReq::Outro(gone()))?
                .receber(restante, c)
            {
                Recebido::Mensagem(v) => v,
                Recebido::Fim => {
                    self.retirar_proc();
                    return Err(ErroReq::Outro(gone()));
                }
                Recebido::Prazo => return Err(ErroReq::Outro(prazo())),
                Recebido::Cancelado => return Err(ErroReq::Outro(ModelError::Cancelled)),
            };
            if msg.get("method").is_none() && msg.get("id").and_then(Value::as_u64) == Some(req_id)
            {
                if let Some(err) = msg.get("error") {
                    return Err(classificar_rpc(err, em_connect));
                }
                return Ok(msg.get("result").cloned().unwrap_or_else(|| json!({})));
            }
            self.tratar_mensagem(&msg, turno.as_deref_mut());
        }
    }

    fn request_raw(
        &mut self,
        method: &str,
        params: Value,
        limite: Duration,
        c: &Cancelamento,
        em_connect: bool,
    ) -> Result<Value, ErroReq> {
        let req_id = self.proximo_id();
        self.enviar(&json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        }))
        .map_err(ErroReq::Outro)?;
        self.esperar_resposta(req_id, Instant::now() + limite, c, em_connect, None)
    }

    fn parse_capabilities(&mut self, info: &Value) {
        let agent_caps = &info["agentCapabilities"];
        let prompt_caps = &agent_caps["promptCapabilities"];
        let session_caps = &agent_caps["sessionCapabilities"];
        self.can_image = prompt_caps
            .get("image")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.can_audio = prompt_caps
            .get("audio")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.can_close = match session_caps.get("close") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Object(_)) => true,
            _ => false,
        };
        self.tem_oauth_personal = info
            .get("authMethods")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter()
                    .any(|a| a.get("id").and_then(Value::as_str) == Some("oauth-personal"))
            });
    }

    fn aplicar_opcoes(
        &mut self,
        sid: &str,
        sessao: &Value,
        c: &Cancelamento,
        em_connect: bool,
    ) -> Result<SessaoPronta, ModelError> {
        let mut opts: Vec<Value> = sessao
            .get("configOptions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut model_confirmed = false;
        let mut thought_confirmed = false;
        let mut labels: Vec<String> = Vec::new();
        let effort = self.effort.clone();

        for (name, fragment) in [
            ("mode", "default"),
            ("model", "helium"),
            ("thought_level", effort.as_str()),
        ] {
            let (option_opt, pick_opt) = {
                let (o, p) = find_option(&opts, name, fragment, &effort);
                (o.cloned(), p.cloned())
            };

            if name == "model" && pick_opt.is_none() {
                let avail = sessao["models"]["availableModels"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let mut variants: Vec<Value> = avail
                    .into_iter()
                    .filter(|v| v.to_string().to_ascii_lowercase().contains("helium"))
                    .collect();
                variants.sort_by_key(|v| !v.to_string().to_ascii_lowercase().contains(&effort));
                let Some(alt) = variants.into_iter().next() else {
                    return Err(ModelError::Gone(
                        "O agente não anunciou o Helium. Confira sua conta pessoal e a disponibilidade no Antigravity."
                            .into(),
                    ));
                };
                let model_id = alt["modelId"].clone();
                let res = self
                    .request_raw(
                        "session/set_model",
                        json!({"sessionId": sid, "modelId": model_id}),
                        self.prazos.sessao,
                        c,
                        em_connect,
                    )
                    .map_err(ErroReq::into_model_error)?;
                if let Some(arr) = res.get("configOptions").and_then(Value::as_array)
                    && !arr.is_empty()
                {
                    opts = arr.clone();
                }
                let confirmed_id = res
                    .get("modelId")
                    .filter(|v| !v.is_null())
                    .or_else(|| {
                        res.get("currentModel")
                            .and_then(|m| m.get("modelId"))
                            .filter(|v| !v.is_null())
                    })
                    .or_else(|| {
                        res.get("configOptions")
                            .and_then(Value::as_array)
                            .and_then(|arr| {
                                arr.iter()
                                    .find(|o| o.get("id").and_then(Value::as_str) == Some("model"))
                            })
                            .and_then(|o| o.get("currentValue"))
                            .filter(|v| !v.is_null())
                    });
                if confirmed_id == Some(&alt["modelId"]) {
                    model_confirmed = true;
                    labels.push(
                        alt.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Gemini Helium")
                            .to_owned(),
                    );
                } else if confirmed_id.is_some() {
                    return Err(ModelError::Gone(
                        "O agente não confirmou o Helium. Confira o modelo na conta.".into(),
                    ));
                } else {
                    model_confirmed = false;
                    labels.push("modelo não confirmado".into());
                }
                continue;
            }

            let Some(pick) = pick_opt else {
                if name == "thought_level" && option_opt.is_some() {
                    labels.push(format!("{} indisponível", capitalizar(&effort)));
                }
                continue;
            };
            let Some(option) = option_opt else {
                continue;
            };

            let pick_val = &pick["value"];
            let pick_name = pick
                .get("name")
                .map(texto_campo)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| texto_campo(pick_val));

            if option.get("currentValue") == Some(pick_val) {
                if name == "model" {
                    model_confirmed = true;
                } else if name == "thought_level" {
                    thought_confirmed = true;
                }
                if name != "mode" {
                    labels.push(pick_name);
                }
                continue;
            }

            let changed = self
                .request_raw(
                    "session/set_config_option",
                    json!({"sessionId": sid, "configId": name, "value": pick_val}),
                    self.prazos.sessao,
                    c,
                    em_connect,
                )
                .map_err(ErroReq::into_model_error)?;
            let new_opts = changed.get("configOptions").and_then(Value::as_array);
            if let Some(arr) = new_opts
                && !arr.is_empty()
            {
                opts = arr.clone();
            }
            let actual = new_opts.and_then(|arr| {
                arr.iter()
                    .find(|o| o.get("id").and_then(Value::as_str) == Some(name))
            });
            if let Some(act) = actual
                && act.get("currentValue") == Some(pick_val)
            {
                if name == "model" {
                    model_confirmed = true;
                } else if name == "thought_level" {
                    thought_confirmed = true;
                }
                if name != "mode" {
                    labels.push(pick_name);
                }
            } else if let Some(act) = actual
                && act.get("currentValue").is_some()
            {
                if name == "model" {
                    return Err(ModelError::Gone(
                        "O agente não confirmou o Helium. Confira o modelo na conta.".into(),
                    ));
                }
                if name == "thought_level" {
                    thought_confirmed = false;
                    labels.push("nível não confirmado".into());
                }
            } else {
                if name == "model" {
                    model_confirmed = false;
                    labels.push("modelo não confirmado".into());
                } else if name == "thought_level" {
                    thought_confirmed = false;
                    labels.push("nível não confirmado".into());
                }
            }
        }

        Ok(SessaoPronta {
            sid: sid.to_owned(),
            model_confirmed,
            thought_confirmed,
            label: labels.join("  ·  "),
        })
    }

    fn preparar_sessao(
        &mut self,
        sessao: &Value,
        c: &Cancelamento,
        em_connect: bool,
    ) -> Result<SessaoPronta, ModelError> {
        let Some(sid) = sessao
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            let msg = "O agente não devolveu o ID da sessão.";
            return Err(if em_connect {
                ModelError::Gone(msg.into())
            } else {
                ModelError::Retry(msg.into())
            });
        };
        match self.aplicar_opcoes(sid, sessao, c, em_connect) {
            Ok(pronta) => Ok(pronta),
            Err(e) => {
                self.fechar_sessao(sid);
                Err(e)
            }
        }
    }

    fn ativar(&mut self, pronta: SessaoPronta) {
        let anterior = self.sid.replace(pronta.sid.clone());
        self.model_confirmed = pronta.model_confirmed;
        self.thought_confirmed = pronta.thought_confirmed;
        self.label = pronta.label;
        self.turns = 0;
        if let Some(prev) = anterior
            && prev != pronta.sid
        {
            self.fechar_sessao(&prev);
        }
    }

    fn pedir_nova_sessao(&mut self, c: &Cancelamento, em_connect: bool) -> Result<Value, ErroReq> {
        let cwd = self.pasta.to_string_lossy().into_owned();
        self.request_raw(
            "session/new",
            json!({"cwd": cwd, "mcpServers": []}),
            self.prazos.sessao,
            c,
            em_connect,
        )
    }

    fn abrir_processo(
        &mut self,
        c: &Cancelamento,
        mut avisar: Option<&mut dyn FnMut(&str)>,
    ) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        fs::create_dir_all(&self.pasta).map_err(|_| gone())?;
        let proc = Arc::new(
            Processo::iniciar(
                &self.exe,
                &["acp", "--process-per-session", "--disable-telemetry"],
                &self.pasta,
            )
            .map_err(|_| gone())?,
        );
        if c.cancelado() {
            retirar(proc);
            return Err(ModelError::Cancelled);
        }
        self.proc = Some(proc);
        self.sid = None;
        self.turns = 0;
        self.next_id = 0;
        self.aquecimento = Aquecimento::Nenhum;

        let res: Result<(), ModelError> = (|| {
            let info = self
                .request_raw(
                    "initialize",
                    json!({
                        "protocolVersion": 1,
                        "clientCapabilities": {},
                        "clientInfo": {"name": "noclip", "title": "Noclip", "version": "2.0.0"}
                    }),
                    self.prazos.init,
                    c,
                    true,
                )
                .map_err(ErroReq::into_model_error)?;
            self.parse_capabilities(&info);

            let sessao = match self.pedir_nova_sessao(c, true) {
                Ok(s) => s,
                Err(ErroReq::Rpc {
                    code: Some(-32000), ..
                }) if self.tem_oauth_personal && avisar.is_some() => {
                    if let Some(cb) = avisar.as_deref_mut() {
                        cb(AVISO_LOGIN);
                    }
                    self.request_raw(
                        "authenticate",
                        json!({"methodId": "oauth-personal"}),
                        self.prazos.auth,
                        c,
                        true,
                    )
                    .map_err(ErroReq::into_model_error)?;
                    self.pedir_nova_sessao(c, true)
                        .map_err(ErroReq::into_model_error)?
                }
                Err(e) => return Err(e.into_model_error()),
            };
            let pronta = self.preparar_sessao(&sessao, c, true)?;
            self.ativar(pronta);
            Ok(())
        })();

        if let Err(e) = res {
            self.retirar_proc();
            return Err(e);
        }
        Ok(())
    }

    fn reutilizavel(&self) -> bool {
        if self.sid.is_none() || i64::from(self.turns) >= self.limite {
            return false;
        }
        if self.turns == 0 {
            return !(self.can_close && matches!(self.aquecimento, Aquecimento::Pronto { .. }));
        }
        !(self.new_session_per_task && self.can_close)
    }

    /// Usa a conversa aquecida. Se ela falhou ou não serve mais, a pessoa não fica sabendo: abre
    /// outra.
    fn obter_ou_abrir_sessao(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        let aquecida = match std::mem::replace(&mut self.aquecimento, Aquecimento::Nenhum) {
            Aquecimento::Nenhum => None,
            Aquecimento::Pronto { sessao } => Some(sessao),
            Aquecimento::Pendente { req_id } => {
                let fim = Instant::now() + self.prazos.sessao;
                match self.esperar_resposta(req_id, fim, c, false, None) {
                    Ok(sessao) => Some(sessao),
                    Err(ErroReq::Outro(ModelError::Cancelled)) => {
                        self.aquecimento = Aquecimento::Pendente { req_id };
                        return Err(ModelError::Cancelled);
                    }
                    Err(_) => None,
                }
            }
        };
        if let Some(sessao) = aquecida {
            match self.preparar_sessao(&sessao, c, false) {
                Ok(pronta) => {
                    self.ativar(pronta);
                    return Ok(());
                }
                Err(ModelError::Cancelled) => return Err(ModelError::Cancelled),
                Err(_) => {}
            }
        }
        let sessao = self
            .pedir_nova_sessao(c, false)
            .map_err(ErroReq::into_model_error)?;
        let pronta = self.preparar_sessao(&sessao, c, false)?;
        self.ativar(pronta);
        Ok(())
    }

    fn enviar_prompt(
        &mut self,
        sid: &str,
        turn: Turn<'_>,
        fim: Instant,
        c: &Cancelamento,
    ) -> Result<u64, ModelError> {
        let req_id = self.proximo_id();
        let proc = Arc::clone(self.proc.as_ref().ok_or_else(gone)?);
        let sid_owned = sid.to_owned();
        let texto = if self.turns == 0 {
            format!("{SYSTEM_FAZER}\n\n{}", turn.prompt)
        } else {
            turn.prompt.to_owned()
        };
        let imagem = turn
            .image
            .filter(|i| !i.bytes.is_empty())
            .map(|i| (i.mime, i.bytes.clone()));
        let audio = turn
            .audio
            .filter(|a| self.can_audio && !a.is_empty())
            .map(|a| AudioTemp(a.como_bytes().to_vec()));
        let cancelamento = c.clone();

        let envio = thread::spawn(move || {
            let mut prompt = vec![json!({"type": "text", "text": texto})];
            if let Some((mime, bytes)) = imagem {
                let mime = if mime.is_empty() { "image/jpeg" } else { mime };
                prompt.push(json!({
                    "type": "image",
                    "mimeType": mime,
                    "data": base64(&bytes),
                }));
            }
            if let Some(wav) = audio {
                let b64 = base64(&wav.0);
                drop(wav);
                prompt.push(json!({
                    "type": "audio",
                    "mimeType": "audio/wav",
                    "data": b64,
                }));
            }
            if cancelamento.cancelado() {
                return Err(ModelError::Cancelled);
            }
            if Instant::now() >= fim {
                return Err(prazo());
            }
            let msg = json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "session/prompt",
                "params": {
                    "sessionId": sid_owned,
                    "prompt": prompt,
                },
            });
            // Envia e solta `msg` (incluindo as cópias em base64) imediatamente.
            proc.enviar(&msg).map_err(|_| gone())
        });

        while !envio.is_finished() {
            if !c.esperar(PASSO) || Instant::now() >= fim {
                return Err(if c.cancelado() {
                    ModelError::Cancelled
                } else {
                    prazo()
                });
            }
        }
        match envio.join() {
            Ok(Ok(())) => Ok(req_id),
            Ok(Err(e)) => {
                if !self.alive() {
                    self.retirar_proc();
                }
                Err(e)
            }
            Err(_) => {
                self.retirar_proc();
                Err(gone())
            }
        }
    }
}

impl Model for Gemini {
    fn label(&self) -> &str {
        &self.label
    }

    fn accepts_audio(&self) -> bool {
        self.can_audio
    }

    fn alive(&self) -> bool {
        self.proc.as_ref().is_some_and(|p| p.vivo())
    }

    fn warm(&mut self) {
        if !self.alive() || !matches!(self.aquecimento, Aquecimento::Nenhum) {
            return;
        }
        let req_id = self.proximo_id();
        let cwd = self.pasta.to_string_lossy().into_owned();
        if let Some(p) = self.proc.as_ref()
            && p.enviar(&json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "session/new",
                "params": {"cwd": cwd, "mcpServers": []},
            }))
            .is_ok()
        {
            self.aquecimento = Aquecimento::Pendente { req_id };
        }
    }

    fn begin_task(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if !self.alive() {
            self.retirar_proc();
            self.abrir_processo(c, None)?;
            return if c.cancelado() {
                Err(ModelError::Cancelled)
            } else {
                Ok(())
            };
        }
        self.drenar_pendentes(c);
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if !self.alive() {
            self.retirar_proc();
            self.abrir_processo(c, None)?;
            return Ok(());
        }
        if self.reutilizavel() {
            return Ok(());
        }
        self.obter_ou_abrir_sessao(c)?;
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(())
    }

    fn turns(&self) -> u32 {
        self.turns
    }

    fn ask(&mut self, turn: Turn<'_>, c: &Cancelamento) -> Result<String, ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if !self.alive() {
            self.retirar_proc();
            return Err(gone());
        }
        if turn.image.is_some() && !self.can_image {
            return Err(ModelError::Gone(SEM_IMAGEM.into()));
        }
        if self.sid.is_none() {
            self.obter_ou_abrir_sessao(c)?;
        }
        let sid = self.sid.clone().ok_or_else(gone)?;
        let fim = Instant::now() + self.prazos.resposta;

        let req_id = match self.enviar_prompt(&sid, turn, fim, c) {
            Ok(id) => id,
            Err(e) => {
                if matches!(e, ModelError::Cancelled) || matches!(&e, ModelError::Retry(_)) {
                    self.cancelar_sessao(&sid);
                    self.sid = None;
                    self.turns = 0;
                    self.fechar_sessao(&sid);
                }
                return Err(e);
            }
        };

        let mut st = EstadoTurno {
            sid: &sid,
            texto: String::new(),
            chunk_bytes: 0,
            chunk_count: 0,
            denied: false,
            uso: Vec::new(),
        };
        let res = self.esperar_resposta(req_id, fim, c, false, Some(&mut st));

        let resultado = if c.cancelado() {
            Err(ModelError::Cancelled)
        } else {
            res.map_err(ErroReq::into_model_error)
        };

        let resp_val = match resultado {
            Ok(v) => v,
            Err(e) => {
                let interrompido = matches!(e, ModelError::Cancelled) || e == prazo();
                if interrompido {
                    self.cancelar_sessao(&sid);
                    self.sid = None;
                    self.turns = 0;
                    self.fechar_sessao(&sid);
                }
                if !self.alive() {
                    self.retirar_proc();
                }
                return Err(e);
            }
        };

        let mut uso = st.uso;
        for cand in [&resp_val["usage"], &resp_val["_meta"]["usage"]] {
            let u = extrair_uso(cand);
            if !u.is_empty() {
                uso = u;
                break;
            }
        }
        self.uso = uso;

        let stop_reason = resp_val
            .get("stopReason")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if stop_reason == "end_turn" {
            self.turns = self.turns.saturating_add(1);
        }
        if st.denied {
            return Err(ModelError::Retry(
                "O agente interrompeu a análise ou tentou usar outra ferramenta.".into(),
            ));
        }
        if stop_reason != "end_turn" {
            return Err(ModelError::Retry(
                "Resposta incompleta ou encerrada antes do fim.".into(),
            ));
        }
        if let Some(e) = cota_na_resposta(&st.texto) {
            return Err(e);
        }
        Ok(st.texto)
    }

    fn last_usage(&self) -> &[(&'static str, u64)] {
        &self.uso
    }
}

impl Drop for Gemini {
    fn drop(&mut self) {
        if let Some(sid) = self.sid.take() {
            self.cancelar_sessao(&sid);
        }
        if let Some(p) = self.proc.take() {
            p.encerrar();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::process::Command;

    fn falso() -> PathBuf {
        let out = Command::new("cargo")
            .args([
                "build",
                "-p",
                "noclip-win",
                "--example",
                "gemini_falso",
                "--locked",
                "--message-format=json",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .find(|v| v["target"]["name"] == "gemini_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into()
    }

    fn turn(prompt: &str) -> Turn<'_> {
        Turn {
            prompt,
            image: None,
            audio: None,
        }
    }

    #[test]
    fn test_timeout_cancels_the_turn_and_asks_for_a_retry() {
        let exe = falso();
        let c = Cancelamento::novo();
        let pasta = exe
            .parent()
            .unwrap()
            .join("roteiros_gemini_unit")
            .join("prazo");
        let mut a = Gemini::com_prazos(
            &exe,
            &Config::default(),
            &pasta,
            None,
            &c,
            Prazos {
                init: INIT,
                sessao: SESSAO,
                resposta: Duration::from_millis(120),
                auth: AUTH,
            },
        )
        .unwrap();
        assert_eq!(a.ask(turn("lento"), &c), Err(prazo()));
        assert!(a.alive());
        assert!(a.sid.is_none());
        a.prazos.resposta = Duration::from_secs(5);
        thread::sleep(Duration::from_millis(350));
        assert_eq!(a.ask(turn("ultimo_cancel"), &c).unwrap(), "s1");
    }

    #[test]
    fn cota_como_texto() {
        for (tempo, esperado) in [
            ("123h4m5s", "5 dias"),
            ("48h", "2 dias"),
            ("1d2h3m4s", "27 horas"),
            ("1h", "1 hora"),
            ("61s", "2 minutos"),
            ("30s", "1 minuto"),
            ("3m", "3 minutos"),
        ] {
            let t = format!("  ⚠ Individual quota reached. Resets in {tempo}.");
            assert_eq!(
                cota_na_resposta(&t),
                Some(ModelError::Gone(format!(
                    "A cota do Gemini acabou e volta em {esperado}. Dá para trocar de IA no menu."
                )))
            );
        }
        assert_eq!(
            cota_na_resposta("quota reached"),
            Some(ModelError::Gone(COTA.into()))
        );
        assert!(cota_na_resposta("{quota}").is_none());
        assert!(cota_na_resposta(&"quota".repeat(80)).is_none());
        assert!(cota_na_resposta("⚠ aviso").is_none());
    }
}
