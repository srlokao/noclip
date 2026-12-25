//! Atualização do próprio Noclip: procurar, conferir, trocar o arquivo e voltar atrás.
//!
//! Quem publica usa `ferramentas/publicar.ps1`. Nada aqui escreve log, e os erros não levam
//! endereço nem caminho.

use crate::internet::{Conexao, Destino, ErroRede};
use noclip_core::cancelamento::Cancelamento;
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::Path,
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::Cryptography::*,
        Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW},
        System::{Registry::*, Threading::*},
    },
    core::{HSTRING, PWSTR, w},
};

/// Onde fica `atualizacao.json`. A assinatura é o mesmo caminho com `.sig`; o exe fica ao lado.
pub struct Origem {
    pub destino: Destino,
    pub caminho: String,
}

/// `Noclip.novo.exe` está na pasta do programa, conferido e testado.
#[derive(Debug)]
pub struct Pronta {
    pub versao: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroAtualizacao {
    Rede,
    Assinatura,
    Manifesto,
    Arquivo,
    Disco,
    NaoAbre,
    Cancelado,
}
use ErroAtualizacao::*;
type Resultado<T> = Result<T, ErroAtualizacao>;

struct Sha(BCRYPT_HASH_HANDLE);
impl Sha {
    fn novo() -> Resultado<Self> {
        let mut h = Default::default();
        // SAFETY: o provedor do sistema aloca o estado e inicializa h.
        unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut h, None, None, 0).ok() }
            .map_err(|_| Arquivo)?;
        Ok(Self(h))
    }
    fn incluir(&mut self, b: &[u8]) -> Resultado<()> {
        // SAFETY: estado vivo e bloco emprestado durante a chamada.
        unsafe { BCryptHashData(self.0, b, 0).ok() }.map_err(|_| Arquivo)
    }
    fn fim(self) -> Resultado<[u8; 32]> {
        let mut b = [0; 32];
        // SAFETY: saída com o tamanho do SHA-256.
        unsafe { BCryptFinishHash(self.0, &mut b, 0).ok() }.map_err(|_| Arquivo)?;
        Ok(b)
    }
}
impl Drop for Sha {
    fn drop(&mut self) {
        // SAFETY: único dono do estado.
        let _ = unsafe { BCryptDestroyHash(self.0) };
    }
}

/// ECDSA P-256 sobre o SHA-256 dos bytes exatos do JSON. Vem antes de interpretar qualquer coisa.
fn validar(json: &[u8], sig: &[u8], xy: &[u8; 64]) -> Resultado<()> {
    let s = std::str::from_utf8(sig)
        .map_err(|_| Assinatura)?
        .trim_ascii();
    if s.len() != 88
        || !s.ends_with("==")
        || !s.as_bytes()[..86]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(b))
    {
        return Err(Assinatura);
    }
    let mut rs = [0; 64];
    let mut n = 64;
    let mut sha = Sha::novo()?;
    sha.incluir(json)?;
    let resumo = sha.fim()?;
    let mut blob = b"ECS1\x20\0\0\0".to_vec();
    blob.extend(xy);
    let mut chave = Default::default();
    // SAFETY: capacidade de rs em n, blob ECC de 72 bytes e chave liberada após verificar.
    unsafe {
        CryptStringToBinaryW(
            &s.encode_utf16().collect::<Vec<_>>(),
            CRYPT_STRING_BASE64,
            Some(rs.as_mut_ptr()),
            &mut n,
            None,
            None,
        )
        .map_err(|_| Assinatura)?;
        if n != 64 {
            return Err(Assinatura);
        }
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &mut chave,
            &blob,
            0,
        )
        .ok()
        .map_err(|_| Assinatura)?;
        let r = BCryptVerifySignature(chave, None, &resumo, &rs, BCRYPT_FLAGS(0)).ok();
        let _ = BCryptDestroyKey(chave);
        r.map_err(|_| Assinatura)
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Dados {
    versao: String,
    arquivo: String,
    tamanho: usize,
    sha256: String,
}

