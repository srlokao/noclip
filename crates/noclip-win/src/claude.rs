//! Claude CLI: uma conversa em `stream-json` por processo, sem ferramentas, com a próxima já aberta.

use crate::processo::{Processo, Recebido, rodar};
use noclip_core::{
    cancelamento::Cancelamento,
    config::Config,
    contrato::{Model, ModelError, Turn},
    expressao::Expressao,
    prompt::SYSTEM_FAZER,
    quadro::base64,
};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
};

const AUTH: Duration = Duration::from_secs(10);
const RESPOSTA: Duration = Duration::from_secs(60);
const PASSO: Duration = Duration::from_millis(2);
const LOGIN: &str = "Entre na sua conta do Claude e tente de novo.";

/// Usado sem `agent_model`. Venceu Haiku e GPT em tempo e acerto: veja `docs/DECISOES.md`.
const MODELO_PADRAO: &str = "claude-sonnet-5-6";

pub fn find_claude_exe() -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| !p.as_os_str().is_empty())
        .chain(env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".local/bin")))
        .map(|p| p.join("claude.exe"))
        .find(|p| p.is_file())
}

fn gone() -> ModelError {
    ModelError::Gone("O agente Claude foi encerrado. Conecte de novo.".into())
}

fn prazo() -> ModelError {
    ModelError::Retry("Tempo limite aguardando resposta do Claude.".into())
}

fn friendly_claude_label(model: &str, effort: &str) -> String {
    let low = model.to_lowercase();
    let mut base = format!("Claude {model}");
    static MODELO: std::sync::LazyLock<Option<Expressao>> =
        std::sync::LazyLock::new(|| Expressao::nova(r"(haiku|sonnet|opus)-(\d+)-(\d+)").ok());
    if let Some(re) = MODELO.as_ref()
        && let Some(m) = re.crua().captures(&low)
    {
        let nome = match &m[1] {
            "haiku" => "Haiku",
            "sonnet" => "Sonnet",
            _ => "Opus",
        };
        base = format!("Claude {nome} {}.{}", &m[2], &m[3]);
        if nome == "Haiku" {
            return base;
        }
    } else if low.contains("haiku") {
        return "Claude Haiku".into();
    } else if low.contains("opus") {
        base = "Claude Opus".into()
    } else if low.contains("sonnet") {
        base = "Claude Sonnet".into()
    } else if model.is_empty() {
        base = "Claude".into()
    }
    if !effort.is_empty() {
        base.push_str("  ·  ");
        base.push_str(effort)
    }
    base
}

