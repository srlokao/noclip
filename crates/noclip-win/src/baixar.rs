//! Download e verificação por tamanho e SHA-512 do agente do Google (`agy`).

use std::env;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::mem::{offset_of, size_of};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use noclip_core::cancelamento::Cancelamento;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL, HANDLE,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS,
    BCRYPT_SHA512_ALGORITHM, BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash,
    BCryptFinishHash, BCryptHashData, BCryptOpenAlgorithmProvider,
};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_RENAME_INFO, FILE_SHARE_READ,
    FileRenameInfo, SetFileInformationByHandle,
};

use crate::internet::{Conexao, Destino, ErroRede};

pub const URL: &str = "https://storage.googleapis.com/antigravity-public/antigravity-cli/1.6.2-5702762789470208/windows-x64/cli_windows_x64.exe";
pub const HOST: &str = "storage.googleapis.com";
pub const CAMINHO_URL: &str =
    "/antigravity-public/antigravity-cli/1.6.2-5702762789470208/windows-x64/cli_windows_x64.exe";
pub const SIZE: u64 = 332_987_400;
pub const DIGEST: &str = "21c225dd4ffa6f7981768bc51deb5cb16dfb9a99487077776e4c52a67a0b5274ddc849c3e2fa99400a620a5122fed90e446c48ec9ec84004c42c6722668424f2";
pub const NOME_EXE: &str = "agy-1.6.2.exe";

const BLOCO_LEITURA: usize = 1024 * 1024;
const PRAZO_ETAPA: Duration = Duration::from_secs(75);
const INTERVALO_PROGRESSO: Duration = Duration::from_millis(200);

/// Falha de download ou verificação com mensagem em português simples para a pessoa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErroDownload {
    Cancelado,
    SemEspaco(String),
    SemPermissao(String),
    SemInternet(String),
    ConferenciaReprovada(String),
    Outro(String),
}