fn numeros(s: &str) -> Resultado<[u64; 3]> {
    let mut partes = s.split('.');
    let mut v = [0; 3];
    for n in &mut v {
        let p = partes.next().ok_or(Manifesto)?;
        if (p.len() > 1 && p.starts_with('0')) || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Manifesto);
        }
        *n = p.parse().map_err(|_| Manifesto)?;
    }
    if partes.next().is_some() {
        return Err(Manifesto);
    }
    Ok(v)
}

fn receber(
    con: &Conexao,
    path: &str,
    c: &Cancelamento,
    f: impl FnMut(&[u8]) -> Resultado<()>,
) -> Resultado<()> {
    match con.get_em_pedacos(path, Duration::from_secs(20), c, f) {
        Ok(Ok(200)) => Ok(()),
        Ok(Err(e)) => Err(e),
        Err(ErroRede::Cancelado) => Err(Cancelado),
        _ => Err(Rede),
    }
}

impl Dados {
    /// Tamanho e SHA-256, parando assim que passar do tamanho.
    fn conferir(
        &self,
        mut ler: impl FnMut(&mut dyn FnMut(&[u8]) -> Resultado<()>) -> Resultado<()>,
    ) -> Resultado<()> {
        let mut h = Sha::novo()?;
        let mut total = 0;
        ler(&mut |b| {
            total += b.len();
            if total > self.tamanho {
                return Err(Arquivo);
            }
            h.incluir(b)
        })?;
        if total != self.tamanho
            || h.fim()?
                .iter()
                .zip(self.sha256.as_bytes().as_chunks::<2>().0)
                .any(|(b, x)| format!("{b:02x}").as_bytes() != x)
        {
            return Err(Arquivo);
        }
        Ok(())
    }
}

/// `None` sem versão mais nova. Em qualquer erro, nada fica na pasta.
pub fn procurar(
    origem: &Origem,
    chave_publica: &[u8; 64],
    versao_atual: &str,
    pasta: &Path,
    c: &Cancelamento,
) -> Resultado<Option<Pronta>> {
    let con = Conexao::nova(origem.destino.clone()).map_err(|_| Rede)?;
    let pequeno = |path: &str, erro| {
        let mut v = Vec::new();
        receber(&con, path, c, |b| {
            if v.len() + b.len() > 4096 {
                return Err(erro);
            }
            v.extend_from_slice(b);
            Ok(())
        })?;
        Ok(v)
    };
    let json = pequeno(&origem.caminho, Manifesto)?;
    let sig = pequeno(&format!("{}.sig", origem.caminho), Assinatura)?;
    validar(&json, &sig, chave_publica)?;
    let d: Dados = serde_json::from_slice(&json).map_err(|_| Manifesto)?;
    if !d.arquivo.ends_with(".exe")
        || d.arquivo.contains("..")
        || !d
            .arquivo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || !(1..=50 * 1024 * 1024).contains(&d.tamanho)
        || d.sha256.len() != 64
        || !d
            .sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(Manifesto);
    }
    if numeros(&d.versao)? <= numeros(versao_atual)? {
        return Ok(None);
    }
    let novo = pasta.join("Noclip.novo.exe");
    let base = origem.caminho.rsplit_once('/').map_or("", |(p, _)| p);
    let preparar = || {
        let cache = d.conferir(|adicionar| {
            let mut f = File::open(&novo).map_err(|_| Disco)?;
            let mut buf = [0; 65536];
            loop {
                if c.cancelado() {
                    return Err(Cancelado);
                }
                let n = f.read(&mut buf).map_err(|_| Disco)?;
                if n == 0 {
                    return Ok(());
                }
                adicionar(&buf[..n])?
            }
        });
        if c.cancelado() {
            return Err(Cancelado);
        }
        if cache.is_err() {
            if novo.exists() {
                fs::remove_file(&novo).map_err(|_| Disco)?
            }
            let mut f = File::create_new(&novo).map_err(|_| Disco)?;
            d.conferir(|adicionar| {
                receber(&con, &format!("{base}/{}", d.arquivo), c, |b| {
                    adicionar(b)?;
                    f.write_all(b).map_err(|_| Disco)
                })
            })?;
        }
        let mut filho = Command::new(&novo)
            .arg("--conferir")
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map_err(|_| NaoAbre)?;
        let inicio = Instant::now();
        loop {
            if c.cancelado() || inicio.elapsed() >= Duration::from_secs(10) {
                break;
            }
            match filho.try_wait() {
                Ok(Some(s)) if s.success() => return Ok(()),
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
                _ => break,
            }
        }
        let _ = filho.kill();
        let _ = filho.wait();
        Err(if c.cancelado() { Cancelado } else { NaoAbre })
    };
    if let Err(e) = preparar() {
        let _ = fs::remove_file(novo);
        return Err(e);
    }
    Ok(Some(Pronta { versao: d.versao }))
}

