//! Cliente HTTP/HTTPS síncrono via WinHTTP com proxy automático do Windows.

use std::ffi::c_void;
use std::fmt;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::cancelamento::{Acordar, Cancelamento};
use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, GetLastError};
use windows::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_CONNECTION_ERROR, ERROR_WINHTTP_INVALID_SERVER_RESPONSE,
    ERROR_WINHTTP_OPERATION_CANCELLED, ERROR_WINHTTP_TIMEOUT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_ADDREQ_FLAG_REPLACE, WINHTTP_DECOMPRESSION_FLAG_GZIP,
    WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES, WINHTTP_DISABLE_REDIRECTS,
    WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS, WINHTTP_OPTION_DECOMPRESSION,
    WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
    WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use crate::chave::zerar_bytes;

/// Limite máximo do corpo da resposta (65.536 bytes, igual ao Python).
pub const LIMITE_CORPO: usize = 65_536;

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Destino de uma conexão WinHTTP. `seguro: false` só é aceito para `127.0.0.1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destino {
    pub host: String,
    pub porta: u16,
    pub seguro: bool,
}

impl Destino {
    pub fn https(host: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            porta: 443,
            seguro: true,
        }
    }
}

/// Resposta HTTP com corpo limitado a `LIMITE_CORPO`.
/// `Debug` nunca imprime o conteúdo do corpo.
#[derive(Clone, PartialEq, Eq)]
pub struct Resposta {
    pub status: u16,
    pub corpo: Vec<u8>,
}

impl fmt::Debug for Resposta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Resposta {{ status: {}, bytes: {} }}",
            self.status,
            self.corpo.len()
        )
    }
}

/// Erros de rede sem expor chave, pedido ou resposta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErroRede {
    Prazo,
    Cancelado,
    ConexaoCaiu,
    Outro(u32),
}

struct HandleHttp(*mut c_void);

// SAFETY: handles WinHTTP (`HINTERNET`) podem ser movidos entre threads; o uso da `Conexao` é sincronizado.
unsafe impl Send for HandleHttp {}
// SAFETY: handles WinHTTP de sessão e conexão são seguros para compartilhamento imutável.
unsafe impl Sync for HandleHttp {}

impl HandleHttp {
    fn raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for HandleHttp {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` é um handle WinHTTP válido sob posse exclusiva.
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

struct EstadoVigia {
    handle: Option<usize>,
    concluido: bool,
    motivo: Option<ErroRede>,
}

struct VigiaPedido {
    estado: Mutex<EstadoVigia>,
    cv: Condvar,
    cancelar: Cancelamento,
}

impl VigiaPedido {
    fn novo(handle: *mut c_void, cancelar: &Cancelamento) -> Arc<Self> {
        let vigia = Arc::new(Self {
            estado: Mutex::new(EstadoVigia {
                handle: Some(handle as usize),
                concluido: false,
                motivo: None,
            }),
            cv: Condvar::new(),
            cancelar: cancelar.clone(),
        });
        cancelar.registrar(&vigia);
        vigia
    }

    /// Fecha o pedido de outra thread quando a pessoa cancela ou o prazo total vence, para soltar
    /// chamadas presas em poucos ms. Sem `deadline`, só o cancelamento.
    fn vigiar(self: &Arc<Self>, deadline: Option<Instant>) -> Option<thread::JoinHandle<()>> {
        let vigia = Arc::clone(self);
        thread::Builder::new()
            .name("NoclipHttpVigia".to_owned())
            .spawn(move || {
                let mut g = travar(&vigia.estado);
                loop {
                    if g.concluido {
                        return;
                    }
                    if vigia.cancelar.cancelado() {
                        g.motivo = Some(ErroRede::Cancelado);
                        break;
                    }
                    g = match deadline.map(|d| d.saturating_duration_since(Instant::now())) {
                        Some(Duration::ZERO) => {
                            g.motivo = Some(ErroRede::Prazo);
                            break;
                        }
                        Some(restante) => {
                            vigia
                                .cv
                                .wait_timeout(g, restante)
                                .unwrap_or_else(PoisonError::into_inner)
                                .0
                        }
                        None => vigia.cv.wait(g).unwrap_or_else(PoisonError::into_inner),
                    };
                }
                drop(g);
                vigia.fechar_handle_se_aberto();
            })
            .ok()
    }

    /// Erro se o prazo ou o cancelamento já fechou o pedido.
    fn conferir(&self) -> Result<(), ErroRede> {
        travar(&self.estado).motivo.map_or(Ok(()), Err)
    }

