//! Chave opcional do OpenRouter protegida pela DPAPI do usuário do Windows.

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering, compiler_fence};

use noclip_core::contrato::DiagError;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Nome do arquivo protegido dentro da pasta de dados do Noclip.
pub const ARQUIVO_CHAVE: &str = "openrouter.dpapi";

/// Mensagem de erro exata do Python para chave inválida.
pub const ERRO_FORMATO: &str = "Formato inesperado para uma chave do OpenRouter.";

fn falha(mensagem: &str) -> DiagError {
    DiagError::new("NOCLIP-E11", "chave", mensagem)
}

static SEQ_TMP: AtomicU64 = AtomicU64::new(1);

/// Chave secreta em memória: nunca aparece em `Debug` e é zerada ao ser solta.
#[derive(Clone, PartialEq, Eq)]
pub struct Chave(String);

impl Chave {
    pub fn nova(texto: String) -> Self {
        Self(texto)
    }

    pub fn como_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Chave {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Chave(***)")
    }
}

impl Drop for Chave {
    fn drop(&mut self) {
        // SAFETY: `as_bytes_mut` modifica os bytes de uma String própria prestes a ser liberada;
        // escrever zeros mantém UTF-8 válido.
        let bytes = unsafe { self.0.as_bytes_mut() };
        zerar_bytes(bytes);
    }
}

/// Zera um buffer de bytes evitando que o compilador remova a escrita.
pub(crate) fn zerar_bytes(bytes: &mut [u8]) {
    for b in bytes {
        // SAFETY: `b` é um ponteiro válido e alinhado para escrita exclusiva.
        unsafe { ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
}

fn dpapi(entrada: &[u8], proteger: bool) -> Result<Vec<u8>, DiagError> {
    let mut copia = entrada.to_vec();
    let src = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(copia.len()).map_err(|_| falha("Chave grande demais."))?,
        pbData: copia.as_mut_ptr(),
    };
    let mut dst = CRYPT_INTEGER_BLOB::default();

    // SAFETY: `src` aponta para `copia` válido durante a chamada; `CRYPTPROTECT_UI_FORBIDDEN`
    // garante que nenhuma janela do Windows seja aberta.
    let res = unsafe {
        if proteger {
            CryptProtectData(
                &src,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        }
    };
    zerar_bytes(&mut copia);

    if res.is_err() {
        return Err(falha(
            "Não foi possível acessar a proteção de chave do Windows.",
        ));
    }

    let len = dst.cbData as usize;
    let saida = if dst.pbData.is_null() || len == 0 {
        Vec::new()
    } else {
        // SAFETY: `CryptProtectData`/`CryptUnprotectData` alocou `dst.pbData` com `len` bytes.
        let fatia = unsafe { std::slice::from_raw_parts_mut(dst.pbData, len) };
        let v = fatia.to_vec();
        zerar_bytes(fatia);
        v
    };

    if !dst.pbData.is_null() {
        // SAFETY: `dst.pbData` foi alocado pela DPAPI com `LocalAlloc` e deve ser liberado com `LocalFree`.
        let _ = unsafe { LocalFree(Some(HLOCAL(dst.pbData.cast()))) };
    }

    Ok(saida)
}

/// Lê a chave do OpenRouter: primeiro das variáveis de ambiente (`NOCLIP_OPENROUTER_API_KEY`,
/// depois `OPENROUTER_API_KEY`), e se ausentes, do arquivo `openrouter.dpapi` dentro de `pasta`.
pub fn ler(pasta: &Path) -> Option<Chave> {
    let env = std::env::var("NOCLIP_OPENROUTER_API_KEY")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            std::env::var("OPENROUTER_API_KEY")
                .ok()
                .filter(|v| !v.is_empty())
        });
    if let Some(mut valor) = env {
        let limpa = valor.trim().to_owned();
        // SAFETY: zerar bytes com 0 mantém UTF-8 válido antes de soltar `valor`.
        zerar_bytes(unsafe { valor.as_bytes_mut() });
        return (!limpa.is_empty()).then_some(Chave(limpa));
    }

    let protegido = fs::read(pasta.join(ARQUIVO_CHAVE)).ok()?;
    let mut aberto = dpapi(&protegido, false).ok()?;
    if !aberto.is_ascii() {
        zerar_bytes(&mut aberto);
        return None;
    }
    let texto = match String::from_utf8(aberto) {
        Ok(s) => s,
        Err(err) => {
            let mut bytes = err.into_bytes();
            zerar_bytes(&mut bytes);
            return None;
        }
    };
    Some(Chave(texto))
}

/// Valida e salva a chave do OpenRouter em `pasta/openrouter.dpapi` com escrita atômica.
pub fn salvar(pasta: &Path, chave: &str) -> Result<(), DiagError> {
    let limpa = chave.trim();
    let valida = limpa.starts_with("sk-or-")
        && limpa.is_ascii()
        && limpa.bytes().all(|b| (0x21..=0x7E).contains(&b));
    if !valida {
        return Err(falha(ERRO_FORMATO));
    }

    let protegido = dpapi(limpa.as_bytes(), true)?;
    fs::create_dir_all(pasta).map_err(|_| falha("Não foi possível criar a pasta da chave."))?;

    let alvo = pasta.join(ARQUIVO_CHAVE);
    let pid = std::process::id();
    let seq = SEQ_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = pasta.join(format!("{ARQUIVO_CHAVE}.{pid}.{seq}.tmp"));

    let res_escrita = (|| -> std::io::Result<()> {
        let mut arq = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        arq.write_all(&protegido)?;
        arq.sync_all()?;
        Ok(())
    })();

    if res_escrita.is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(falha(
            "Não foi possível gravar o arquivo temporário da chave.",
        ));
    }

    if fs::rename(&tmp, &alvo).is_err() {
        let _ = fs::remove_file(&tmp);
        return Err(falha("Não foi possível substituir o arquivo da chave."));
    }

    Ok(())
}
