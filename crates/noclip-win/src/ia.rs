//! Conexão real com o provedor de IA escolhido em `Config::agent_provider`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use noclip_core::cancelamento::Cancelamento;
use noclip_core::config::Config;
use noclip_core::contrato::{Model, ModelError, Provedor};

use crate::baixar;
use crate::claude::{Claude, find_claude_exe};
use crate::codex::{Codex, find_codex_exe};
use crate::gemini::Gemini;
use crate::trabalhador::Conexao;

/// Implementação real de [`Conexao`] para Gemini, Claude e Codex.
pub struct ConexaoReal {
    config: Arc<Config>,
    pasta_programa: PathBuf,
    pasta_trabalho: PathBuf,
}

impl ConexaoReal {
    pub fn nova(config: Arc<Config>, pasta_programa: PathBuf, pasta_trabalho: PathBuf) -> Self {
        Self {
            config,
            pasta_programa,
            pasta_trabalho,
        }
    }

    fn nome_provedor(&self) -> &'static str {
        match self.config.agent_provider.as_str() {
            "claude" => "Claude",
            "codex" => "Codex",
            _ => "Gemini",
        }
    }
}

impl Conexao for ConexaoReal {
    fn localizar(&mut self, c: &Cancelamento) -> Option<PathBuf> {
        if c.cancelado() {
            return None;
        }
        match self.config.agent_provider.as_str() {
            "claude" => find_claude_exe(),
            "codex" => find_codex_exe(),
            _ => baixar::find_existing_exe(&baixar::caminhos_padrao(&self.pasta_programa), c),
        }
    }

    fn falta(&self) -> (String, bool) {
        match self.config.agent_provider.as_str() {
            "claude" | "codex" => (
                format!("O {} não está neste PC.", self.nome_provedor()),
                false,
            ),
            _ => (String::new(), true),
        }
    }

    fn baixar(
        &mut self,
        avisar: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<PathBuf, String> {
        match self.config.agent_provider.as_str() {
            "claude" | "codex" => Err(self.falta().0),
            _ => baixar::install(&self.pasta_programa, avisar, c).map_err(|e| e.to_string()),
        }
    }

    fn conectar(
        &mut self,
        exe: &Path,
        pode_entrar: bool,
        avisar: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<Box<dyn Model>, ModelError> {
        match self.config.agent_provider.as_str() {
            "claude" => Claude::connect(exe, &self.config, &self.pasta_trabalho, c)
                .map(|m| Box::new(m) as Box<dyn Model>),
            "codex" => Codex::connect(exe, &self.config, &self.pasta_trabalho, c)
                .map(|m| Box::new(m) as Box<dyn Model>),
            _ => {
                let g = if pode_entrar {
                    Gemini::connect(exe, &self.config, &self.pasta_trabalho, avisar, c)?
                } else {
                    Gemini::reconnect(exe, &self.config, &self.pasta_trabalho, c)?
                };
                Ok(Box::new(g))
            }
        }
    }
}

/// A IA que já está neste PC, para quem ainda não escolheu. A do Google fica de fora: conferir
/// o programa dela lê 333 MB.
pub fn encontrar_ia() -> Option<Provedor> {
    escolher(find_claude_exe(), find_codex_exe())
}

fn escolher(claude: Option<PathBuf>, codex: Option<PathBuf>) -> Option<Provedor> {
    claude
        .map(|_| Provedor::Claude)
        .or(codex.map(|_| Provedor::Codex))
}

pub fn pagina_de_instalacao(p: Provedor) -> &'static str {
    match p {
        Provedor::Claude => "https://code.claude.com/docs/pt/setup",
        Provedor::Codex => "https://developers.openai.com/codex/cli",
        Provedor::Gemini => "https://antigravity.google",
    }
}

pub fn abrir_pagina(p: Provedor) -> bool {
    crate::programas::abrir_alvo_real(pagina_de_instalacao(p)).is_ok()
}

/// Abre o login do próprio programa da IA numa janela dele, que continua se o Noclip fechar.
/// O do Gemini acontece na conexão.
pub fn abrir_login(p: Provedor) -> bool {
    use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;
    let exe = match p {
        Provedor::Claude => find_claude_exe(),
        Provedor::Codex => find_codex_exe(),
        Provedor::Gemini => None,
    };
    exe.is_some_and(|exe| login(p, &exe, CREATE_NEW_CONSOLE.0).is_ok())
}

fn login(p: Provedor, exe: &Path, flags: u32) -> std::io::Result<std::process::Child> {
    use std::os::windows::process::CommandExt;
    let args: &[&str] = match p {
        Provedor::Claude => &["auth", "login"],
        Provedor::Codex => &["login"],
        Provedor::Gemini => return Err(std::io::ErrorKind::Unsupported.into()),
    };
    std::process::Command::new(exe)
        .args(args)
        .creation_flags(flags)
        .spawn()
}

#[cfg(test)]
mod testes_inicio {
    use super::*;
    #[test]
    fn escolha_e_paginas() {
        let exe = || Some(PathBuf::from("ia.exe"));
        assert_eq!(escolher(exe(), exe()), Some(Provedor::Claude));
        assert_eq!(escolher(None, exe()), Some(Provedor::Codex));
        assert_eq!(escolher(None, None), None);
        assert_eq!(
            pagina_de_instalacao(Provedor::Claude),
            "https://code.claude.com/docs/pt/setup"
        );
        assert_eq!(
            pagina_de_instalacao(Provedor::Codex),
            "https://developers.openai.com/codex/cli"
        );
        assert_eq!(
            pagina_de_instalacao(Provedor::Gemini),
            "https://antigravity.google"
        );
        assert!(!abrir_login(Provedor::Gemini));
    }
    #[test]
    fn argumentos_login() {
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        let out = std::process::Command::new("cargo")
            .args([
                "build",
                "-p",
                "noclip-win",
                "--example",
                "login_falso",
                "--locked",
                "--message-format=json",
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        let exe: PathBuf = String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .find(|v| v["target"]["name"] == "login_falso" && v["executable"].is_string())
            .unwrap()["executable"]
            .as_str()
            .unwrap()
            .into();
        for (p, args) in [(Provedor::Claude, "auth login"), (Provedor::Codex, "login")] {
            let mut filho = login(p, &exe, CREATE_NO_WINDOW.0).unwrap();
            let arquivo = std::env::temp_dir().join(format!("noclip-login-{}.txt", filho.id()));
            assert!(filho.wait().unwrap().success());
            assert_eq!(std::fs::read_to_string(&arquivo).unwrap(), args);
            std::fs::remove_file(arquivo).unwrap();
        }
    }
}