    fn fechar_handle_se_aberto(&self) {
        let h = travar(&self.estado).handle.take();
        if let Some(addr) = h {
            // SAFETY: `addr` é um handle WinHTTP válido retirado atomicamente (fechado uma única vez).
            let _ = unsafe { WinHttpCloseHandle(addr as *mut c_void) };
        }
    }

    fn encerrar(&self) {
        let h = {
            let mut g = travar(&self.estado);
            g.concluido = true;
            self.cv.notify_all();
            g.handle.take()
        };
        if let Some(addr) = h {
            // SAFETY: `addr` é um handle WinHTTP válido retirado atomicamente.
            let _ = unsafe { WinHttpCloseHandle(addr as *mut c_void) };
        }
    }
}

impl Acordar for VigiaPedido {
    fn acordar(&self) {
        let _g = travar(&self.estado);
        self.cv.notify_all();
    }
}

/// Envia o pedido e espera só o status da resposta.
fn enviar_e_ler_status(
    req_raw: *mut c_void,
    corpo: &[u8],
    vigia: &VigiaPedido,
) -> Result<u16, ErroRede> {
    let len_u32 =
        u32::try_from(corpo.len()).map_err(|_| ErroRede::Outro(ERROR_INVALID_PARAMETER.0))?;
    let opt_ptr = if corpo.is_empty() {
        None
    } else {
        Some(corpo.as_ptr().cast::<c_void>())
    };

    vigia.conferir()?;

    // SAFETY: `req_raw` é válido enquanto não fechado pelo vigia (WinHTTP suporta aborto por `WinHttpCloseHandle`).
    if unsafe { WinHttpSendRequest(req_raw, None, opt_ptr, len_u32, len_u32, 0) }.is_err() {
        return Err(mapear_erro(vigia, ultimo_erro_u32()));
    }

    vigia.conferir()?;

    // SAFETY: aguarda cabeçalhos da resposta do pedido enviado acima.
    if unsafe { WinHttpReceiveResponse(req_raw, ptr::null_mut()) }.is_err() {
        return Err(mapear_erro(vigia, ultimo_erro_u32()));
    }

    let mut status_u32 = 0u32;
    let mut tam = size_of::<u32>() as u32;
    let mut idx = 0u32;
    // SAFETY: consulta o código de status HTTP como inteiro de 32 bits.
    if unsafe {
        WinHttpQueryHeaders(
            req_raw,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(ptr::from_mut(&mut status_u32).cast()),
            &mut tam,
            &mut idx,
        )
    }
    .is_err()
    {
        return Err(mapear_erro(vigia, ultimo_erro_u32()));
    }
    Ok(u16::try_from(status_u32).unwrap_or(0))
}

fn para_wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ultimo_erro_u32() -> u32 {
    // SAFETY: consulta o último código de erro da thread atual.
    unsafe { GetLastError().0 }
}

fn mapear_erro(vigia: &VigiaPedido, cod: u32) -> ErroRede {
    if let Err(corte) = vigia.conferir() {
        return corte;
    }
    match cod {
        ERROR_WINHTTP_TIMEOUT => ErroRede::Prazo,
        ERROR_WINHTTP_OPERATION_CANCELLED => ErroRede::Cancelado,
        ERROR_WINHTTP_CONNECTION_ERROR | ERROR_WINHTTP_INVALID_SERVER_RESPONSE => {
            ErroRede::ConexaoCaiu
        }
        outro => ErroRede::Outro(outro),
    }
}

/// Conexão reutilizável WinHTTP para um único `Destino`.
pub struct Conexao {
    _sessao: HandleHttp,
    conexao: HandleHttp,
    seguro: bool,
}

impl Conexao {
    /// Abre sessão e conexão WinHTTP com proxy automático do Windows.
    pub fn nova(destino: Destino) -> Result<Self, ErroRede> {
        if !destino.seguro && destino.host != "127.0.0.1" {
            return Err(ErroRede::Outro(ERROR_INVALID_PARAMETER.0));
        }

        let agente = para_wide_nul("Noclip");
        // SAFETY: `agente` é UTF-16 terminado em NUL; proxy automático do Windows.
        let h_sessao = unsafe {
            WinHttpOpen(
                PCWSTR(agente.as_ptr()),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            )
        };
        if h_sessao.is_null() {
            return Err(ErroRede::Outro(ultimo_erro_u32()));
        }
        let sessao = HandleHttp(h_sessao);

        // Habilita descompressão gzip automática se o Windows suportar.
        let gzip_flag = WINHTTP_DECOMPRESSION_FLAG_GZIP.to_ne_bytes();
        // SAFETY: `sessao` é válido e `gzip_flag` tem 4 bytes (`u32`).
        let _ = unsafe {
            WinHttpSetOption(
                Some(sessao.raw()),
                WINHTTP_OPTION_DECOMPRESSION,
                Some(&gzip_flag),
            )
        };

        let host_w = para_wide_nul(&destino.host);
        // SAFETY: `sessao` e `host_w` são válidos.
        let h_conn =
            unsafe { WinHttpConnect(sessao.raw(), PCWSTR(host_w.as_ptr()), destino.porta, 0) };
        if h_conn.is_null() {
            return Err(ErroRede::Outro(ultimo_erro_u32()));
        }

        Ok(Self {
            _sessao: sessao,
            conexao: HandleHttp(h_conn),
            seguro: destino.seguro,
        })
    }

