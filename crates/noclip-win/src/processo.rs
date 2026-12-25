//! Base comum dos processos filhos das IAs (uma linha JSON por mensagem).
//!
//! Cada filho nasce já dentro de um Job Object com `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
//! (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), herdando apenas os três identificadores dele
//! (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`) e com `CREATE_NO_WINDOW`.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::cancelamento::{Acordar, Cancelamento};
use noclip_core::contrato::DiagError;
use serde_json::Value;
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, INVALID_HANDLE_VALUE,
    SetHandleInformation, WAIT_TIMEOUT,
};
use windows::Win32::Security::SECURITY_ATTRIBUTES;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, WriteFile,
};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

/// Limite máximo de uma linha JSON recebida do filho (64 MB).
pub const LIMITE_LINHA_BYTES: usize = 64 * 1024 * 1024;

/// Limite máximo da saída capturada por `rodar` (1 MB).
pub const LIMITE_SAIDA_RODAR: usize = 1024 * 1024;

/// Limite de unidades UTF-16 da linha de comando do Windows (`CreateProcessW`).
pub const LIMITE_CMD_UTF16: usize = 32_767;

/// Capacidade da fila curta de escrita para não travar quem chama nem crescer sem limite.
const CAPACIDADE_FILA_ESCRITA: usize = 16;

/// Variáveis de ambiente removidas antes de iniciar o filho (igual a `_STRIP_ENV_KEYS`).
pub const STRIP_ENV_KEYS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "NOCLIP_OPENAI_API_KEY",
    "OPENAI_API_KEY",
    "NOCLIP_OPENROUTER_API_KEY",
    "OPENROUTER_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENAI_USE_VERTEXAI",
    "GOOGLE_APPLICATION_CREDENTIALS",
];

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn falha(mensagem: &str) -> DiagError {
    DiagError::new("NOCLIP-E10", "processo", mensagem)
}

/// Resultado de `Processo::receber`.
#[derive(Clone, PartialEq)]
pub enum Recebido {
    Mensagem(Value),
    Fim,
    Prazo,
    Cancelado,
}

/// Sem o conteúdo: a resposta da IA fala do que está na tela.
impl std::fmt::Debug for Recebido {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Mensagem(_) => "Mensagem",
            Self::Fim => "Fim",
            Self::Prazo => "Prazo",
            Self::Cancelado => "Cancelado",
        })
    }
}

/// Sem o texto: a saída pode trazer dados da conta da pessoa.
impl std::fmt::Debug for SaidaProcesso {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SaidaProcesso(código {}, {} bytes)",
            self.codigo,
            self.saida.len()
        )
    }
}

/// Resultado de `rodar`.
#[derive(Clone, PartialEq, Eq)]
pub struct SaidaProcesso {
    pub codigo: u32,
    pub saida: String,
}

/// Handle Win32 com fechamento automático.
struct HandleProprio(HANDLE);

// SAFETY: `HANDLE` de processo, job ou pipe do Windows pode ser enviado entre threads.
unsafe impl Send for HandleProprio {}
// SAFETY: operações Win32 sobre `HANDLE` são seguras para acesso concorrente pelo kernel.
unsafe impl Sync for HandleProprio {}

