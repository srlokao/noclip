#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::cancelamento::Cancelamento;
use noclip_core::contrato::Do;
use noclip_win::chave::Chave;
use noclip_win::internet::{Destino, ErroRede, Resposta};
use noclip_win::roteador::{ConexaoHttp, Endpoint, Espera, FabricaHttp, Relogio, Router};

#[derive(Clone)]
struct RelogioFalso(Arc<AtomicU64>);

impl RelogioFalso {
    fn novo(inicial_ms: u64) -> Self {
        Self(Arc::new(AtomicU64::new(inicial_ms)))
    }

    fn avancar_ms(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::Relaxed);
    }
}

impl Relogio for RelogioFalso {
    fn agora(&self) -> f64 {
        self.0.load(Ordering::Relaxed) as f64 / 1000.0
    }
}

enum AcaoFake {
    Responder(Result<Resposta, ErroRede>),
    EsperarCancel(Duration),
}

struct FabricaFake {
    acoes: Arc<Mutex<VecDeque<AcaoFake>>>,
    pedidos_recebidos: Arc<AtomicUsize>,
    preps: Arc<AtomicUsize>,
    conexoes: Arc<AtomicUsize>,
}

impl FabricaFake {
    fn nova(acoes: Vec<AcaoFake>) -> Self {
        Self {
            acoes: Arc::new(Mutex::new(VecDeque::from(acoes))),
            pedidos_recebidos: Arc::new(AtomicUsize::new(0)),
            preps: Arc::new(AtomicUsize::new(0)),
            conexoes: Arc::new(AtomicUsize::new(0)),
        }
    }
}

struct ConnFake {
    acoes: Arc<Mutex<VecDeque<AcaoFake>>>,
    pedidos_recebidos: Arc<AtomicUsize>,
    preps: Arc<AtomicUsize>,
}

impl ConexaoHttp for ConnFake {
    fn preparar(&mut self, _prazo: Duration, _cancelar: &Cancelamento) -> Result<(), ErroRede> {
        self.preps.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn post_json(
        &mut self,
        _caminho: &str,
        _cabecalhos: &[(&str, &str)],
        _corpo: &[u8],
        _prazo: Duration,
        cancelar: &Cancelamento,
    ) -> Result<Resposta, ErroRede> {
        self.pedidos_recebidos.fetch_add(1, Ordering::Relaxed);
        let acao = self
            .acoes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(AcaoFake::Responder(Err(ErroRede::Outro(99))));
        match acao {
            AcaoFake::Responder(r) => r,
            AcaoFake::EsperarCancel(dur) => {
                if !cancelar.esperar(dur) {
                    Err(ErroRede::Cancelado)
                } else {
                    Err(ErroRede::Prazo)
                }
            }
        }
    }
}

impl FabricaHttp for FabricaFake {
    type Conn = ConnFake;

