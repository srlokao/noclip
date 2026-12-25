//! Roteador de decisões de navegação e escolha visual (porte de `decisoes.Router`).
//!
//! Uma solicitação por vez, sem fila de tarefas vencidas, com conexão reaproveitada e uma nova
//! tentativa quando a conexão reaproveitada cai.

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::cancelamento::{Acordar, Cancelamento};
use noclip_core::contrato::Action;
use noclip_core::decisoes::{choose_payload, parse, payload, selected};
use serde_json::Value;

use crate::chave::{self, Chave};
use crate::internet::{Conexao, Destino, ErroRede, Resposta};

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Relógio monotônico em segundos (injetável nos testes).
pub trait Relogio: Send + Sync + 'static {
    fn agora(&self) -> f64;
}

/// Relógio real baseado em `std::time::Instant`.
pub struct RelogioSistema {
    inicio: Instant,
}

impl Default for RelogioSistema {
    fn default() -> Self {
        Self::novo()
    }
}

impl RelogioSistema {
    pub fn novo() -> Self {
        Self {
            inicio: Instant::now(),
        }
    }
}

impl Relogio for RelogioSistema {
    fn agora(&self) -> f64 {
        self.inicio.elapsed().as_secs_f64()
    }
}

/// Conexão HTTP abstrata para permitir injeção nos testes do roteador.
pub trait ConexaoHttp: Send + 'static {
    fn preparar(&mut self, prazo: Duration, cancelar: &Cancelamento) -> Result<(), ErroRede>;
    fn post_json(
        &mut self,
        caminho: &str,
        cabecalhos: &[(&str, &str)],
        corpo: &[u8],
        prazo: Duration,
        cancelar: &Cancelamento,
    ) -> Result<Resposta, ErroRede>;
}

/// Fábrica de conexões HTTP para um `Destino`.
pub trait FabricaHttp: Send + Sync + 'static {
    type Conn: ConexaoHttp;
    fn conectar(&self, destino: &Destino) -> Result<Self::Conn, ErroRede>;
}

impl ConexaoHttp for Conexao {
    fn preparar(&mut self, prazo: Duration, cancelar: &Cancelamento) -> Result<(), ErroRede> {
        Conexao::preparar(self, prazo, cancelar)
    }

    fn post_json(
        &mut self,
        caminho: &str,
        cabecalhos: &[(&str, &str)],
        corpo: &[u8],
        prazo: Duration,
        cancelar: &Cancelamento,
    ) -> Result<Resposta, ErroRede> {
        Conexao::post_json(self, caminho, cabecalhos, corpo, prazo, cancelar)
    }
}

/// Fábrica real que abre conexões WinHTTP.
pub struct FabricaWinHttp;

impl FabricaHttp for FabricaWinHttp {
    type Conn = Conexao;

    fn conectar(&self, destino: &Destino) -> Result<Self::Conn, ErroRede> {
        Conexao::nova(destino.clone())
    }
}

/// Configuração de destino de um provedor (host, porta, HTTPS, caminho e nome amigável).
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub destino: Destino,
    pub caminho: String,
    pub nome: String,
}

pub fn endpoint_padrao(provider: &str) -> Option<Endpoint> {
    match provider {
        "openai" => Some(Endpoint {
            destino: Destino::https("api.openai.com"),
            caminho: "/v1/decisions".to_owned(),
            nome: "OpenAI · GPT-6 Luna".to_owned(),
        }),
        "openrouter" => Some(Endpoint {
            destino: Destino::https("openrouter.ai"),
            caminho: "/api/v1/decisions".to_owned(),
            nome: "OpenRouter · Decider V1.3 grátis".to_owned(),
        }),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Promessa: equivalente enxuto ao `concurrent.futures.Future` com prazo e Cancelamento
// ---------------------------------------------------------------------------

struct EstadoPromessa<T> {
    valor: Mutex<Option<T>>,
    cv: Condvar,
    cancel_pedido: Cancelamento,
}

impl<T: Send> Acordar for EstadoPromessa<T> {
    fn acordar(&self) {
        self.cancel_pedido.cancelar();
        let _g = travar(&self.valor);
        self.cv.notify_all();
    }
}

/// Resultado de uma espera em `Promessa`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Espera<T> {
    Pronto(T),
    Prazo,
    Cancelado,
}

/// Resultado pendente de um pedido assíncrono do `Router`.
pub struct Promessa<T: Send + 'static> {
    estado: Arc<EstadoPromessa<T>>,
}