fn hora(ts: f64) -> Option<String> {
    if ts == 0. || !(-11644473600.0..253402300800.0).contains(&ts) {
        return None;
    }
    let ticks = ((ts + 11644473600.) * 1e7) as u64;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: buffers válidos e distintos, None seleciona o fuso do sistema.
    unsafe {
        FileTimeToSystemTime(&ft, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(format!(
        " e volta às {:02}:{:02}",
        local.wHour, local.wMinute
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ErroCli {
    Cota,
    Login,
    Outro,
}

pub(crate) fn classificar_erro_cli(texto: &str) -> ErroCli {
    static COTA: std::sync::LazyLock<Option<Expressao>> = std::sync::LazyLock::new(|| {
        Expressao::nova(
            r"(?i)quota|rate[_ ]?limit|usage limit|hit your limit|limit reached|out of (?:extra )?(?:credits|usage)|\b429\b|overloaded",
        )
        .ok()
    });
    static LOGIN_RE: std::sync::LazyLock<Option<Expressao>> = std::sync::LazyLock::new(|| {
        Expressao::nova(
            r"(?i)unauthenticated|unauthorized|not logged in|authentication|\blogin\b|\b401\b",
        )
        .ok()
    });
    if COTA.as_ref().is_some_and(|r| r.is_match(texto)) {
        ErroCli::Cota
    } else if LOGIN_RE.as_ref().is_some_and(|r| r.is_match(texto)) {
        ErroCli::Login
    } else {
        ErroCli::Outro
    }
}

fn erro(ev: &Value) -> ModelError {
    let v = if ev["result"].is_null() || ev["result"] == "" {
        &ev["error"]
    } else {
        &ev["result"]
    };
    let texto = v
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v.to_string());
    match classificar_erro_cli(&texto) {
        ErroCli::Cota => {
            ModelError::Gone("A cota do Claude acabou. Dá para trocar de IA no menu.".into())
        }
        ErroCli::Login => ModelError::Login(LOGIN.into()),
        ErroCli::Outro => ModelError::Retry("O Claude retornou erro neste turno.".into()),
    }
}

#[derive(Clone)]
struct Inicio {
    exe: PathBuf,
    pasta: PathBuf,
    model: String,
    effort: String,
}

impl Inicio {
    fn abrir(&self) -> Result<Processo, ModelError> {
        let mut args = vec![
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--tools",
            "",
            "--safe-mode",
            "--strict-mcp-config",
            "--no-chrome",
            "--disable-slash-commands",
            "--no-session-persistence",
            "--permission-prompts",
            "none",
            "--system-prompt",
            SYSTEM_FAZER,
            "--model",
            &self.model,
        ];
        if !self.effort.is_empty() {
            args.extend(["--effort", &self.effort])
        }
        Processo::iniciar(&self.exe, &args, &self.pasta).map_err(|_| gone())
    }
}

struct Resposta {
    evento: Value,
    texto: String,
    ferramenta: bool,
    cota: Option<String>,
}

pub struct Claude {
    pronta: Option<Processo>,
    uso: Vec<(&'static str, u64)>,
    inicio: Inicio,
    label: String,
    limite: i64,
    turns: u32,
    proc: Option<Processo>,
    proxima: Option<JoinHandle<Result<Processo, ModelError>>>,
    prazo: Duration,
}

impl Claude {
    pub fn connect(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        c: &Cancelamento,
    ) -> Result<Self, ModelError> {
        Self::com_prazos(exe, cfg, pasta, c, AUTH, RESPOSTA)
    }

    fn com_prazos(
        exe: &Path,
        cfg: &Config,
        pasta: &Path,
        c: &Cancelamento,
        auth: Duration,
        prazo: Duration,
    ) -> Result<Self, ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        std::fs::create_dir_all(pasta).map_err(|_| gone())?;
        let status = rodar(exe, &["auth", "status"], pasta, auth, c);
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if !serde_json::from_str::<Value>(&status.map_err(|_| gone())?.saida)
            .is_ok_and(|s| s["loggedIn"] == true)
        {
            return Err(ModelError::Login(LOGIN.into()));
        }
        let model = match cfg.agent_model.trim() {
            "" => MODELO_PADRAO,
            m => m,
        }
        .to_owned();
        let mut effort = cfg.agent_effort.trim().to_lowercase();
        // O Haiku só recebe esforço se a pessoa escolheu um.
        if effort.is_empty() && !model.to_lowercase().contains("haiku") {
            effort = "low".into();
        }
        let label = friendly_claude_label(&model, &effort);
        let inicio = Inicio {
            exe: exe.into(),
            pasta: pasta.into(),
            model,
            effort,
        };
        let proc = inicio.abrir()?;
        if c.cancelado() {
            retirar(proc);
            return Err(ModelError::Cancelled);
        }
        Ok(Self {
            pronta: None,
            uso: vec![],
            inicio,
            label,
            limite: cfg.max_turns_per_session,
            turns: 0,
            proc: Some(proc),
            proxima: None,
            prazo,
        })
    }

    fn receber(&mut self, fim: Instant, c: &Cancelamento) -> Result<Resposta, ModelError> {
        let mut texto = String::new();
        let mut ferramenta = false;
        let mut cota = false;
        let mut reset = None;
        loop {
            let restante = fim.saturating_duration_since(Instant::now());
            if restante.is_zero() {
                return Err(prazo());
            }
            let ev = match self.proc.as_ref().ok_or_else(gone)?.receber(restante, c) {
                Recebido::Mensagem(v) => v,
                Recebido::Fim => return Err(gone()),
                Recebido::Prazo => return Err(prazo()),
                Recebido::Cancelado => return Err(ModelError::Cancelled),
            };
            match ev["type"].as_str() {
                Some("system") if ev["subtype"] == "init" => {
                    if let Some(m) = ev["model"].as_str().filter(|m| !m.is_empty()) {
                        self.label = friendly_claude_label(m, &self.inicio.effort)
                    }
                }
                Some("assistant") => {
                    if let Some(blocos) = ev["message"]["content"].as_array() {
                        for b in blocos {
                            match b["type"].as_str() {
                                Some("text") => {
                                    texto.push_str(b["text"].as_str().unwrap_or_default())
                                }
                                Some("tool_use") => ferramenta = true,
                                _ => {}
                            }
                        }
                    }
                }
                Some("rate_limit_event") if ev["rate_limit_info"]["status"] == "rejected" => {
                    cota = true;
                    reset = ev["rate_limit_info"]["resetsAt"].as_f64().or(reset)
                }
                Some("result") => {
                    return Ok(Resposta {
                        evento: ev,
                        texto,
                        ferramenta,
                        cota: cota.then(|| reset.and_then(hora).unwrap_or_default()),
                    });
                }
                _ => {}
            }
        }
    }
}

fn retirar(p: Processo) {
    thread::spawn(move || drop(p));
}

impl Model for Claude {
    fn last_usage(&self) -> &[(&'static str, u64)] {
        &self.uso
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn accepts_audio(&self) -> bool {
        false
    }

    fn alive(&self) -> bool {
        self.proc.as_ref().is_some_and(Processo::vivo)
    }

    fn turns(&self) -> u32 {
        self.turns
    }

    fn warm(&mut self) {
        if self.pronta.as_ref().is_some_and(Processo::vivo) {
            return;
        }
        if let Some(p) = self.pronta.take() {
            retirar(p)
        }
        if let Some(t) = self.proxima.take() {
            if !t.is_finished() {
                self.proxima = Some(t);
                return;
            }
            if let Ok(Ok(p)) = t.join() {
                if p.vivo() {
                    self.pronta = Some(p);
                    return;
                }
                retirar(p)
            }
        }
        let inicio = self.inicio.clone();
        self.proxima = Some(thread::spawn(move || inicio.abrir()));
    }

    fn begin_task(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        if self.alive() && i64::from(self.turns) < self.limite {
            return Ok(());
        }
        let mut nova = self.pronta.take();
        if nova.as_ref().is_some_and(|p| !p.vivo())
            && let Some(p) = nova.take()
        {
            retirar(p)
        }
        if let Some(t) = self.proxima.take() {
            while !t.is_finished() {
                if !c.esperar(PASSO) {
                    self.proxima = Some(t);
                    return Err(ModelError::Cancelled);
                }
            }
            if let Ok(Ok(p)) = t.join() {
                if p.vivo() { nova = Some(p) } else { retirar(p) }
            }
        }
        let p = match nova {
            Some(p) => p,
            None => self.inicio.abrir()?,
        };
        if let Some(old) = self.proc.replace(p) {
            retirar(old)
        }
        self.turns = 0;
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(())
    }

    fn ask(&mut self, turn: Turn<'_>, c: &Cancelamento) -> Result<String, ModelError> {
        let fim = Instant::now() + self.prazo;
        let resposta = (|| {
            if c.cancelado() {
                return Err(ModelError::Cancelled);
            }
            // Prazo vencido descarta a conversa, mas a tarefa pode perguntar de novo.
            if self.proc.is_none() {
                self.begin_task(c)?;
            }
            let p = self.proc.take().ok_or_else(gone)?;
            let texto = turn.prompt.to_owned();
            let imagem = turn
                .image
                .filter(|i| !i.bytes.is_empty())
                .map(|i| (i.mime, i.bytes.clone()));
            let cancelamento = c.clone();
            let envio = thread::spawn(move || {
                let mut content = vec![json!({"type":"text","text":texto})];
                if let Some((mime, bytes)) = imagem {
                    content.push(json!({"type":"image","source":{"type":"base64","media_type":if mime.is_empty(){"image/jpeg"}else{mime},"data":base64(&bytes)}}))
                }
                if cancelamento.cancelado() {
                    return Err(ModelError::Cancelled);
                }
                if Instant::now() >= fim {
                    return Err(prazo());
                }
                p.enviar(&json!({"type":"user","message":{"role":"user","content":content}}))
                    .map_err(|_| gone())?;
                Ok::<_, ModelError>(p)
            });
            while !envio.is_finished() {
                if !c.esperar(PASSO) || Instant::now() >= fim {
                    // Quem espera o envio e encerra o processo é outra thread.
                    thread::spawn(move || drop(envio.join()));
                    return Err(if c.cancelado() {
                        ModelError::Cancelled
                    } else {
                        prazo()
                    });
                }
            }
            self.proc = Some(envio.join().map_err(|_| gone())??);
            self.receber(fim, c)
        })();
        let resposta = if c.cancelado() {
            Err(ModelError::Cancelled)
        } else if Instant::now() >= fim {
            Err(prazo())
        } else {
            resposta
        };
        let Resposta {
            evento: mut ev,
            texto,
            ferramenta,
            cota,
        } = match resposta {
            Ok(ev) => ev,
            Err(e) => {
                if let Some(p) = self.proc.take() {
                    retirar(p)
                }
                self.turns = 0;
                self.warm();
                return Err(e);
            }
        };
        self.uso.clear();
        for k in [
            "input_tokens",
            "output_tokens",
            "cache_read_input_tokens",
            "cache_creation_input_tokens",
        ] {
            if let Some(v) = ev["usage"][k].as_f64().filter(|v| *v >= 0.) {
                self.uso
                    .push((k, ev["usage"][k].as_u64().unwrap_or(v as u64)))
            }
        }
        if let Some(s) = cota {
            return Err(ModelError::Gone(format!(
                "A cota do Claude acabou{s}. Dá para trocar de IA no menu."
            )));
        }
        if ev["is_error"] == true {
            return Err(erro(&ev));
        }
        if ferramenta {
            return Err(ModelError::Retry(
                "O agente tentou usar uma ferramenta. A proposta foi descartada.".into(),
            ));
        }
        self.turns = self.turns.saturating_add(1);
        Ok(match ev.get_mut("result").map(Value::take) {
            Some(Value::String(s)) if !s.trim().is_empty() => s,
            _ => texto,
        })
    }
}

impl Drop for Claude {
    fn drop(&mut self) {
        if let Some(t) = self.proxima.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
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
                "claude_falso",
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
            .find(|v| v["target"]["name"] == "claude_falso" && v["executable"].is_string())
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
    fn prazo_descarta_resposta_atrasada() {
        let exe = falso();
        let c = Cancelamento::novo();
        let mut a = Claude::com_prazos(
            &exe,
            &Config::default(),
            exe.parent().unwrap(),
            &c,
            AUTH,
            Duration::from_millis(100),
        )
        .unwrap();
        assert!(a.ask(turn("lento"), &c) == Err(prazo()));
        assert!(!a.alive() && a.proxima.is_some());
        thread::sleep(Duration::from_millis(420));
        a.prazo = Duration::from_secs(5);
        assert!(a.ask(turn("nova"), &c).unwrap() == "nova");
    }
}
