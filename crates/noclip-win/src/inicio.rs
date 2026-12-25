//! Iniciar com o Windows: valor `Noclip` na chave `Run` do usuário, igual ao que o instalador grava.

use std::{io, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::*,
    },
    core::HSTRING,
};

const NOCLIP: &str = "Noclip";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Vale para qualquer `Noclip.exe`, não só para este.
pub fn ligado() -> bool {
    ligado_em(RUN, NOCLIP)
}

/// Liga para o executável aberto agora, ou desliga.
pub fn definir(ligar: bool) -> io::Result<()> {
    let exe = ligar.then(std::env::current_exe).transpose()?;
    definir_em(RUN, NOCLIP, exe.as_deref())
}

fn ligado_em(chave: &str, nome: &str) -> bool {
    let mut dados = vec![0u16; 32770];
    let mut bytes = std::mem::size_of_val(dados.as_slice()) as u32;
    // SAFETY: o buffer gravável tem o tamanho em bytes informado e as strings vivem até o retorno.
    let erro = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(chave),
            &HSTRING::from(nome),
            RRF_RT_REG_SZ,
            None,
            Some(dados.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if erro != ERROR_SUCCESS {
        return false;
    }
    let valor = String::from_utf16_lossy(&dados[..bytes as usize / 2]);
    let valor = valor.trim_end_matches('\0').trim();
    let caminho = valor
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(valor);
    !caminho.contains('"')
        && Path::new(caminho)
            .file_name()
            .is_some_and(|arquivo| arquivo.eq_ignore_ascii_case(format!("{nome}.exe")))
}

fn definir_em(chave: &str, nome: &str, exe: Option<&Path>) -> io::Result<()> {
    let (chave, nome) = (HSTRING::from(chave), HSTRING::from(nome));
    let erro = if let Some(exe) = exe {
        let dados: Vec<u16> = std::iter::once(34)
            .chain(exe.as_os_str().encode_wide())
            .chain([34, 0])
            .collect();
        // SAFETY: REG_SZ recebe UTF-16 terminado em NUL e tamanho em bytes, com dados vivos durante a chamada.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &chave,
                &nome,
                REG_SZ.0,
                Some(dados.as_ptr().cast()),
                (dados.len() * 2) as u32,
            )
        }
    } else {
        // SAFETY: chave e nome são strings terminadas em NUL válidas durante a chamada.
        let erro = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &chave, &nome) };
        if matches!(erro, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) {
            return Ok(());
        }
        erro
    };
    if erro == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(erro.0 as i32))
    }
}

#[test]
fn inicio_em_chave_isolada() {
    struct Teste(String);
    impl Drop for Teste {
        fn drop(&mut self) {
            // SAFETY: o caminho temporário é válido durante a chamada e exclusivo deste teste.
            let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(self.0.as_str())) };
        }
    }
    let teste = Teste(format!(r"Software\NoclipTeste-{}", std::process::id()));
    let chave = &teste.0;
    let ligado = |nome| ligado_em(chave, nome);
    let definir = |nome, exe: Option<&str>| definir_em(chave, nome, exe.map(Path::new)).unwrap();
    definir(NOCLIP, None);
    assert!(!ligado(NOCLIP));
    definir(NOCLIP, Some(r"C:\Outra pasta\NOCLIP.exe"));
    assert!(ligado(NOCLIP));
    definir(NOCLIP, Some(r"C:\Outra pasta\OutroNoclip.exe"));
    assert!(!ligado(NOCLIP));
    definir(NOCLIP, None);
    definir(NOCLIP, None);
    assert!(!ligado(NOCLIP));
}
