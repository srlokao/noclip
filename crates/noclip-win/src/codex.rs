//! Codex CLI (`app-server --stdio`): JSON-RPC 2.0 sobre stdio, sandbox read-only.

use crate::claude::{ErroCli, classificar_erro_cli};
use crate::processo::{Processo, Recebido};
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Turn},
    prompt::SYSTEM_FAZER,
    quadro::base64,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    env,
    ffi::OsStr,
    fmt, fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const INIT: Duration = Duration::from_secs(15);
const THREAD: Duration = Duration::from_secs(20);
const TURN: Duration = Duration::from_secs(20);
const RESPOSTA: Duration = Duration::from_secs(60);
const PASSO: Duration = Duration::from_millis(2);
const MAX_PROFUNDIDADE: usize = 10;

const COTA: &str = "A cota do Codex acabou. Dá para trocar de IA no menu.";
const LOGIN: &str = "Entre na sua conta do Codex e tente de novo.";

#[derive(Clone, Copy)]
struct Prazos {
    init: Duration,
    thread: Duration,
    turn: Duration,
    resposta: Duration,
}

impl Prazos {
    const PADRAO: Self = Self {
        init: INIT,
        thread: THREAD,
        turn: TURN,
        resposta: RESPOSTA,
    };
}

pub fn find_codex_exe() -> Option<PathBuf> {
    find_codex_exe_em(
        env::var_os("APPDATA").as_deref(),
        env::var_os("PATH").as_deref(),
    )
}

fn find_codex_exe_em(appdata: Option<&OsStr>, path: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(appdata) = appdata {
        let limpo = match appdata.to_str() {
            Some(s) => {
                let t = s.trim();
                if t.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(t))
                }
            }
            None => (!appdata.is_empty()).then(|| PathBuf::from(appdata)),
        };
        if let Some(base) = limpo {
            let root = base.join("npm").join("node_modules").join("@openai");
            if let Ok(meta) = fs::symlink_metadata(&root)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_dir()
            {
                let mut achados = Vec::new();
                procurar_codex(&root, 0, &mut achados);
                achados.sort();
                if let Some(p) = achados.into_iter().next() {
                    return Some(p);
                }
            }
        }
    }
    let path = path?;
    env::split_paths(path)
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("codex.exe"))
        .find(|p| p.is_file())
}

fn procurar_codex(dir: &Path, profundidade: usize, achados: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            if entry.file_name() == OsStr::new("codex.exe") {
                achados.push(entry.path());
            }
        } else if ft.is_dir() && profundidade < MAX_PROFUNDIDADE {
            procurar_codex(&entry.path(), profundidade + 1, achados);
        }
    }
}

fn gone() -> ModelError {
    ModelError::Gone("O agente Codex foi encerrado. Conecte de novo.".into())
}

fn prazo() -> ModelError {
    ModelError::Retry("Tempo limite aguardando resposta do Codex.".into())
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

fn erro_rpc(err: &Value, em_connect: bool) -> ModelError {
    let detail = format!(
        "{} {}",
        texto_campo(&err["message"]),
        texto_campo(&err["data"])
    );
    match classificar_erro_cli(&detail) {
        ErroCli::Cota => ModelError::Gone(COTA.into()),
        ErroCli::Login => ModelError::Login(LOGIN.into()),
        ErroCli::Outro if em_connect => gone(),
        ErroCli::Outro => ModelError::Retry("O Codex falhou neste turno.".into()),
    }
}

fn erro_falha(err_info: &Value) -> ModelError {
    let detail = if err_info.is_object() {
        texto_campo(&err_info["message"])
    } else {
        texto_campo(err_info)
    };
    match classificar_erro_cli(&detail) {
        ErroCli::Cota => ModelError::Gone(COTA.into()),
        ErroCli::Login => ModelError::Login(LOGIN.into()),
        ErroCli::Outro => ModelError::Retry("O Codex falhou neste turno.".into()),
    }
}

fn extrair_uso(usage: &Value) -> Vec<(&'static str, u64)> {
    if !usage.is_object() {
        return Vec::new();
    }
    let last = if usage["last"].is_object() {
        &usage["last"]
    } else {
        usage
    };
    let mut uso = Vec::new();
    for k in [
        "inputTokens",
        "outputTokens",
        "totalTokens",
        "cachedInputTokens",
        "reasoningOutputTokens",
    ] {
        if let Some(v) = last[k].as_f64().filter(|v| *v >= 0.) {
            uso.push((k, last[k].as_u64().unwrap_or(v as u64)));
        }
    }
    uso
}

/// Uma conversa com o `codex app-server`. O processo fica; a conversa é trocada quando enche ou quando
/// um pedido acaba sem a resposta inteira.
pub struct Codex {
    exe: PathBuf,
    pasta: PathBuf,
    model: String,
    effort: String,
    limite: i64,
    prazos: Prazos,
    proc: Option<Arc<Processo>>,
    sid: Option<String>,
    label: String,
    turns: u32,
    uso: Vec<(&'static str, u64)>,
    next_id: u64,
}

impl fmt::Debug for Codex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Codex")
            .field("label", &self.label)
            .field("turns", &self.turns)
            .field("alive", &self.alive())
            .finish()
    }
}

