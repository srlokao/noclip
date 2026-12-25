#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use noclip_win::chave::{ARQUIVO_CHAVE, Chave, ERRO_FORMATO, ler, salvar};

static ENV_LOCK: Mutex<()> = Mutex::new(());
static SEQ_DIR: AtomicU64 = AtomicU64::new(1);

struct PastaTemp(PathBuf);

impl PastaTemp {
    fn nova(prefixo: &str) -> Self {
        let n = SEQ_DIR.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "noclip_teste_chave_{prefixo}_{}_{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PastaTemp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn limpar_env_chaves() {
    for nome in [
        "NOCLIP_OPENROUTER_API_KEY",
        "OPENROUTER_API_KEY",
        "NOCLIP_OPENAI_API_KEY",
        "OPENAI_API_KEY",
    ] {
        // SAFETY: testes deste arquivo serializam acesso ao ambiente via `ENV_LOCK`.
        unsafe { std::env::remove_var(nome) };
    }
}

#[test]
fn debug_nao_vaza_chave() {
    let chave = Chave::nova("sk-or-teste-segredo-999".to_owned());
    let texto = format!("{chave:?}");
    assert!(!texto.contains("sk-or"));
    assert!(!texto.contains("segredo"));
    assert!(!texto.contains("999"));
}

#[test]
fn validacao_e_mensagens_iguais_ao_python() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    limpar_env_chaves();
    let pasta = PastaTemp::nova("validacao");

    let invalidas = [
        "",
        "   ",
        "sk-openai-123",
        "sk-or-com espaco",
        "sk-or-com\nquebra",
        "sk-or-com\ttab",
        "sk-or-acento-á",
        "sk-or-controle-\x07",
    ];
    for ruim in invalidas {
        let err = salvar(pasta.path(), ruim).unwrap_err();
        assert_eq!(err.message, ERRO_FORMATO, "chave={ruim:?}");
        assert!(
            !err.message.contains("sk-or-"),
            "erro não pode vazar texto da chave"
        );
    }
    assert!(!pasta.path().join(ARQUIVO_CHAVE).exists());
}

#[test]
fn salvar_ler_e_prioridade_de_ambiente() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    limpar_env_chaves();
    let pasta = PastaTemp::nova("ciclo");

    // Sem arquivo nem env -> None
    assert_eq!(ler(pasta.path()), None);

    // Salva com espaços nas pontas (faz trim como no Python)
    salvar(pasta.path(), "  sk-or-teste-123  ").unwrap();
    let arq = pasta.path().join(ARQUIVO_CHAVE);
    assert!(arq.exists());
    // Conteúdo em disco não pode estar em texto aberto
    let bruto = fs::read(&arq).unwrap();
    assert!(!bruto.windows(6).any(|w| w == b"sk-or-"));

    let lida = ler(pasta.path()).unwrap();
    assert_eq!(lida.como_str(), "sk-or-teste-123");

    // OPENROUTER_API_KEY vence o arquivo
    // SAFETY: protegido por `ENV_LOCK`.
    unsafe { std::env::set_var("OPENROUTER_API_KEY", "  sk-or-env-2  ") };
    assert_eq!(ler(pasta.path()).unwrap().como_str(), "sk-or-env-2");

    // NOCLIP_OPENROUTER_API_KEY vence OPENROUTER_API_KEY
    // SAFETY: protegido por `ENV_LOCK`.
    unsafe { std::env::set_var("NOCLIP_OPENROUTER_API_KEY", "sk-or-env-1") };
    assert_eq!(ler(pasta.path()).unwrap().como_str(), "sk-or-env-1");

    // NOCLIP_OPENROUTER_API_KEY vazia cai em OPENROUTER_API_KEY (como `or` no Python)
    // SAFETY: protegido por `ENV_LOCK`.
    unsafe { std::env::set_var("NOCLIP_OPENROUTER_API_KEY", "") };
    assert_eq!(ler(pasta.path()).unwrap().como_str(), "sk-or-env-2");

    // Sobrescrita atômica troca a chave
    limpar_env_chaves();
    salvar(pasta.path(), "sk-or-teste-456").unwrap();
    assert_eq!(ler(pasta.path()).unwrap().como_str(), "sk-or-teste-456");

    // Nenhum arquivo .tmp sobrou
    let tmps: Vec<_> = fs::read_dir(pasta.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmps.is_empty(), "arquivos .tmp sobraram: {tmps:?}");
}

#[test]
fn arquivo_corrompido_retorna_none() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    limpar_env_chaves();
    let pasta = PastaTemp::nova("corrompido");

    fs::write(pasta.path().join(ARQUIVO_CHAVE), b"lixo-nao-dpapi").unwrap();
    assert_eq!(ler(pasta.path()), None);
}