/// `Noclip.novo.exe` vira `Noclip.exe`, que vira `Noclip.anterior.exe`. Funciona com ele aberto.
pub fn trocar(pasta: &Path) -> io::Result<()> {
    let alvo = pasta.join("Noclip.exe");
    let copia = pasta.join("Noclip.anterior.exe");
    // SAFETY: caminhos UTF-16 terminados em zero e vivos na chamada, sem parâmetros reservados.
    let r = unsafe {
        ReplaceFileW(
            &HSTRING::from(alvo.as_path()),
            &HSTRING::from(pasta.join("Noclip.novo.exe").as_path()),
            &HSTRING::from(copia.as_path()),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    };
    if let Err(e) = r {
        if e.code() == ERROR_UNABLE_TO_MOVE_REPLACEMENT_2.to_hresult() {
            // O Windows deixou só o anterior, com o nome da cópia.
            fs::rename(copia, alvo)?
        }
        return Err(e.into());
    }
    Ok(())
}

/// Volta para `Noclip.anterior.exe`, que costuma ser o programa em execução: `ReplaceFileW` não o
/// aceita assim, mas trocar o nome é permitido.
pub fn desfazer(pasta: &Path) -> io::Result<()> {
    let alvo = pasta.join("Noclip.exe");
    let recusado = pasta.join("Noclip.novo.exe");
    fs::rename(&alvo, &recusado)?;
    if let Err(e) = fs::rename(pasta.join("Noclip.anterior.exe"), &alvo) {
        fs::rename(recusado, alvo)?;
        return Err(e);
    }
    let _ = fs::remove_file(recusado);
    Ok(())
}

const PREFIXO: &str = r"Local\Noclip_Aberto_";

/// Outro Noclip que acabou de ser aberto. Soltar isto não o fecha.
pub struct Reaberto {
    evento: OwnedHandle,
    processo: OwnedHandle,
}

/// Abre o Noclip de novo. Ele espera este sair e, já na tela, chama [`avisar_aberto`]. Com
/// `conectar`, entra logo na IA que a pessoa acabou de escolher.
pub fn reabrir(exe: &Path, conectar: bool) -> io::Result<Reaberto> {
    let conectar = if conectar { " --conectar" } else { "" };
    let nome = format!(
        "{PREFIXO}{}_{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos()
    );
    let mut linha = OsStr::new("\"")
        .encode_wide()
        .chain(exe.as_os_str().encode_wide())
        .chain(format!("\" --esperar {nome}{conectar}\0").encode_utf16())
        .collect::<Vec<_>>();
    let si = STARTUPINFOW {
        cb: std::mem::size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: linha mutável terminada em zero, handles novos transferidos uma vez.
    unsafe {
        let evento =
            OwnedHandle::from_raw_handle(CreateEventW(None, true, false, &HSTRING::from(nome))?.0);
        let mut abrir = |flags| {
            CreateProcessW(
                &HSTRING::from(exe),
                Some(PWSTR(linha.as_mut_ptr())),
                None,
                None,
                false,
                flags,
                None,
                None,
                &si,
                &mut pi,
            )
        };
        match abrir(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB) {
            Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => abrir(CREATE_NO_WINDOW)?,
            r => r?,
        }
        drop(OwnedHandle::from_raw_handle(pi.hThread.0));
        Ok(Reaberto {
            evento,
            processo: OwnedHandle::from_raw_handle(pi.hProcess.0),
        })
    }
}

impl Reaberto {
    /// `false` se ele saiu ou não avisou no prazo; nesse caso ele é encerrado.
    pub fn esperar_abrir(self, prazo: Duration) -> bool {
        let p = HANDLE(self.processo.as_raw_handle());
        // SAFETY: ambos os handles ficam vivos até terminar a espera.
        unsafe {
            if WaitForMultipleObjects(
                &[HANDLE(self.evento.as_raw_handle()), p],
                false,
                prazo.as_millis().min(u32::MAX as u128 - 1) as u32,
            ) == WAIT_OBJECT_0
            {
                return true;
            }
            if TerminateProcess(p, 1).is_ok() {
                WaitForSingleObject(p, INFINITE);
            }
            false
        }
    }
}

pub fn avisar_aberto(evento: &OsStr) {
    if !evento.to_string_lossy().starts_with(PREFIXO) {
        return;
    }
    // SAFETY: nome terminado em zero e handle fechado após sinalizar.
    unsafe {
        if let Ok(h) = OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(evento)) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
}

/// A versão que o Windows mostra em Aplicativos instalados. Sem instalador, não faz nada.
pub fn gravar_versao(versao: &str) -> io::Result<()> {
    gravar(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{8D4F6E2A-9B31-4C7A-A512-6F3E0D19B4C7}_is1",
        versao,
    )
}

fn gravar(caminho: &str, v: &str) -> io::Result<()> {
    let mut k = HKEY::default();
    let dados: Vec<_> = v
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: abre somente chave existente e escreve UTF-16 incluindo o terminador.
    unsafe {
        let r = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(caminho),
            None,
            KEY_SET_VALUE,
            &mut k,
        );
        if r == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        r.ok()?;
        let r = RegSetValueExW(k, w!("DisplayVersion"), None, REG_SZ, Some(&dados));
        let _ = RegCloseKey(k);
        r.ok()?;
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[allow(clippy::unwrap_used)]
fn registro_atualizar() {
    let nome = format!(r"Software\NoclipTeste-atualizar-{}", std::process::id());
    let caminho = HSTRING::from(nome.as_str());
    gravar(&nome, "1.0.0").unwrap();
    let mut k = HKEY::default();
    let mut estado = REG_CREATE_KEY_DISPOSITION::default();
    // SAFETY: chave temporária do teste e buffer com capacidade indicada em n.
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &caminho,
            None,
            None,
            REG_OPTION_VOLATILE,
            KEY_READ | KEY_WRITE,
            None,
            &mut k,
            Some(&mut estado),
        )
        .ok()
        .unwrap();
        assert_eq!(estado, REG_CREATED_NEW_KEY);
        let escrita = gravar(&nome, "1.2.3");
        let mut bytes = [0u8; 12];
        let mut n = 12;
        let leitura = RegQueryValueExW(
            k,
            w!("DisplayVersion"),
            None,
            None,
            Some(bytes.as_mut_ptr()),
            Some(&mut n),
        );
        RegCloseKey(k).ok().unwrap();
        RegDeleteKeyW(HKEY_CURRENT_USER, &caminho).ok().unwrap();
        escrita.unwrap();
        leitura.ok().unwrap();
        assert_eq!(bytes, *b"1\0.\x002\0.\x003\0\0\0");
    }
}