impl Codex {
    pub fn connect(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        c: &Cancelamento,
    ) -> Result<Self, ModelError> {
        Self::com_prazos(exe, cfg, pasta, c, Prazos::PADRAO)
    }

    fn com_prazos(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        c: &Cancelamento,
        prazos: Prazos,
    ) -> Result<Self, ModelError> {
        let model = cfg.agent_model.trim().to_owned();
        let effort = match cfg.agent_effort.trim() {
            "" => "low".to_owned(),
            e => e.to_owned(),
        };
        let mut codex = Self {
            exe: exe.into(),
            pasta: pasta.into(),
            model,
            effort,
            limite: cfg.max_turns_per_session,
            prazos,
            proc: None,
            sid: None,
            label: String::new(),
            turns: 0,
            uso: Vec::new(),
            next_id: 0,
        };
        codex.abrir_processo(c)?;
        Ok(codex)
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
    }

    fn enviar(&mut self, msg: &Value) -> Result<(), ModelError> {
        let ok = self.proc.as_ref().ok_or_else(gone)?.enviar(msg).is_ok();
        if !ok {
            self.retirar_proc();
            return Err(gone());
        }
        Ok(())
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

    /// Espera a resposta do pedido `req_id`. O que chegar antes dela fica em `antes`: o servidor
    /// pode começar a responder o turno antes de dizer que ele começou.
    fn esperar_resposta(
        &mut self,
        req_id: u64,
        fim: Instant,
        c: &Cancelamento,
        em_connect: bool,
        antes: &mut VecDeque<Value>,
    ) -> Result<Value, ModelError> {
        loop {
            if c.cancelado() {
                return Err(ModelError::Cancelled);
            }
            let restante = fim.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                return Err(prazo());
            }
            let msg = match self.proc.as_ref().ok_or_else(gone)?.receber(restante, c) {
                Recebido::Mensagem(v) => v,
                Recebido::Fim => {
                    self.retirar_proc();
                    return Err(gone());
                }
                Recebido::Prazo => return Err(prazo()),
                Recebido::Cancelado => return Err(ModelError::Cancelled),
            };
            if msg.get("method").is_some() {
                antes.push_back(msg);
                continue;
            }
            if msg.get("id").and_then(Value::as_u64) == Some(req_id) {
                if let Some(err) = msg.get("error") {
                    return Err(erro_rpc(err, em_connect));
                }
                return Ok(msg.get("result").cloned().unwrap_or_else(|| json!({})));
            }
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        limite: Duration,
        c: &Cancelamento,
        em_connect: bool,
    ) -> Result<Value, ModelError> {
        let req_id = self.proximo_id();
        self.enviar(&json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        }))?;
        let mut antes = VecDeque::new();
        let r = self.esperar_resposta(req_id, Instant::now() + limite, c, em_connect, &mut antes);
        for id in antes.iter().filter_map(|m| m.get("id")) {
            self.recusar_pedido_servidor(id);
        }
        r
    }

    fn iniciar_thread(&mut self, c: &Cancelamento, em_connect: bool) -> Result<(), ModelError> {
        let mut params = json!({
            "cwd": self.pasta.to_string_lossy(),
            "ephemeral": true,
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "baseInstructions": SYSTEM_FAZER,
            // O Codex contaria ao modelo que os arquivos são só leitura, e ele às vezes recusava o
            // pedido por isso. A proteção continua valendo; só o aviso sai.
            "config": {
                "include_permissions_instructions": false,
                "include_environment_context": false,
                "include_collaboration_mode_instructions": false,
                "include_apps_instructions": false,
            },
        });
        if !self.model.is_empty() {
            params["model"] = json!(self.model);
        }
        let res = self.request("thread/start", params, self.prazos.thread, c, em_connect)?;
        let Some(tid) = res["thread"]["id"].as_str().filter(|s| !s.is_empty()) else {
            let msg = "Codex não devolveu o ID da sessão.";
            return Err(if em_connect {
                ModelError::Gone(msg.into())
            } else {
                ModelError::Retry(msg.into())
            });
        };
        let resolved = res["model"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| (!self.model.is_empty()).then_some(self.model.as_str()))
            .unwrap_or("GPT");
        self.label = format!("Codex  ·  {resolved}  ·  {}", self.effort);
        self.sid = Some(tid.to_owned());
        self.turns = 0;
        Ok(())
    }

    fn abrir_processo(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        fs::create_dir_all(&self.pasta).map_err(|_| gone())?;
        let proc = Arc::new(
            Processo::iniciar(&self.exe, &["app-server", "--stdio"], &self.pasta)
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
        let res = (|| {
            self.request(
                "initialize",
                json!({"clientInfo": {"name": "noclip", "version": "3.0.0"}}),
                self.prazos.init,
                c,
                true,
            )?;
            self.enviar(&json!({"jsonrpc": "2.0", "method": "initialized"}))?;
            self.iniciar_thread(c, true)
        })();
        if let Err(e) = res {
            self.retirar_proc();
            return Err(e);
        }
        Ok(())
    }

    fn interromper_turno(&self, sid: &str, turn_id: &str) {
        if let Some(p) = self.proc.as_ref().filter(|p| p.vivo()) {
            let _ = p.enviar(&json!({
                "jsonrpc": "2.0",
                "id": 0,
                "method": "turn/interrupt",
                "params": {
                    "threadId": sid,
                    "turnId": turn_id,
                }
            }));
        }
    }

    fn enviar_turn_start(
        &mut self,
        sid: &str,
        turn: Turn<'_>,
        fim: Instant,
        c: &Cancelamento,
    ) -> Result<u64, ModelError> {
        let req_id = self.proximo_id();
        let proc = Arc::clone(self.proc.as_ref().ok_or_else(gone)?);
        let sid_owned = sid.to_owned();
        let effort = self.effort.clone();
        let texto = turn.prompt.to_owned();
        let imagem = turn
            .image
            .filter(|i| !i.bytes.is_empty())
            .map(|i| (i.mime, i.bytes.clone()));
        let cancelamento = c.clone();

        let envio = thread::spawn(move || {
            let mut input = vec![json!({"type": "text", "text": texto})];
            if let Some((mime, bytes)) = imagem {
                let mime = if mime.is_empty() { "image/jpeg" } else { mime };
                input.push(json!({
                    "type": "image",
                    "url": format!("data:{mime};base64,{}", base64(&bytes)),
                }));
            }
            let params = json!({
                "threadId": sid_owned,
                "input": input,
                "effort": effort,
            });
            if cancelamento.cancelado() {
                return Err(ModelError::Cancelled);
            }
            if Instant::now() >= fim {
                return Err(prazo());
            }
            proc.enviar(&json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "method": "turn/start",
                "params": params,
            }))
            .map_err(|_| gone())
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

impl Model for Codex {
    fn label(&self) -> &str {
        &self.label
    }

    fn accepts_audio(&self) -> bool {
        false
    }

    fn alive(&self) -> bool {
        self.proc.as_ref().is_some_and(|p| p.vivo())
    }

    fn warm(&mut self) {}

    fn begin_task(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if !self.alive() {
            self.retirar_proc();
            self.abrir_processo(c)?;
            return if c.cancelado() {
                Err(ModelError::Cancelled)
            } else {
                Ok(())
            };
        }
        if self.sid.is_some() && i64::from(self.turns) < self.limite {
            return Ok(());
        }
        self.iniciar_thread(c, false)?;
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
        if self.sid.is_none() {
            self.iniciar_thread(c, false)?;
        }
        let sid = self.sid.clone().ok_or_else(gone)?;
        let mut turn_id: Option<String> = None;
        let mut denied = false;
        let mut antes = VecDeque::new();
        let mut texto = String::new();
        let mut uso = Vec::new();

        let resultado: Result<Value, ModelError> = (|| {
            let fim_turn = Instant::now() + self.prazos.turn;
            let req_id = self.enviar_turn_start(&sid, turn, fim_turn, c)?;
            let res = self.esperar_resposta(req_id, fim_turn, c, false, &mut antes)?;
            let tid = res["turn"]["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| ModelError::Retry("Codex não iniciou o turno.".into()))?
                .to_owned();
            turn_id = Some(tid.clone());

            let fim = Instant::now() + self.prazos.resposta;
            loop {
                if c.cancelado() {
                    return Err(ModelError::Cancelled);
                }
                let restante = fim.saturating_duration_since(Instant::now());
                if restante.is_zero() {
                    return Err(prazo());
                }
                let msg = match antes.pop_front() {
                    Some(v) => v,
                    None => match self.proc.as_ref().ok_or_else(gone)?.receber(restante, c) {
                        Recebido::Mensagem(v) => v,
                        Recebido::Fim => {
                            self.retirar_proc();
                            return Err(gone());
                        }
                        Recebido::Prazo => return Err(prazo()),
                        Recebido::Cancelado => return Err(ModelError::Cancelled),
                    },
                };
                let Some(method) = msg.get("method").and_then(Value::as_str) else {
                    continue;
                };
                if let Some(id) = msg.get("id") {
                    denied = true;
                    self.recusar_pedido_servidor(id);
                    continue;
                }
                let params = &msg["params"];
                match method {
                    "item/agentMessage/delta" => {
                        if params["turnId"].as_str() == Some(tid.as_str())
                            && let Some(delta) = params["delta"].as_str()
                        {
                            texto.push_str(delta);
                        }
                    }
                    "thread/tokenUsage/updated" => {
                        if params["turnId"].as_str() == Some(tid.as_str()) {
                            let u = extrair_uso(&params["tokenUsage"]);
                            if !u.is_empty() {
                                uso = u;
                            }
                        }
                    }
                    "turn/completed" => {
                        let t = &params["turn"];
                        if t["id"].as_str() == Some(tid.as_str()) {
                            return Ok(t.clone());
                        }
                    }
                    _ => {}
                }
            }
        })();

        let resultado = if c.cancelado() {
            Err(ModelError::Cancelled)
        } else {
            resultado
        };

        let turn_obj = match resultado {
            Ok(t) => t,
            Err(e) => {
                if let Some(tid) = turn_id.as_deref() {
                    self.interromper_turno(&sid, tid);
                }
                self.sid = None;
                self.turns = 0;
                if !self.alive() {
                    self.retirar_proc();
                }
                return Err(e);
            }
        };

        self.uso = uso;
        let status = turn_obj["status"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if status == "failed" {
            return Err(erro_falha(&turn_obj["error"]));
        }
        if status == "interrupted" {
            return Err(ModelError::Retry("Turno interrompido pelo Codex.".into()));
        }
        if denied {
            return Err(ModelError::Retry(
                "O Codex tentou pedir uma permissão. A proposta foi descartada.".into(),
            ));
        }
        self.turns = self.turns.saturating_add(1);
        Ok(texto)
    }

    fn last_usage(&self) -> &[(&'static str, u64)] {
        &self.uso
    }
}

impl Drop for Codex {
    fn drop(&mut self) {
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
    use std::time::{SystemTime, UNIX_EPOCH};

    fn falso() -> PathBuf {
        let out = Command::new("cargo")
            .args([
                "build",
                "-p",
                "noclip-win",
                "--example",
                "codex_falso",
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
            .find(|v| v["target"]["name"] == "codex_falso" && v["executable"].is_string())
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

    fn pasta_temp(nome: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "noclip_win_codex_{nome}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn prazo_descarta_resposta_atrasada_e_segundo_ask_funciona() {
        let exe = falso();
        let c = Cancelamento::novo();
        let pasta = exe.parent().unwrap().join("roteiros_unit").join("prazo");
        let mut a = Codex::com_prazos(
            &exe,
            &Config::default(),
            &pasta,
            &c,
            Prazos {
                init: INIT,
                thread: THREAD,
                turn: Duration::from_secs(5),
                resposta: Duration::from_millis(120),
            },
        )
        .unwrap();
        assert_eq!(a.ask(turn("lento"), &c), Err(prazo()));
        assert!(a.alive());
        assert!(a.sid.is_none());
        a.prazos.resposta = Duration::from_secs(5);
        // Espera a resposta atrasada do turno anterior chegar no pipe antes do próximo ask.
        thread::sleep(Duration::from_millis(350));
        assert_eq!(a.ask(turn("nova"), &c).unwrap(), "nova");
    }

    #[test]
    fn find_codex_exe_ordem_profundidade_path_e_links() {
        let dir = pasta_temp("find");
        let appdata = dir.join("appdata");
        let openai = appdata.join("npm").join("node_modules").join("@openai");
        let path_dir = dir.join("bin");
        fs::create_dir_all(&path_dir).unwrap();

        // Nada encontrado quando vazio.
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            None
        );

        // Ignora .cmd/.ps1 e nomes parecidos.
        fs::write(path_dir.join("codex.cmd"), b"").unwrap();
        fs::write(path_dir.join("codex.ps1"), b"").unwrap();
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            None
        );

        // Encontra no PATH quando não existe em APPDATA.
        let no_path = path_dir.join("codex.exe");
        fs::write(&no_path, b"").unwrap();
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            Some(no_path.clone())
        );

        // Profundidade 11 (acima do limite de 10 pastas) é ignorada.
        let mut fundo = openai.clone();
        for i in 1..=11 {
            fundo = fundo.join(format!("d{i:02}"));
        }
        fs::create_dir_all(&fundo).unwrap();
        fs::write(fundo.join("codex.exe"), b"").unwrap();
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            Some(no_path.clone())
        );

        // Profundidade 10 (no limite) é encontrada e tem prioridade sobre PATH.
        let mut limite = openai.clone();
        for i in 1..=10 {
            limite = limite.join(format!("z{i:02}"));
        }
        fs::create_dir_all(&limite).unwrap();
        let no_limite = limite.join("codex.exe");
        fs::write(&no_limite, b"").unwrap();
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            Some(no_limite.clone())
        );

        // Ordem de nome dentro de @openai: "a" vence "z01".
        let menor = openai.join("a_pkg");
        fs::create_dir_all(&menor).unwrap();
        fs::write(menor.join("codex.cmd"), b"").unwrap();
        let esperado = menor.join("codex.exe");
        fs::write(&esperado, b"").unwrap();
        assert_eq!(
            find_codex_exe_em(Some(appdata.as_os_str()), Some(path_dir.as_os_str())),
            Some(esperado)
        );

        // Link (junction) em @openai não é seguido.
        let alvo_fora = dir.join("alvo_link");
        fs::create_dir_all(&alvo_fora).unwrap();
        fs::write(alvo_fora.join("codex.exe"), b"").unwrap();
        let link = openai.join("00_link");
        let _ = Command::new("cmd")
            .args([
                "/C",
                "mklink",
                "/J",
                &link.to_string_lossy(),
                &alvo_fora.to_string_lossy(),
            ])
            .output();
        // Mesmo que 00_link ordene antes de a_pkg, ele não pode ser seguido.
        let achado = find_codex_exe_em(Some(appdata.as_os_str()), None).unwrap();
        assert!(achado.starts_with(&menor), "seguiu link: {achado:?}");

        let _ = fs::remove_dir_all(&dir);
    }
}