    fn conectar(&self, _destino: &Destino) -> Result<Self::Conn, ErroRede> {
        self.conexoes.fetch_add(1, Ordering::Relaxed);
        Ok(ConnFake {
            acoes: Arc::clone(&self.acoes),
            pedidos_recebidos: Arc::clone(&self.pedidos_recebidos),
            preps: Arc::clone(&self.preps),
        })
    }
}

fn endpoint_teste(provider: &str) -> Option<Endpoint> {
    match provider {
        "openrouter" => Some(Endpoint {
            destino: Destino {
                host: "127.0.0.1".to_owned(),
                porta: 1,
                seguro: false,
            },
            caminho: "/api/v1/decisions".to_owned(),
            nome: "OpenRouter · Decider V1.3 grátis".to_owned(),
        }),
        "openai" => Some(Endpoint {
            destino: Destino {
                host: "127.0.0.1".to_owned(),
                porta: 1,
                seguro: false,
            },
            caminho: "/v1/decisions".to_owned(),
            nome: "OpenAI · GPT-6 Luna".to_owned(),
        }),
        _ => None,
    }
}

type FonteChave = Arc<dyn Fn(&str) -> Option<Chave> + Send + Sync>;

fn chave_fixa(k: Option<&str>) -> FonteChave {
    let owned = k.map(str::to_owned);
    Arc::new(move |_| owned.as_deref().map(|s| Chave::nova(s.to_owned())))
}

#[test]
fn diagnostic_e_available_basicos() {
    let rel = RelogioFalso::novo(10_000);
    let r_inv = Router::com_dependencias(
        "desconhecido",
        None,
        FabricaFake::nova(vec![]),
        rel.clone(),
        chave_fixa(Some("sk-or-teste-1")),
    );
    assert_eq!(r_inv.diagnostic(), "Provedor inválido");
    assert!(!r_inv.available());

    let r_sem = Router::com_dependencias(
        "openrouter",
        endpoint_teste("openrouter"),
        FabricaFake::nova(vec![]),
        rel.clone(),
        chave_fixa(None),
    );
    assert_eq!(
        r_sem.diagnostic(),
        "OpenRouter · Decider V1.3 grátis · sem chave"
    );
    assert!(!r_sem.available());

    let r_ok = Router::com_dependencias(
        "openrouter",
        endpoint_teste("openrouter"),
        FabricaFake::nova(vec![]),
        rel,
        chave_fixa(Some("sk-or-teste-1")),
    );
    assert_eq!(
        r_ok.diagnostic(),
        "OpenRouter · Decider V1.3 grátis · configurado"
    );
    assert!(r_ok.available());
}

#[test]
fn retry_conexao_reaproveitada_e_esperas_1s_e_60s() {
    let rel = RelogioFalso::novo(10_000);
    let ok_json =
        br#"{"answers":{"navigation":{"type":"choice","choice":"next","confidence":0.99}}}"#
            .to_vec();
    let fab = FabricaFake::nova(vec![
        // 1o pedido: sucesso (deixa conexão reaproveitável)
        AcaoFake::Responder(Ok(Resposta {
            status: 200,
            corpo: ok_json.clone(),
        })),
        // 2o pedido: conexão reaproveitada caiu -> tenta 1 vez de novo e acerta!
        AcaoFake::Responder(Err(ErroRede::ConexaoCaiu)),
        AcaoFake::Responder(Ok(Resposta {
            status: 200,
            corpo: ok_json.clone(),
        })),
        // 3o pedido: prazo -> backoff 1s
        AcaoFake::Responder(Err(ErroRede::Prazo)),
        // 4o pedido: HTTP 500 -> backoff 60s
        AcaoFake::Responder(Ok(Resposta {
            status: 500,
            corpo: b"erro".to_vec(),
        })),
    ]);
    let pedidos = Arc::clone(&fab.pedidos_recebidos);
    let r = Router::com_dependencias(
        "openrouter",
        endpoint_teste("openrouter"),
        fab,
        rel.clone(),
        chave_fixa(Some("sk-or-teste-1")),
    );
    let cancel = Cancelamento::novo();

    // 1o pedido
    let p1 = r.submit("proxima aba").unwrap();
    let Espera::Pronto(Some(a1)) = p1.esperar(Duration::from_secs(2), &cancel) else {
        panic!("esperava ação");
    };
    assert_eq!(a1.what, Do::Hotkey("ctrl+tab".to_owned()));
    assert_eq!(
        r.diagnostic(),
        "OpenRouter · Decider V1.3 grátis · respondeu"
    );

    // 2o pedido: reaproveitada caiu -> retry automático
    let p2 = r.submit("proxima aba").unwrap();
    let Espera::Pronto(Some(_)) = p2.esperar(Duration::from_secs(2), &cancel) else {
        panic!("esperava sucesso no retry");
    };
    assert_eq!(pedidos.load(Ordering::Relaxed), 3);

    // 3o pedido: timeout -> espera 1s
    let p3 = r.submit("proxima aba").unwrap();
    assert_eq!(
        p3.esperar(Duration::from_secs(2), &cancel),
        Espera::Pronto(None)
    );
    assert_eq!(
        r.diagnostic(),
        "OpenRouter · Decider V1.3 grátis · conexão interrompida"
    );
    assert!(!r.available());
    assert!(r.submit("proxima aba").is_none());

    rel.avancar_ms(1000);
    assert!(r.available());

    // 4o pedido: HTTP 500 -> espera 60s
    let p4 = r.submit("proxima aba").unwrap();
    assert_eq!(
        p4.esperar(Duration::from_secs(2), &cancel),
        Espera::Pronto(None)
    );
    assert_eq!(
        r.diagnostic(),
        "OpenRouter · Decider V1.3 grátis · HTTP 500"
    );
    assert!(!r.available());
    rel.avancar_ms(59_000);
    assert!(!r.available());
    rel.avancar_ms(1_000);
    assert!(r.available());
}

#[test]
fn sem_fila_e_close_derruba_pedido_em_andamento() {
    let rel = RelogioFalso::novo(10_000);
    let fab = FabricaFake::nova(vec![AcaoFake::EsperarCancel(Duration::from_secs(10))]);
    let r = Arc::new(Router::com_dependencias(
        "openrouter",
        endpoint_teste("openrouter"),
        fab,
        rel,
        chave_fixa(Some("sk-or-teste-1")),
    ));

    let p1 = r
        .choose("clicar", &[("a", "Botão A")], "escolha", "", None)
        .unwrap();
    // Enquanto p1 está em andamento, não aceita outro (sem fila)
    assert!(!r.available());
    assert!(r.submit("proxima aba").is_none());

    let t0 = Instant::now();
    let r2 = Arc::clone(&r);
    let th = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        r2.close();
    });

    let cancel = Cancelamento::novo();
    let res = p1.esperar(Duration::from_secs(2), &cancel);
    th.join().unwrap();
    assert_eq!(res, Espera::Pronto(None));
    assert!(
        t0.elapsed() < Duration::from_millis(300),
        "close deveria derrubar o pedido imediatamente"
    );
    assert!(!r.available());
}