impl<T: Send + 'static> Promessa<T> {
    fn nova(cancel_pedido: Cancelamento) -> (Self, Arc<EstadoPromessa<T>>) {
        let estado = Arc::new(EstadoPromessa {
            valor: Mutex::new(None),
            cv: Condvar::new(),
            cancel_pedido,
        });
        (
            Self {
                estado: Arc::clone(&estado),
            },
            estado,
        )
    }

    /// Espera pelo resultado até `prazo` ou `cancelar`.
    /// Se `cancelar` for acionado, derruba também o pedido em andamento.
    pub fn esperar(&self, prazo: Duration, cancelar: &Cancelamento) -> Espera<T> {
        cancelar.registrar(&self.estado);
        if cancelar.cancelado() {
            self.estado.cancel_pedido.cancelar();
            return Espera::Cancelado;
        }
        let inicio = Instant::now();
        let mut g = travar(&self.estado.valor);
        loop {
            if let Some(v) = g.take() {
                return Espera::Pronto(v);
            }
            if cancelar.cancelado() {
                self.estado.cancel_pedido.cancelar();
                return Espera::Cancelado;
            }
            let restante = prazo.saturating_sub(inicio.elapsed());
            if restante.is_zero() {
                return Espera::Prazo;
            }
            (g, _) = self
                .estado
                .cv
                .wait_timeout(g, restante)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn entregar_promessa<T: Send>(estado: &Arc<EstadoPromessa<T>>, valor: T) {
    let mut g = travar(&estado.valor);
    *g = Some(valor);
    estado.cv.notify_all();
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

type FonteChave = Arc<dyn Fn(&str) -> Option<Chave> + Send + Sync>;

struct EstadoRouter<C: ConexaoHttp> {
    status: String,
    conn: Option<C>,
    retry_at: f64,
    ocupado: bool,
    fechado: bool,
    cancel_atual: Option<Cancelamento>,
    th_ativa: Option<JoinHandle<()>>,
}

/// Roteador de decisões: uma pergunta por vez, sem fila, conexão reaproveitável.
pub struct Router<F: FabricaHttp = FabricaWinHttp, R: Relogio = RelogioSistema> {
    provider: String,
    endpoint: Option<Endpoint>,
    fabrica: Arc<F>,
    relogio: Arc<R>,
    fonte_chave: FonteChave,
    estado: Arc<Mutex<EstadoRouter<F::Conn>>>,
}

impl Router<FabricaWinHttp, RelogioSistema> {
    /// Cria um roteador real usando WinHTTP, relógio do sistema e leitura de chave em `pasta_chave`.
    pub fn novo(provider: &str, pasta_chave: PathBuf) -> Self {
        let fonte: FonteChave = Arc::new(move |prov: &str| match prov {
            "openrouter" => chave::ler(&pasta_chave),
            "openai" => std::env::var("NOCLIP_OPENAI_API_KEY")
                .ok()
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    std::env::var("OPENAI_API_KEY")
                        .ok()
                        .filter(|v| !v.is_empty())
                })
                .map(|s| Chave::nova(s.trim().to_owned()))
                .filter(|c| !c.como_str().is_empty()),
            _ => None,
        });
        Self::com_dependencias(
            provider,
            endpoint_padrao(provider),
            FabricaWinHttp,
            RelogioSistema::novo(),
            fonte,
        )
    }
}

impl<F: FabricaHttp, R: Relogio> Router<F, R> {
    /// Construtor genérico para testes e comparação com o Python.
    pub fn com_dependencias(
        provider: &str,
        endpoint: Option<Endpoint>,
        fabrica: F,
        relogio: R,
        fonte_chave: FonteChave,
    ) -> Self {
        Self {
            provider: provider.to_owned(),
            endpoint,
            fabrica: Arc::new(fabrica),
            relogio: Arc::new(relogio),
            fonte_chave,
            estado: Arc::new(Mutex::new(EstadoRouter {
                status: String::new(),
                conn: None,
                retry_at: 0.0,
                ocupado: false,
                fechado: false,
                cancel_atual: None,
                th_ativa: None,
            })),
        }
    }

    fn ler_chave(&self) -> Option<Chave> {
        (self.fonte_chave)(&self.provider)
    }

    pub fn diagnostic(&self) -> String {
        let Some(ep) = &self.endpoint else {
            return "Provedor inválido".to_owned();
        };
        let status = {
            let g = travar(&self.estado);
            if g.status.is_empty() {
                "configurado".to_owned()
            } else {
                g.status.clone()
            }
        };
        if self.ler_chave().is_some() {
            format!("{} · {status}", ep.nome)
        } else {
            format!("{} · sem chave", ep.nome)
        }
    }

    pub fn available(&self) -> bool {
        if self.endpoint.is_none() {
            return false;
        }
        let agora = self.relogio.agora();
        let g = travar(&self.estado);
        !g.fechado && agora >= g.retry_at && !g.ocupado && self.ler_chave().is_some()
    }

    /// Prepara apenas a conexão TCP/TLS sem enviar chave, pedido ou imagem.
    pub fn warm(&self) {
        if self.provider != "openrouter" {
            return;
        }
        let Some(ep) = &self.endpoint else {
            return;
        };
        {
            let agora = self.relogio.agora();
            let g = travar(&self.estado);
            if g.fechado || agora < g.retry_at || g.ocupado || g.conn.is_some() {
                return;
            }
        }
        if self.ler_chave().is_none() {
            return;
        }

        let cancel = Cancelamento::novo();
        let Ok(mut conn) = self.fabrica.conectar(&ep.destino) else {
            return;
        };
        if conn.preparar(Duration::from_secs(1), &cancel).is_ok() {
            let mut g = travar(&self.estado);
            if g.conn.is_none() && !g.fechado {
                g.conn = Some(conn);
            }
        }
    }

    pub fn submit(&self, task: &str) -> Option<Promessa<Option<Action>>> {
        if !noclip_core::decisoes::candidate(task) {
            return None;
        }
        let provider = self.provider.clone();
        let body = payload(task, &provider);
        self.send(
            body,
            move |data| parse(data, &provider),
            Duration::from_secs(1),
        )
    }

    pub fn choose<K: AsRef<str>, V: AsRef<str>>(
        &self,
        task: &str,
        options: &[(K, V)],
        instructions: &str,
        jpeg: &str,
        timeout_ms: Option<u64>,
    ) -> Option<Promessa<Option<String>>> {
        if self.provider != "openrouter" {
            return None;
        }
        let body = choose_payload(
            task,
            options,
            instructions,
            if jpeg.is_empty() { None } else { Some(jpeg) },
        )?;
        let chaves: Vec<String> = options.iter().map(|(k, _)| k.as_ref().to_owned()).collect();
        let socket_timeout = match timeout_ms {
            Some(ms) if ms > 0 => {
                let seg = ((ms as f64 / 1000.0) + 0.25).clamp(1.0, 2.5);
                Duration::from_secs_f64(seg)
            }
            _ => {
                if !jpeg.is_empty() {
                    Duration::from_millis(1500)
                } else {
                    Duration::from_secs(1)
                }
            }
        };
        self.send(
            body,
            move |data| selected(data, "openrouter", &chaves),
            socket_timeout,
        )
    }

    fn send<T, D>(
        &self,
        body_data: Value,
        decode: D,
        timeout: Duration,
    ) -> Option<Promessa<Option<T>>>
    where
        T: Send + 'static,
        D: FnOnce(&Value) -> Option<T> + Send + 'static,
    {
        let ep = self.endpoint.clone()?;
        let agora = self.relogio.agora();
        let key = self.ler_chave()?;

        let req_cancel = Cancelamento::novo();
        let (promessa, estado_promessa) = Promessa::nova(req_cancel.clone());

        let (conn_reaproveitada, antiga_th) = {
            let mut g = travar(&self.estado);
            if g.fechado || agora < g.retry_at || g.ocupado {
                return None;
            }
            g.ocupado = true;
            g.cancel_atual = Some(req_cancel.clone());
            (g.conn.take(), g.th_ativa.take())
        };

        if let Some(th) = antiga_th {
            let _ = th.join();
        }

        let estado_arc = Arc::clone(&self.estado);
        let fabrica = Arc::clone(&self.fabrica);
        let relogio = Arc::clone(&self.relogio);

        let spawned = thread::Builder::new()
            .name("NoclipDecisions".to_owned())
            .spawn(move || {
                let mut conn = conn_reaproveitada;
                let mut resultado: Option<T> = None;

                travar(&estado_arc).status = "aguardando resposta".to_owned();

                let body_bytes = match serde_json::to_vec(&body_data) {
                    Ok(b) => b,
                    Err(_) => {
                        let mut g = travar(&estado_arc);
                        g.status = "indisponível".to_owned();
                        g.retry_at = relogio.agora() + 60.0;
                        g.ocupado = false;
                        g.cancel_atual = None;
                        drop(g);
                        entregar_promessa(&estado_promessa, None);
                        return;
                    }
                };

                let auth = format!("Bearer {}", key.como_str());
                let cabecalhos = [
                    ("Authorization", auth.as_str()),
                    ("Content-Type", "application/json"),
                ];

                let mut resp_final: Result<Resposta, ErroRede> = Err(ErroRede::Outro(0));
                for tentativa in 0..2 {
                    let reused = conn.is_some();
                    if conn.is_none() {
                        match fabrica.conectar(&ep.destino) {
                            Ok(c) => conn = Some(c),
                            Err(e) => {
                                resp_final = Err(e);
                                break;
                            }
                        }
                    }
                    let res = match conn.as_mut() {
                        Some(c) => {
                            c.post_json(&ep.caminho, &cabecalhos, &body_bytes, timeout, &req_cancel)
                        }
                        None => Err(ErroRede::Outro(0)),
                    };
                    match res {
                        Err(ErroRede::ConexaoCaiu) => {
                            conn = None;
                            let fechado = travar(&estado_arc).fechado;
                            if !reused || tentativa == 1 || fechado {
                                resp_final = Err(ErroRede::ConexaoCaiu);
                                break;
                            }
                            continue;
                        }
                        outro => {
                            resp_final = outro;
                            break;
                        }
                    }
                }
                drop(key);

                let (novo_status, novo_retry): (String, Option<f64>) = match resp_final {
                    Ok(resp) if resp.status == 200 => {
                        match serde_json::from_slice::<Value>(&resp.corpo) {
                            Ok(val) => {
                                resultado = decode(&val);
                                let st = if resultado.is_some() {
                                    "respondeu"
                                } else {
                                    "sem decisão segura"
                                };
                                (st.to_owned(), None)
                            }
                            Err(_) => {
                                conn = None;
                                ("indisponível".to_owned(), Some(relogio.agora() + 60.0))
                            }
                        }
                    }
                    Ok(resp) => {
                        conn = None;
                        (
                            format!("HTTP {}", resp.status),
                            Some(relogio.agora() + 60.0),
                        )
                    }
                    Err(ErroRede::Prazo | ErroRede::ConexaoCaiu | ErroRede::Cancelado) => {
                        conn = None;
                        (
                            "conexão interrompida".to_owned(),
                            Some(relogio.agora() + 1.0),
                        )
                    }
                    Err(ErroRede::Outro(_)) => {
                        conn = None;
                        ("indisponível".to_owned(), Some(relogio.agora() + 60.0))
                    }
                };

                {
                    let mut g = travar(&estado_arc);
                    g.status = novo_status;
                    if let Some(r) = novo_retry {
                        g.retry_at = r;
                    }
                    if !g.fechado {
                        g.conn = conn;
                    }
                    g.ocupado = false;
                    g.cancel_atual = None;
                }
                entregar_promessa(&estado_promessa, resultado);
            });

        match spawned {
            Ok(th) => {
                travar(&self.estado).th_ativa = Some(th);
                Some(promessa)
            }
            Err(_) => {
                let mut g = travar(&self.estado);
                g.ocupado = false;
                g.cancel_atual = None;
                None
            }
        }
    }

    /// Fecha o roteador, derruba qualquer pedido em andamento e aguarda a thread encerrar.
    pub fn close(&self) {
        let (cancel, th) = {
            let mut g = travar(&self.estado);
            g.fechado = true;
            g.conn = None;
            (g.cancel_atual.take(), g.th_ativa.take())
        };
        if let Some(c) = cancel {
            c.cancelar();
        }
        if let Some(h) = th {
            let _ = h.join();
        }
        travar(&self.estado).conn = None;
    }
}

impl<F: FabricaHttp, R: Relogio> Drop for Router<F, R> {
    fn drop(&mut self) {
        self.close();
    }
}