    /// Aquece a conexão TCP/TLS enviando `HEAD /` sem cabeçalhos confidenciais nem corpo.
    ///
    /// O WinHTTP síncrono não expõe uma chamada de handshake TLS separada do envio HTTP;
    /// `HEAD /` sem chave nem dados estabelece o socket e o TLS e o deixa no pool reaproveitável.
    pub fn preparar(&self, prazo: Duration, cancelar: &Cancelamento) -> Result<(), ErroRede> {
        let _ = self.executar_pedido("HEAD", "/", &[], &[], prazo, cancelar, false)?;
        Ok(())
    }

    /// Envia um `POST` JSON respeitando prazo TOTAL e cancelamento rápido.
    pub fn post_json(
        &self,
        caminho: &str,
        cabecalhos: &[(&str, &str)],
        corpo: &[u8],
        prazo: Duration,
        cancelar: &Cancelamento,
    ) -> Result<Resposta, ErroRede> {
        self.executar_pedido("POST", caminho, cabecalhos, corpo, prazo, cancelar, true)
    }

    /// Envia um `GET` sem redirecionamentos e sem prazo total (apenas `prazo_etapa` por etapa).
    ///
    /// Quando o status é `200`, entrega cada pedaço do corpo a `ao_pedaco`. Se `ao_pedaco`
    /// devolver `Err(e)`, interrompe a leitura imediatamente e retorna `Ok(Err(e))`.
    /// Em outros status (como `3xx` ou `4xx`), retorna `Ok(Ok(status))` sem ler o corpo.
    pub fn get_em_pedacos<E>(
        &self,
        caminho: &str,
        prazo_etapa: Duration,
        cancelar: &Cancelamento,
        mut ao_pedaco: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Result<u16, E>, ErroRede> {
        if cancelar.cancelado() {
            return Err(ErroRede::Cancelado);
        }

        let req_raw = self.abrir_pedido("GET", caminho, prazo_etapa)?;
        let vigia = VigiaPedido::novo(req_raw, cancelar);
        let th_vigia = vigia.vigiar(None);

        let resultado = (|| -> Result<Result<u16, E>, ErroRede> {
            let status = enviar_e_ler_status(req_raw, &[], &vigia)?;
            if status != 200 {
                return Ok(Ok(status));
            }

            let mut bloco = vec![0u8; 64 * 1024];
            loop {
                vigia.conferir()?;
                let mut lidos = 0u32;
                // SAFETY: `bloco` tem capacidade válida durante `WinHttpReadData`.
                if unsafe {
                    WinHttpReadData(
                        req_raw,
                        bloco.as_mut_ptr().cast(),
                        bloco.len() as u32,
                        &mut lidos,
                    )
                }
                .is_err()
                {
                    return Err(mapear_erro(&vigia, ultimo_erro_u32()));
                }
                if lidos == 0 {
                    break;
                }
                if let Err(e) = ao_pedaco(&bloco[..lidos as usize]) {
                    return Ok(Err(e));
                }
            }
            Ok(Ok(status))
        })();

        vigia.encerrar();
        if let Some(h) = th_vigia {
            let _ = h.join();
        }
        resultado
    }

    /// Abre o pedido sem redirecionamento, cookie nem senha automática, com `prazo` por etapa.
    fn abrir_pedido(
        &self,
        verbo: &str,
        caminho: &str,
        prazo: Duration,
    ) -> Result<*mut c_void, ErroRede> {
        let prazo_ms = prazo.as_millis().clamp(1, i32::MAX as u128) as i32;
        let verbo_w = para_wide_nul(verbo);
        let caminho_w = para_wide_nul(caminho);
        let flags = if self.seguro {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };

        // SAFETY: `self.conexao`, `verbo_w` e `caminho_w` são válidos.
        let req_raw = unsafe {
            WinHttpOpenRequest(
                self.conexao.raw(),
                PCWSTR(verbo_w.as_ptr()),
                PCWSTR(caminho_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                ptr::null(),
                flags,
            )
        };
        if req_raw.is_null() {
            return Err(ErroRede::Outro(ultimo_erro_u32()));
        }

        // Desliga redirecionamentos, cookies e autenticação automática.
        // Verificação de certificado permanece sempre ligada (padrão do WinHTTP).
        let desabilitar =
            (WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION)
                .to_ne_bytes();
        // SAFETY: `req_raw` é válido e `desabilitar` tem 4 bytes (`u32`).
        let ok_opt = unsafe {
            WinHttpSetOption(
                Some(req_raw),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&desabilitar),
            )
        };
        if ok_opt.is_err() {
            let cod = ultimo_erro_u32();
            // SAFETY: fecha o handle antes de retornar erro.
            let _ = unsafe { WinHttpCloseHandle(req_raw) };
            return Err(ErroRede::Outro(cod));
        }

        // SAFETY: configura prazos por etapa como teto inicial; o vigia garante o prazo TOTAL.
        let _ = unsafe { WinHttpSetTimeouts(req_raw, prazo_ms, prazo_ms, prazo_ms, prazo_ms) };
        Ok(req_raw)
    }

    #[allow(clippy::too_many_arguments)]
    fn executar_pedido(
        &self,
        verbo: &str,
        caminho: &str,
        cabecalhos: &[(&str, &str)],
        corpo: &[u8],
        prazo: Duration,
        cancelar: &Cancelamento,
        ler_corpo: bool,
    ) -> Result<Resposta, ErroRede> {
        if cancelar.cancelado() {
            return Err(ErroRede::Cancelado);
        }

        let req_raw = self.abrir_pedido(verbo, caminho, prazo)?;

        if !cabecalhos.is_empty() {
            let mut bloco = String::new();
            for &(k, v) in cabecalhos {
                bloco.push_str(k);
                bloco.push_str(": ");
                bloco.push_str(v);
                bloco.push_str("\r\n");
            }
            let mut wide: Vec<u16> = bloco.encode_utf16().collect();
            // SAFETY: limpa imediatamente a string que pode conter o cabeçalho `Authorization`.
            zerar_bytes(unsafe { bloco.as_bytes_mut() });
            // SAFETY: `req_raw` e `wide` são válidos.
            let res_hdr = unsafe {
                WinHttpAddRequestHeaders(
                    req_raw,
                    &wide,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
            };
            // SAFETY: zera os bytes UTF-16 dos cabeçalhos em memória.
            let wide_bytes = unsafe {
                std::slice::from_raw_parts_mut(wide.as_mut_ptr().cast::<u8>(), wide.len() * 2)
            };
            zerar_bytes(wide_bytes);
            if res_hdr.is_err() {
                let cod = ultimo_erro_u32();
                // SAFETY: fecha o handle antes de retornar erro.
                let _ = unsafe { WinHttpCloseHandle(req_raw) };
                return Err(ErroRede::Outro(cod));
            }
        }

        let vigia = VigiaPedido::novo(req_raw, cancelar);
        let th_vigia = vigia.vigiar(Some(Instant::now() + prazo));

        let resultado = self.executar_etapas(req_raw, corpo, ler_corpo, &vigia);

        vigia.encerrar();
        if let Some(h) = th_vigia {
            let _ = h.join();
        }
        resultado
    }

    fn executar_etapas(
        &self,
        req_raw: *mut c_void,
        corpo: &[u8],
        ler_corpo: bool,
        vigia: &VigiaPedido,
    ) -> Result<Resposta, ErroRede> {
        let status = enviar_e_ler_status(req_raw, corpo, vigia)?;

        let mut saida = Vec::new();
        if ler_corpo {
            let mut bloco = [0u8; 8192];
            while saida.len() < LIMITE_CORPO {
                vigia.conferir()?;
                let pedir = (LIMITE_CORPO - saida.len()).min(bloco.len()) as u32;
                let mut lidos = 0u32;
                // SAFETY: `bloco` tem ao menos `pedir` bytes.
                if unsafe { WinHttpReadData(req_raw, bloco.as_mut_ptr().cast(), pedir, &mut lidos) }
                    .is_err()
                {
                    return Err(mapear_erro(vigia, ultimo_erro_u32()));
                }
                if lidos == 0 {
                    break;
                }
                saida.extend_from_slice(&bloco[..lidos as usize]);
            }
        }

        Ok(Resposta {
            status,
            corpo: saida,
        })
    }
}