impl fmt::Display for ErroDownload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelado => f.write_str("Cancelado."),
            Self::SemEspaco(m)
            | Self::SemPermissao(m)
            | Self::SemInternet(m)
            | Self::ConferenciaReprovada(m)
            | Self::Outro(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ErroDownload {}

struct AlgoritmoSha512(BCRYPT_ALG_HANDLE);

impl AlgoritmoSha512 {
    fn abrir() -> Result<Self, ErroDownload> {
        let mut h = BCRYPT_ALG_HANDLE::default();
        // SAFETY: `BCRYPT_SHA512_ALGORITHM` é constante válida e `h` recebe o handle do provedor.
        unsafe {
            BCryptOpenAlgorithmProvider(
                &mut h,
                BCRYPT_SHA512_ALGORITHM,
                None,
                BCRYPT_OPEN_ALGORITHM_PROVIDER_FLAGS(0),
            )
            .ok()
        }
        .map_err(|_| {
            ErroDownload::Outro("Não foi possível inicializar a verificação SHA-512.".into())
        })?;
        Ok(Self(h))
    }
}

impl Drop for AlgoritmoSha512 {
    fn drop(&mut self) {
        // SAFETY: `self.0` é um handle válido aberto por `BCryptOpenAlgorithmProvider`.
        let _ = unsafe { BCryptCloseAlgorithmProvider(self.0, 0) };
    }
}

struct HashSha512 {
    _alg: AlgoritmoSha512,
    handle: BCRYPT_HASH_HANDLE,
}

impl HashSha512 {
    fn novo() -> Result<Self, ErroDownload> {
        let alg = AlgoritmoSha512::abrir()?;
        let mut handle = BCRYPT_HASH_HANDLE::default();
        // SAFETY: `alg.0` é válido e `handle` recebe o objeto de hash SHA-512.
        unsafe { BCryptCreateHash(alg.0, &mut handle, None, None, 0).ok() }.map_err(|_| {
            ErroDownload::Outro("Não foi possível criar o calculador SHA-512.".into())
        })?;
        Ok(Self { _alg: alg, handle })
    }

    fn atualizar(&mut self, dados: &[u8]) -> Result<(), ErroDownload> {
        if dados.is_empty() {
            return Ok(());
        }
        // SAFETY: `self.handle` é válido e `dados` é legível durante a chamada.
        unsafe { BCryptHashData(self.handle, dados, 0).ok() }
            .map_err(|_| ErroDownload::Outro("Falha ao calcular a verificação SHA-512.".into()))
    }

    fn finalizar(self) -> Result<[u8; 64], ErroDownload> {
        let mut out = [0u8; 64];
        // SAFETY: `self.handle` é válido e `out` tem exatamente 64 bytes (SHA-512).
        unsafe { BCryptFinishHash(self.handle, &mut out, 0).ok() }
            .map_err(|_| ErroDownload::Outro("Falha ao finalizar a verificação SHA-512.".into()))?;
        Ok(out)
    }
}

impl Drop for HashSha512 {
    fn drop(&mut self) {
        // SAFETY: `self.handle` é válido e destruído antes de `self._alg` (ordem de campos).
        let _ = unsafe { BCryptDestroyHash(self.handle) };
    }
}

fn para_hex(bytes: &[u8; 64]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(128);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// Calcula o resumo SHA-512 em hexadecimal minúsculo de um slice em memória (usando BCrypt).
pub fn sha512_hex(dados: &[u8]) -> Result<String, ErroDownload> {
    let mut h = HashSha512::novo()?;
    for pedaco in dados.chunks(BLOCO_LEITURA) {
        h.atualizar(pedaco)?;
    }
    Ok(para_hex(&h.finalizar()?))
}

fn conferir_arquivo_aberto(
    arquivo: &mut File,
    tamanho_esperado: u64,
    resumo_esperado: &str,
    c: &Cancelamento,
) -> Result<bool, ErroDownload> {
    if c.cancelado() {
        return Err(ErroDownload::Cancelado);
    }
    let meta = arquivo.metadata().map_err(mapear_erro_io)?;
    if !meta.is_file() || meta.len() != tamanho_esperado {
        return Ok(false);
    }
    arquivo.seek(SeekFrom::Start(0)).map_err(mapear_erro_io)?;

    let mut hash = HashSha512::novo()?;
    let mut buf = vec![0u8; BLOCO_LEITURA];
    let mut total = 0u64;
    loop {
        if c.cancelado() {
            return Err(ErroDownload::Cancelado);
        }
        let n = arquivo.read(&mut buf).map_err(mapear_erro_io)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > tamanho_esperado {
            return Ok(false);
        }
        hash.atualizar(&buf[..n])?;
    }
    if total != tamanho_esperado {
        return Ok(false);
    }
    let hex = para_hex(&hash.finalizar()?);
    Ok(hex.eq_ignore_ascii_case(resumo_esperado))
}

/// Confere tamanho exato (`SIZE`) e SHA-512 (`DIGEST`) lendo em pedaços de 1 MB. Cancelável.
pub fn verify(caminho: &Path, c: &Cancelamento) -> bool {
    verify_com(caminho, SIZE, DIGEST, c)
}

#[doc(hidden)]
pub fn verify_com(caminho: &Path, tamanho: u64, resumo: &str, c: &Cancelamento) -> bool {
    if c.cancelado() {
        return false;
    }
    let Ok(mut f) = File::open(caminho) else {
        return false;
    };
    conferir_arquivo_aberto(&mut f, tamanho, resumo, c).unwrap_or(false)
}

/// Devolve os caminhos padrão onde o `agy` pode já estar instalado.
pub fn caminhos_padrao(pasta: &Path) -> Vec<PathBuf> {
    caminhos_padrao_com(pasta, env::var_os("LOCALAPPDATA").as_deref())
}

fn caminhos_padrao_com(pasta: &Path, local_appdata: Option<&std::ffi::OsStr>) -> Vec<PathBuf> {
    let mut lista = vec![pasta.join(NOME_EXE)];
    if let Some(la) = local_appdata {
        let limpo = match la.to_str() {
            Some(s) => {
                let t = s.trim();
                (!t.is_empty()).then(|| PathBuf::from(t))
            }
            None => (!la.is_empty()).then(|| PathBuf::from(la)),
        };
        if let Some(base) = limpo {
            lista.push(base.join("agy").join("bin").join("agy.exe"));
        }
    }
    lista
}

/// Devolve o primeiro candidato que passa em `verify`.
pub fn find_existing_exe(candidatos: &[PathBuf], c: &Cancelamento) -> Option<PathBuf> {
    find_existing_exe_com(candidatos, SIZE, DIGEST, c)
}

#[doc(hidden)]
pub fn find_existing_exe_com(
    candidatos: &[PathBuf],
    tamanho: u64,
    resumo: &str,
    c: &Cancelamento,
) -> Option<PathBuf> {
    for caminho in candidatos {
        if c.cancelado() {
            return None;
        }
        if verify_com(caminho, tamanho, resumo, c) {
            return Some(caminho.clone());
        }
    }
    None
}

fn mapear_erro_io(e: io::Error) -> ErroDownload {
    match e.raw_os_error() {
        Some(cod) if cod == ERROR_DISK_FULL.0 as i32 || cod == ERROR_HANDLE_DISK_FULL.0 as i32 => {
            ErroDownload::SemEspaco(
                "Não há espaço suficiente em disco para baixar o agente do Google.".into(),
            )
        }
        Some(cod) if cod == ERROR_ACCESS_DENIED.0 as i32 => ErroDownload::SemPermissao(
            "Sem permissão para gravar o agente do Google nesta pasta.".into(),
        ),
        _ if e.kind() == io::ErrorKind::PermissionDenied => ErroDownload::SemPermissao(
            "Sem permissão para gravar o agente do Google nesta pasta.".into(),
        ),
        _ => ErroDownload::Outro("Não foi possível gravar o arquivo do agente no disco.".into()),
    }
}

fn mapear_erro_rede(e: ErroRede) -> ErroDownload {
    match e {
        ErroRede::Cancelado => ErroDownload::Cancelado,
        ErroRede::Prazo => ErroDownload::SemInternet(
            "Tempo esgotado ao baixar o agente do Google. Confira a internet e tente novamente."
                .into(),
        ),
        ErroRede::ConexaoCaiu | ErroRede::Outro(_) => ErroDownload::SemInternet(
            "Sem conexão com a internet para baixar o agente do Google. Confira a rede e tente novamente."
                .into(),
        ),
    }
}

/// Guarda que remove o arquivo temporário por qualquer saída caso não tenha sido renomeado.
struct TempGuard {
    arquivo: Option<File>,
    caminho: PathBuf,
    concluido: bool,
}

impl TempGuard {
    fn criar(pasta: &Path) -> Result<Self, ErroDownload> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        for tentativa in 0u32..16 {
            let nome = format!(".{NOME_EXE}.{pid}.{nanos}.{tentativa}.tmp");
            let caminho = pasta.join(nome);
            // Abre com leitura, escrita e DELETE, compartilhando apenas leitura (nunca escrita):
            // ninguém pode alterar o arquivo entre a conferência e a troca de nome.
            let res = OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .access_mode(FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0 | DELETE.0)
                .share_mode(FILE_SHARE_READ.0)
                .open(&caminho);
            match res {
                Ok(arquivo) => {
                    return Ok(Self {
                        arquivo: Some(arquivo),
                        caminho,
                        concluido: false,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(mapear_erro_io(e)),
            }
        }
        Err(ErroDownload::Outro(
            "Não foi possível criar o arquivo temporário para o download.".into(),
        ))
    }

    fn arquivo_mut(&mut self) -> Result<&mut File, ErroDownload> {
        self.arquivo
            .as_mut()
            .ok_or_else(|| ErroDownload::Outro("Arquivo temporário já foi fechado.".into()))
    }

    /// Renomeia o arquivo ainda aberto (sem compartilhar escrita) para `destino`, substituindo se existir.
    fn renomear_aberto(&mut self, destino: &Path) -> Result<(), ErroDownload> {
        let arquivo = self.arquivo_mut()?;
        let wide: Vec<u16> = destino
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let nome_bytes = (wide.len() - 1) * size_of::<u16>();
        let header_len = offset_of!(FILE_RENAME_INFO, FileName);
        let total_bytes = header_len + wide.len() * size_of::<u16>();

        // Alinha o buffer em 8 bytes para atender o alinhamento de `FILE_RENAME_INFO`.
        let mut buf = vec![0u64; total_bytes.div_ceil(size_of::<u64>())];
        let base_ptr = buf.as_mut_ptr().cast::<u8>();
        // SAFETY: `buf` tem tamanho >= `size_of::<FILE_RENAME_INFO>()` e alinhamento >= 8.
        unsafe {
            let info = base_ptr.cast::<FILE_RENAME_INFO>();
            (*info).Anonymous.ReplaceIfExists = 1;
            (*info).RootDirectory = HANDLE::default();
            (*info).FileNameLength = nome_bytes as u32;
            ptr::copy_nonoverlapping(
                wide.as_ptr(),
                base_ptr.add(header_len).cast::<u16>(),
                wide.len(),
            );
            SetFileInformationByHandle(
                HANDLE(arquivo.as_raw_handle()),
                FileRenameInfo,
                base_ptr.cast(),
                total_bytes as u32,
            )
        }
        .map_err(|_| mapear_erro_io(io::Error::last_os_error()))?;
        self.concluido = true;
        Ok(())
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        // Fecha o handle antes de apagar o arquivo temporário.
        self.arquivo.take();
        if !self.concluido {
            let _ = fs::remove_file(&self.caminho);
        }
    }
}

/// Baixa o agente oficial do Google para `pasta`, confere tamanho e SHA-512 e só então grava `agy-1.6.2.exe`.
pub fn install(
    pasta: &Path,
    progresso: impl FnMut(&str),
    c: &Cancelamento,
) -> Result<PathBuf, ErroDownload> {
    if c.cancelado() {
        return Err(ErroDownload::Cancelado);
    }
    if let Some(existente) = find_existing_exe(&caminhos_padrao(pasta), c) {
        return Ok(existente);
    }
    instalar_interno(
        pasta,
        Destino::https(HOST),
        CAMINHO_URL,
        SIZE,
        DIGEST,
        PRAZO_ETAPA,
        progresso,
        c,
        None,
    )
}

#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn instalar_de_origem(
    pasta: &Path,
    destino_http: Destino,
    caminho_url: &str,
    tamanho_esperado: u64,
    resumo_esperado: &str,
    prazo_etapa: Duration,
    progresso: impl FnMut(&str),
    c: &Cancelamento,
) -> Result<PathBuf, ErroDownload> {
    instalar_interno(
        pasta,
        destino_http,
        caminho_url,
        tamanho_esperado,
        resumo_esperado,
        prazo_etapa,
        progresso,
        c,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn instalar_interno(
    pasta: &Path,
    destino_http: Destino,
    caminho_url: &str,
    tamanho_esperado: u64,
    resumo_esperado: &str,
    prazo_etapa: Duration,
    mut progresso: impl FnMut(&str),
    c: &Cancelamento,
    gancho_antes_troca: Option<&mut dyn FnMut(&Path)>,
) -> Result<PathBuf, ErroDownload> {
    if c.cancelado() {
        return Err(ErroDownload::Cancelado);
    }
    if !destino_http.seguro && destino_http.host != "127.0.0.1" {
        return Err(ErroDownload::SemInternet(
            "Apenas conexões HTTPS são permitidas para o download.".into(),
        ));
    }

    fs::create_dir_all(pasta).map_err(mapear_erro_io)?;
    let mut temp = TempGuard::criar(pasta)?;
    let conn = Conexao::nova(destino_http).map_err(mapear_erro_rede)?;

    let mut baixados = 0u64;
    let total_mb = (tamanho_esperado as f64 / 1e6).round() as u64;
    let mut ultimo_aviso: Option<Instant> = None;

    let status_res = match conn.get_em_pedacos(
        caminho_url,
        prazo_etapa,
        c,
        |pedaco| -> Result<(), ErroDownload> {
            if c.cancelado() {
                return Err(ErroDownload::Cancelado);
            }
            let novo_total = baixados.saturating_add(pedaco.len() as u64);
            if novo_total > tamanho_esperado {
                return Err(ErroDownload::ConferenciaReprovada(
                    "Tamanho inválido. O download foi recusado.".into(),
                ));
            }
            temp.arquivo_mut()?
                .write_all(pedaco)
                .map_err(mapear_erro_io)?;
            baixados = novo_total;

            let pode_avisar = ultimo_aviso.is_none_or(|t| t.elapsed() >= INTERVALO_PROGRESSO);
            if pode_avisar {
                ultimo_aviso = Some(Instant::now());
                let atual_mb = (baixados as f64 / 1e6).round() as u64;
                let texto = format!("Baixando o agente do Google   ·   {atual_mb} / {total_mb} MB");
                progresso(&texto);
            }
            Ok(())
        },
    ) {
        Ok(r) => r,
        Err(ErroRede::Cancelado) => {
            drop(temp);
            std::thread::spawn(move || drop(conn));
            return Err(ErroDownload::Cancelado);
        }
        Err(e) => return Err(mapear_erro_rede(e)),
    };

    let status = status_res?;
    if c.cancelado() {
        return Err(ErroDownload::Cancelado);
    }
    if (300..400).contains(&status) {
        return Err(ErroDownload::SemInternet(
            "O download foi redirecionado e recusado por segurança.".into(),
        ));
    }
    if status != 200 {
        return Err(ErroDownload::SemInternet(
            "Não foi possível baixar o agente do Google no momento. Tente novamente.".into(),
        ));
    }

    temp.arquivo_mut()?.flush().map_err(mapear_erro_io)?;
    let ok = conferir_arquivo_aberto(temp.arquivo_mut()?, tamanho_esperado, resumo_esperado, c)?;
    if !ok {
        return Err(ErroDownload::ConferenciaReprovada(
            "O arquivo do agente não passou na verificação. Tente novamente.".into(),
        ));
    }

    if let Some(gancho) = gancho_antes_troca {
        gancho(&temp.caminho);
    }

    let destino_final = pasta.join(NOME_EXE);
    temp.renomear_aberto(&destino_final)?;
    Ok(destino_final)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;

    fn pasta_temp(nome: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "noclip_win_baixar_unit_{nome}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn caminhos_padrao_inclui_pasta_e_localappdata() {
        let pasta = Path::new(r"C:\Noclip\runtime");
        let sem_env = caminhos_padrao_com(pasta, None);
        assert_eq!(sem_env, vec![pasta.join(NOME_EXE)]);

        let com_env = caminhos_padrao_com(
            pasta,
            Some(std::ffi::OsStr::new(r"C:\Users\X\AppData\Local")),
        );
        assert_eq!(
            com_env,
            vec![
                pasta.join(NOME_EXE),
                PathBuf::from(r"C:\Users\X\AppData\Local\agy\bin\agy.exe"),
            ]
        );
    }

    #[test]
    fn outro_processo_nao_escreve_entre_conferencia_e_troca() {
        let dir = pasta_temp("toctou");
        let corpo = b"binario-teste-conferido-1234567890".to_vec();
        let resumo = sha512_hex(&corpo).unwrap();
        let corpo_srv = corpo.clone();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let porta = listener.local_addr().unwrap().port();
        let th = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut l = String::new();
                    if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" || l == "\n" {
                        break;
                    }
                }
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    corpo_srv.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&corpo_srv);
                let _ = stream.flush();
            }
        });

        let c = Cancelamento::novo();
        let mut bloqueou_escrita = false;
        let mut gancho = |tmp: &Path| {
            // Tenta abrir para escrita a partir de outro processo (cmd /c echo x >> tmp) e também
            // diretamente no processo atual: ambos devem falhar com violação de compartilhamento.
            let direta = OpenOptions::new().write(true).open(tmp);
            assert!(
                direta.is_err(),
                "não deveria permitir abrir o temporário para escrita antes da troca"
            );
            let status = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "try {{ [IO.File]::OpenWrite('{}').Close(); exit 0 }} catch {{ exit 42 }}",
                        tmp.display()
                    ),
                ])
                .status()
                .unwrap();
            assert_eq!(
                status.code(),
                Some(42),
                "outro processo conseguiu abrir o temporário para escrita"
            );
            bloqueou_escrita = true;
        };

        let destino = instalar_interno(
            &dir,
            Destino {
                host: "127.0.0.1".into(),
                porta,
                seguro: false,
            },
            "/agy.exe",
            corpo.len() as u64,
            &resumo,
            Duration::from_secs(5),
            |_| {},
            &c,
            Some(&mut gancho),
        )
        .unwrap();
        th.join().unwrap();

        assert!(bloqueou_escrita);
        assert_eq!(destino, dir.join(NOME_EXE));
        assert_eq!(fs::read(&destino).unwrap(), corpo);
        let _ = fs::remove_dir_all(&dir);
    }
}