impl HandleProprio {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for HandleProprio {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            // SAFETY: `self.0` é um handle válido sob posse exclusiva deste wrapper.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct JobObjeto {
    handle: HandleProprio,
    terminado: AtomicBool,
}

impl JobObjeto {
    fn criar() -> Result<Arc<Self>, DiagError> {
        // SAFETY: cria um Job Object anônimo sem atributos especiais de segurança.
        let h = unsafe { CreateJobObjectW(None, PCWSTR::null()) }
            .map_err(|_| falha("Não foi possível criar Job Object."))?;
        let job = HandleProprio(h);

        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `job` é válido e `info` tem o tamanho exato exigido por `JobObjectExtendedLimitInformation`.
        unsafe {
            SetInformationJobObject(
                job.raw(),
                JobObjectExtendedLimitInformation,
                ptr::from_ref(&info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(|_| falha("Não foi possível configurar JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE."))?;

        Ok(Arc::new(Self {
            handle: job,
            terminado: AtomicBool::new(false),
        }))
    }

    fn raw(&self) -> HANDLE {
        self.handle.raw()
    }

    fn terminar(&self) {
        if !self.terminado.swap(true, Ordering::AcqRel) {
            // SAFETY: `self.handle` permanece vivo enquanto `Arc<JobObjeto>` existir.
            let _ = unsafe { TerminateJobObject(self.handle.raw(), 1) };
        }
    }
}

struct ListaAtributos {
    _buf: Vec<u64>,
    ptr: LPPROC_THREAD_ATTRIBUTE_LIST,
}

impl ListaAtributos {
    fn criar(quantidade: u32) -> Result<Self, DiagError> {
        let mut tamanho = 0usize;
        // SAFETY: primeira chamada consulta apenas o tamanho necessário em bytes.
        let _ =
            unsafe { InitializeProcThreadAttributeList(None, quantidade, Some(0), &mut tamanho) };
        if tamanho == 0 {
            return Err(falha(
                "Não foi possível consultar a lista de atributos do processo.",
            ));
        }
        let mut buf = vec![0u64; tamanho.div_ceil(size_of::<u64>())];
        let ptr = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr().cast());
        // SAFETY: `buf` está alinhado em 8 bytes e tem ao menos `tamanho` bytes.
        unsafe { InitializeProcThreadAttributeList(Some(ptr), quantidade, Some(0), &mut tamanho) }
            .map_err(|_| falha("Não foi possível inicializar a lista de atributos do processo."))?;
        Ok(Self { _buf: buf, ptr })
    }
}

impl Drop for ListaAtributos {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` foi inicializado com sucesso por `InitializeProcThreadAttributeList`.
        unsafe { DeleteProcThreadAttributeList(self.ptr) };
    }
}

/// Valida que `exe` é um caminho completo de um arquivo `.exe` (recusando `.cmd`, `.bat`, `.ps1`).
pub fn validar_executavel(exe: &Path) -> Result<(), DiagError> {
    if !exe.is_absolute() {
        return Err(falha("O executável precisa ser um caminho completo."));
    }
    let ext = exe
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("cmd" | "bat" | "ps1") => {
            return Err(falha(
                "Scripts (.cmd, .bat, .ps1) não são permitidos; informe um arquivo .exe.",
            ));
        }
        Some("exe") => {}
        _ => {
            return Err(falha("O programa filho precisa ter extensão .exe."));
        }
    }
    if !exe.is_file() {
        return Err(falha("Executável não encontrado."));
    }
    Ok(())
}

/// Formata um argumento segundo as regras de `CommandLineToArgvW` (MSVCRT).
fn acrescentar_arg(out: &mut String, arg: &str) {
    let precisa_aspas = arg.is_empty()
        || arg
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '"' | '\n' | '\r'));
    if !precisa_aspas {
        out.push_str(arg);
        return;
    }
    out.push('"');
    let mut barras = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => barras += 1,
            '"' => {
                for _ in 0..(barras * 2 + 1) {
                    out.push('\\');
                }
                out.push('"');
                barras = 0;
            }
            _ => {
                for _ in 0..barras {
                    out.push('\\');
                }
                out.push(ch);
                barras = 0;
            }
        }
    }
    for _ in 0..(barras * 2) {
        out.push('\\');
    }
    out.push('"');
}

/// Monta a linha de comando UTF-16 (com NUL) segundo `CommandLineToArgvW`, rejeitando acima de 32.767 unidades.
pub fn montar_linha_de_comando<S: AsRef<str>>(
    exe: &Path,
    args: &[S],
) -> Result<Vec<u16>, DiagError> {
    let exe_str = exe
        .to_str()
        .ok_or_else(|| falha("Caminho do executável contém texto inválido."))?;
    if exe_str.contains('"') {
        return Err(falha("Caminho do executável não pode conter aspas."));
    }

    let mut cmd = String::with_capacity(exe_str.len() + 2);
    cmd.push('"');
    cmd.push_str(exe_str);
    cmd.push('"');
    for arg in args {
        cmd.push(' ');
        acrescentar_arg(&mut cmd, arg.as_ref());
    }

    let mut utf16: Vec<u16> = cmd.encode_utf16().collect();
    utf16.push(0);
    if utf16.len() > LIMITE_CMD_UTF16 {
        return Err(falha(
            "Linha de comando excede o limite de 32.767 unidades do Windows.",
        ));
    }
    Ok(utf16)
}

fn deve_remover_env(nome: &OsStr) -> bool {
    nome.to_str()
        .is_some_and(|s| STRIP_ENV_KEYS.iter().any(|&k| s.eq_ignore_ascii_case(k)))
}

fn construir_ambiente() -> Vec<u16> {
    let mut pares: Vec<(Vec<u16>, Vec<u16>)> = std::env::vars_os()
        .filter(|(k, _)| !deve_remover_env(k))
        .map(|(k, v)| (k.encode_wide().collect(), v.encode_wide().collect()))
        .collect();
    pares.sort_by(|a, b| a.0.cmp(&b.0));

    let mut bloco = Vec::new();
    for (k, v) in pares {
        bloco.extend_from_slice(&k);
        bloco.push(u16::from(b'='));
        bloco.extend_from_slice(&v);
        bloco.push(0);
    }
    if bloco.is_empty() {
        bloco.push(0);
    }
    bloco.push(0);
    bloco
}

fn para_wide_nul(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn abrir_nul(leitura: bool) -> Result<HandleProprio, DiagError> {
    let nome: Vec<u16> = "NUL".encode_utf16().chain(std::iter::once(0)).collect();
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let acesso = if leitura {
        FILE_GENERIC_READ.0
    } else {
        FILE_GENERIC_WRITE.0
    };
    // SAFETY: `nome` é UTF-16 terminado em NUL e `sa` é válido durante a chamada.
    let h = unsafe {
        CreateFileW(
            PCWSTR(nome.as_ptr()),
            acesso,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            Some(&sa),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .map_err(|_| falha("Não foi possível abrir NUL."))?;
    Ok(HandleProprio(h))
}

fn criar_pipe(herdar_leitura: bool) -> Result<(HandleProprio, HandleProprio), DiagError> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: ptr::null_mut(),
        bInheritHandle: true.into(),
    };
    let mut read_h = INVALID_HANDLE_VALUE;
    let mut write_h = INVALID_HANDLE_VALUE;
    // SAFETY: cria pipe anônimo com ambos os extremos herdáveis, removendo herança do lado do pai em seguida.
    unsafe { CreatePipe(&mut read_h, &mut write_h, Some(&sa), 0) }
        .map_err(|_| falha("Não foi possível criar cano de comunicação."))?;
    let read_p = HandleProprio(read_h);
    let write_p = HandleProprio(write_h);
    let lado_pai = if herdar_leitura {
        write_p.raw()
    } else {
        read_p.raw()
    };
    // SAFETY: desliga `HANDLE_FLAG_INHERIT` no extremo mantido pelo processo pai.
    unsafe { SetHandleInformation(lado_pai, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) }
        .map_err(|_| falha("Não foi possível restringir a herança do cano."))?;
    Ok((read_p, write_p))
}

struct ProcessoCriado {
    processo: HandleProprio,
    job: Arc<JobObjeto>,
    stdin_write: Option<HandleProprio>,
    stdout_read: HandleProprio,
    pid: u32,
}

fn criar_processo_interno<S: AsRef<str>>(
    exe: &Path,
    args: &[S],
    pasta: &Path,
    com_stdin: bool,
) -> Result<ProcessoCriado, DiagError> {
    validar_executavel(exe)?;
    if !pasta.is_dir() {
        return Err(falha("Pasta de trabalho do processo não existe."));
    }

    let mut cmd_w = montar_linha_de_comando(exe, args)?;
    let exe_w = para_wide_nul(exe);
    let pasta_w = para_wide_nul(pasta);
    let env_w = construir_ambiente();

    let job = JobObjeto::criar()?;

    let (stdin_read, stdin_write) = if com_stdin {
        let (r, w) = criar_pipe(true)?;
        (r, Some(w))
    } else {
        (abrir_nul(true)?, None)
    };
    let (stdout_read, stdout_write) = criar_pipe(false)?;
    let stderr_nul = abrir_nul(false)?;

    let lista = ListaAtributos::criar(2)?;
    let mut handles_herdados = [stdin_read.raw(), stdout_write.raw(), stderr_nul.raw()];
    let mut job_list = [job.raw()];

    // SAFETY: `handles_herdados` e `job_list` permanecem vivos na pilha até depois de `CreateProcessW`
    // e de `DeleteProcThreadAttributeList` (`lista` é descartada antes deles).
    unsafe {
        UpdateProcThreadAttribute(
            lista.ptr,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            Some(handles_herdados.as_mut_ptr().cast()),
            size_of_val(&handles_herdados),
            None,
            None,
        )
        .map_err(|_| falha("Não foi possível restringir os identificadores herdados."))?;

        UpdateProcThreadAttribute(
            lista.ptr,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            Some(job_list.as_mut_ptr().cast()),
            size_of_val(&job_list),
            None,
            None,
        )
        .map_err(|_| falha("Não foi possível vincular o processo filho ao Job Object."))?;
    }

    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = stdin_read.raw();
    si.StartupInfo.hStdOutput = stdout_write.raw();
    si.StartupInfo.hStdError = stderr_nul.raw();
    si.lpAttributeList = lista.ptr;

    let mut pi = PROCESS_INFORMATION::default();
    // SAFETY: todos os buffers UTF-16, `si` e a lista de atributos permanecem válidos durante a chamada.
    unsafe {
        CreateProcessW(
            PCWSTR(exe_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(env_w.as_ptr().cast()),
            PCWSTR(pasta_w.as_ptr()),
            &si.StartupInfo,
            &mut pi,
        )
    }
    .map_err(|_| falha("Não foi possível iniciar o processo filho."))?;

    // Fecha o handle da thread principal do filho imediatamente; só precisamos de `hProcess`.
    if !pi.hThread.is_invalid() && !pi.hThread.0.is_null() {
        // SAFETY: `pi.hThread` foi devolvido por `CreateProcessW`.
        let _ = unsafe { CloseHandle(pi.hThread) };
    }
    // `lista` é descartada antes de `handles_herdados` e `job_list`, e os extremos do filho são fechados.
    drop(lista);
    drop(stdin_read);
    drop(stdout_write);
    drop(stderr_nul);

    Ok(ProcessoCriado {
        processo: HandleProprio(pi.hProcess),
        job,
        stdin_write,
        stdout_read,
        pid: pi.dwProcessId,
    })
}

// ---------------------------------------------------------------------------
// Estado compartilhado de leitura e escrita do `Processo`
// ---------------------------------------------------------------------------

struct EstadoLeitura {
    fila: VecDeque<Value>,
    eof: bool,
    encerrado: bool,
    erro: Option<DiagError>,
}

struct CanalLeitura {
    estado: Mutex<EstadoLeitura>,
    cv: Condvar,
}

impl Acordar for CanalLeitura {
    fn acordar(&self) {
        let _g = travar(&self.estado);
        self.cv.notify_all();
    }
}

struct EstadoEscrita {
    fila: VecDeque<Vec<u8>>,
    fechado: bool,
    erro: bool,
}

struct CanalEscrita {
    estado: Mutex<EstadoEscrita>,
    cv: Condvar,
}

/// Processo filho interativo (uma linha JSON por mensagem).
pub struct Processo {
    pid: u32,
    processo: HandleProprio,
    job: Arc<JobObjeto>,
    leitura: Arc<CanalLeitura>,
    escrita: Arc<CanalEscrita>,
    th_leitura: Mutex<Option<JoinHandle<()>>>,
    th_escrita: Mutex<Option<JoinHandle<()>>>,
}

impl Processo {
    /// Inicia um processo filho `.exe` dentro de um Job Object com `KILL_ON_JOB_CLOSE`.
    pub fn iniciar<S: AsRef<str>>(exe: &Path, args: &[S], pasta: &Path) -> Result<Self, DiagError> {
        let criado = criar_processo_interno(exe, args, pasta, true)?;
        let Some(stdin_write) = criado.stdin_write else {
            return Err(falha("Cano de entrada indisponível."));
        };

        let leitura = Arc::new(CanalLeitura {
            estado: Mutex::new(EstadoLeitura {
                fila: VecDeque::new(),
                eof: false,
                encerrado: false,
                erro: None,
            }),
            cv: Condvar::new(),
        });
        let escrita = Arc::new(CanalEscrita {
            estado: Mutex::new(EstadoEscrita {
                fila: VecDeque::with_capacity(CAPACIDADE_FILA_ESCRITA),
                fechado: false,
                erro: false,
            }),
            cv: Condvar::new(),
        });

        let l_clone = Arc::clone(&leitura);
        let j_clone = Arc::clone(&criado.job);
        let stdout_read = criado.stdout_read;
        let th_leitura = thread::Builder::new()
            .name("NoclipProcLeitor".to_owned())
            .spawn(move || loop_leitura(stdout_read, l_clone, j_clone))
            .map_err(|_| {
                criado.job.terminar();
                falha("Não foi possível iniciar a thread de leitura.")
            })?;

        let e_clone = Arc::clone(&escrita);
        let th_escrita = thread::Builder::new()
            .name("NoclipProcEscritor".to_owned())
            .spawn(move || loop_escrita(stdin_write, e_clone))
            .map_err(|_| {
                criado.job.terminar();
                falha("Não foi possível iniciar a thread de escrita.")
            })?;

        Ok(Self {
            pid: criado.pid,
            processo: criado.processo,
            job: criado.job,
            leitura,
            escrita,
            th_leitura: Mutex::new(Some(th_leitura)),
            th_escrita: Mutex::new(Some(th_escrita)),
        })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn vivo(&self) -> bool {
        // SAFETY: `self.processo` é um handle de processo válido.
        unsafe { WaitForSingleObject(self.processo.raw(), 0) == WAIT_TIMEOUT }
    }

    /// Retorna o erro de leitura (por exemplo, linha acima de 64 MB), se houve.
    pub fn erro_leitura(&self) -> Option<DiagError> {
        travar(&self.leitura.estado).erro.clone()
    }

    /// Enfileira uma mensagem JSON terminada em `\n` para envio assíncrono.
    /// Falha imediatamente se a fila estiver cheia ou o processo já tiver encerrado.
    pub fn enviar(&self, valor: &Value) -> Result<(), DiagError> {
        if !self.vivo() {
            return Err(falha("O processo filho já foi encerrado."));
        }
        let mut linha = serde_json::to_vec(valor)
            .map_err(|_| falha("Não foi possível serializar a mensagem."))?;
        linha.push(b'\n');

        let mut g = travar(&self.escrita.estado);
        if g.fechado || g.erro {
            return Err(falha("A entrada do processo filho já foi fechada."));
        }
        if g.fila.len() >= CAPACIDADE_FILA_ESCRITA {
            return Err(falha(
                "Fila de envio cheia: o processo filho não está lendo.",
            ));
        }
        g.fila.push_back(linha);
        self.escrita.cv.notify_one();
        Ok(())
    }

    /// Fecha a entrada do filho sem matá-lo, sinalizando EOF no stdin dele.
    pub fn fechar_entrada(&self) {
        let mut g = travar(&self.escrita.estado);
        g.fechado = true;
        self.escrita.cv.notify_all();
    }

    /// Espera a próxima mensagem JSON até `prazo` ou `cancelar`, acordando imediatamente.
    /// Mensagens já recebidas são sempre entregues antes de `Fim`.
    pub fn receber(&self, prazo: Duration, cancelar: &Cancelamento) -> Recebido {
        cancelar.registrar(&self.leitura);
        let inicio = Instant::now();
        let mut g = travar(&self.leitura.estado);
        loop {
            if cancelar.cancelado() {
                return Recebido::Cancelado;
            }
            if let Some(msg) = g.fila.pop_front() {
                return Recebido::Mensagem(msg);
            }
            if g.eof || g.encerrado {
                return Recebido::Fim;
            }
            let restante = prazo.saturating_sub(inicio.elapsed());
            if restante.is_zero() {
                return Recebido::Prazo;
            }
            (g, _) = self
                .leitura
                .cv
                .wait_timeout(g, restante)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Fecha a entrada, encerra o Job Object (filho e netos) e acorda quem espera em `receber`.
    pub fn encerrar(&self) {
        {
            let mut g = travar(&self.escrita.estado);
            g.fechado = true;
            g.fila.clear();
            self.escrita.cv.notify_all();
        }
        {
            let mut g = travar(&self.leitura.estado);
            g.encerrado = true;
            self.leitura.cv.notify_all();
        }
        self.job.terminar();
        // SAFETY: espera curta pelo encerramento do processo já terminado pelo Job Object.
        let _ = unsafe { WaitForSingleObject(self.processo.raw(), 500) };
    }
}

impl Drop for Processo {
    fn drop(&mut self) {
        self.encerrar();
        if let Some(h) = travar(&self.th_escrita).take() {
            let _ = h.join();
        }
        if let Some(h) = travar(&self.th_leitura).take() {
            let _ = h.join();
        }
    }
}

fn processar_linha(linha: &[u8], leitura: &CanalLeitura) {
    let texto = String::from_utf8_lossy(linha);
    let limpa = texto.trim();
    if limpa.is_empty() {
        return;
    }
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(limpa) {
        let mut g = travar(&leitura.estado);
        g.fila.push_back(Value::Object(obj));
        leitura.cv.notify_all();
    }
}

fn loop_leitura(stdout: HandleProprio, leitura: Arc<CanalLeitura>, job: Arc<JobObjeto>) {
    let mut chunk = vec![0u8; 64 * 1024];
    let mut linha = Vec::new();
    let mut estourou = false;

    loop {
        let mut lidos = 0u32;
        // SAFETY: `stdout` é um pipe válido e `chunk` permanece alocado durante `ReadFile`.
        let ok = unsafe { ReadFile(stdout.raw(), Some(&mut chunk), Some(&mut lidos), None) };
        if ok.is_err() || lidos == 0 {
            break;
        }
        let mut resto = &chunk[..lidos as usize];
        while let Some(pos) = resto.iter().position(|&b| b == b'\n') {
            let pedaco = &resto[..pos];
            if linha.len() + pedaco.len() > LIMITE_LINHA_BYTES {
                estourou = true;
                break;
            }
            linha.extend_from_slice(pedaco);
            processar_linha(&linha, &leitura);
            linha.clear();
            if linha.capacity() > 1024 * 1024 {
                linha.shrink_to(64 * 1024);
            }
            resto = &resto[pos + 1..];
        }
        if estourou {
            break;
        }
        if !resto.is_empty() {
            if linha.len() + resto.len() > LIMITE_LINHA_BYTES {
                estourou = true;
                break;
            }
            linha.extend_from_slice(resto);
        }
    }

    if estourou {
        {
            let mut g = travar(&leitura.estado);
            g.erro = Some(falha("Linha recebida do processo filho excedeu 64 MB."));
            g.eof = true;
            leitura.cv.notify_all();
        }
        job.terminar();
        return;
    }

    if !linha.is_empty() {
        processar_linha(&linha, &leitura);
    }
    let mut g = travar(&leitura.estado);
    g.eof = true;
    leitura.cv.notify_all();
}

fn loop_escrita(stdin: HandleProprio, escrita: Arc<CanalEscrita>) {
    loop {
        let proximo = {
            let mut g = travar(&escrita.estado);
            while g.fila.is_empty() && !g.fechado {
                g = escrita.cv.wait(g).unwrap_or_else(PoisonError::into_inner);
            }
            g.fila.pop_front()
        };

        let Some(dados) = proximo else {
            break;
        };

        let mut escrito = 0usize;
        while escrito < dados.len() {
            let mut n = 0u32;
            // SAFETY: `stdin` é válido e `&dados[escrito..]` é legível durante `WriteFile`.
            let res =
                unsafe { WriteFile(stdin.raw(), Some(&dados[escrito..]), Some(&mut n), None) };
            if res.is_err() || n == 0 {
                let mut g = travar(&escrita.estado);
                g.erro = true;
                g.fechado = true;
                return;
            }
            escrito += n as usize;
        }
    }
}

// ---------------------------------------------------------------------------
// `rodar`: execução única com saída limitada a 1 MB e corte por prazo/cancelamento
// ---------------------------------------------------------------------------

struct EstadoEsperaRodar {
    pronto: bool,
    codigo: u32,
    saida: Vec<u8>,
}

struct SinalRodar {
    estado: Mutex<EstadoEsperaRodar>,
    cv: Condvar,
}

impl Acordar for SinalRodar {
    fn acordar(&self) {
        let _g = travar(&self.estado);
        self.cv.notify_all();
    }
}

/// Roda um executável `.exe` até o fim, capturando até 1 MB de stdout.
/// Se o prazo estourar ou `cancelar` for acionado, mata toda a árvore do processo.
pub fn rodar<S: AsRef<str>>(
    exe: &Path,
    args: &[S],
    pasta: &Path,
    prazo: Duration,
    cancelar: &Cancelamento,
) -> Result<SaidaProcesso, DiagError> {
    if cancelar.cancelado() {
        return Err(DiagError::new(
            "NOCLIP-E01",
            "cancel",
            "Execução cancelada.",
        ));
    }

    let criado = criar_processo_interno(exe, args, pasta, false)?;
    let sinal = Arc::new(SinalRodar {
        estado: Mutex::new(EstadoEsperaRodar {
            pronto: false,
            codigo: 0,
            saida: Vec::new(),
        }),
        cv: Condvar::new(),
    });
    cancelar.registrar(&sinal);

    let sinal_th = Arc::clone(&sinal);
    let proc_handle = criado.processo;
    let stdout_read = criado.stdout_read;
    let th = thread::Builder::new()
        .name("NoclipProcRodar".to_owned())
        .spawn(move || {
            let mut saida = Vec::new();
            let mut chunk = vec![0u8; 16 * 1024];
            loop {
                let mut lidos = 0u32;
                // SAFETY: `stdout_read` é válido e `chunk` permanece alocado durante `ReadFile`.
                let ok = unsafe {
                    ReadFile(stdout_read.raw(), Some(&mut chunk), Some(&mut lidos), None)
                };
                if ok.is_err() || lidos == 0 {
                    break;
                }
                let falta = LIMITE_SAIDA_RODAR.saturating_sub(saida.len());
                if falta > 0 {
                    let pegar = falta.min(lidos as usize);
                    saida.extend_from_slice(&chunk[..pegar]);
                }
            }
            drop(stdout_read);
            // SAFETY: espera o processo filho terminar após o fechamento do stdout.
            let _ = unsafe { WaitForSingleObject(proc_handle.raw(), INFINITE) };
            let mut codigo = 0u32;
            // SAFETY: `proc_handle` é válido e já terminou.
            let _ = unsafe { GetExitCodeProcess(proc_handle.raw(), &mut codigo) };

            let mut g = travar(&sinal_th.estado);
            g.codigo = codigo;
            g.saida = saida;
            g.pronto = true;
            sinal_th.cv.notify_all();
        })
        .map_err(|_| {
            criado.job.terminar();
            falha("Não foi possível iniciar a thread de espera.")
        })?;

    let inicio = Instant::now();
    let resultado = {
        let mut g = travar(&sinal.estado);
        loop {
            if g.pronto {
                let saida = String::from_utf8_lossy(&g.saida).into_owned();
                break Ok(SaidaProcesso {
                    codigo: g.codigo,
                    saida,
                });
            }
            if cancelar.cancelado() {
                break Err(DiagError::new(
                    "NOCLIP-E01",
                    "cancel",
                    "Execução cancelada.",
                ));
            }
            let restante = prazo.saturating_sub(inicio.elapsed());
            if restante.is_zero() {
                break Err(DiagError::new(
                    "NOCLIP-E06",
                    "timeout",
                    "Tempo esgotado aguardando o processo filho.",
                ));
            }
            (g, _) = sinal
                .cv
                .wait_timeout(g, restante)
                .unwrap_or_else(PoisonError::into_inner);
        }
    };

    if resultado.is_err() {
        criado.job.terminar();
    }
    let _ = th.join();
    resultado
}
