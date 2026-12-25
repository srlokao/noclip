#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::cancelamento::Cancelamento;
use noclip_win::internet::{Conexao, Destino, ErroRede, LIMITE_CORPO};

fn dentro_do_prazo(rodada: impl Fn() -> Result<(), String>) {
    let mut erros = Vec::new();
    for _ in 0..3 {
        match rodada() {
            Ok(()) => return,
            Err(erro) => {
                eprintln!("[prazo] {erro}");
                erros.push(erro);
            }
        }
    }
    panic!("fora do prazo nas três rodadas: {erros:?}");
}

struct PedidoRecebido {
    linha_inicio: String,
    cabecalhos: Vec<String>,
    corpo: Vec<u8>,
}

fn ler_pedido_http(stream: &mut TcpStream) -> Option<PedidoRecebido> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut linha_inicio = String::new();
    let n = reader.read_line(&mut linha_inicio).ok()?;
    if n == 0 {
        return None;
    }
    let mut cabecalhos = Vec::new();
    let mut content_len = 0usize;
    loop {
        let mut l = String::new();
        let k = reader.read_line(&mut l).ok()?;
        if k == 0 || l == "\r\n" || l == "\n" {
            break;
        }
        let trim = l.trim().to_owned();
        if let Some((k_hdr, v_hdr)) = trim.split_once(':')
            && k_hdr.eq_ignore_ascii_case("content-length")
        {
            content_len = v_hdr.trim().parse().unwrap_or(0);
        }
        cabecalhos.push(trim);
    }
    let mut corpo = vec![0u8; content_len];
    if content_len > 0 {
        reader.read_exact(&mut corpo).ok()?;
    }
    Some(PedidoRecebido {
        linha_inicio: linha_inicio.trim().to_owned(),
        cabecalhos,
        corpo,
    })
}

struct ServidorLocal {
    porta: u16,
    parar: Arc<AtomicBool>,
    conexoes_aceitas: Arc<AtomicUsize>,
    th: Option<JoinHandle<()>>,
}

impl ServidorLocal {
    fn iniciar<F>(handler: F) -> Self
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let porta = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();

        let parar = Arc::new(AtomicBool::new(false));
        let conexoes_aceitas = Arc::new(AtomicUsize::new(0));
        let parar_th = Arc::clone(&parar);
        let acc_th = Arc::clone(&conexoes_aceitas);
        let handler = Arc::new(handler);

        let th = thread::spawn(move || {
            let mut filhos = Vec::new();
            while !parar_th.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                        acc_th.fetch_add(1, Ordering::Relaxed);
                        let h = Arc::clone(&handler);
                        filhos.push(thread::spawn(move || h(stream)));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
            for f in filhos {
                let _ = f.join();
            }
        });

        Self {
            porta,
            parar,
            conexoes_aceitas,
            th: Some(th),
        }
    }

    fn destino(&self) -> Destino {
        Destino {
            host: "127.0.0.1".to_owned(),
            porta: self.porta,
            seguro: false,
        }
    }
}

impl Drop for ServidorLocal {
    fn drop(&mut self) {
        self.parar.store(true, Ordering::Release);
        let _ = TcpStream::connect(("127.0.0.1", self.porta));
        if let Some(th) = self.th.take() {
            let _ = th.join();
        }
    }
}

#[test]
fn recusa_http_sem_tls_fora_de_127_0_0_1() {
    for host in ["openrouter.ai", "api.openai.com", "localhost", "127.0.0.2"] {
        let res = Conexao::nova(Destino {
            host: host.to_owned(),
            porta: 80,
            seguro: false,
        });
        assert!(res.is_err(), "deveria recusar HTTP puro para {host}");
    }
}

#[test]
fn preparar_nao_envia_chave_e_reaproveita_conexao() {
    let vistos = Arc::new(Mutex::new(Vec::<PedidoRecebido>::new()));
    let vistos_srv = Arc::clone(&vistos);
    let srv = ServidorLocal::iniciar(move |mut stream| {
        while let Some(req) = ler_pedido_http(&mut stream) {
            let eh_head = req.linha_inicio.starts_with("HEAD ");
            vistos_srv.lock().unwrap().push(req);
            if eh_head {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n",
                );
            } else {
                let body = b"{\"ok\":true}";
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(body);
            }
            let _ = stream.flush();
        }
    });

    let cancel = Cancelamento::novo();
    let conn = Conexao::nova(srv.destino()).unwrap();
    conn.preparar(Duration::from_secs(2), &cancel).unwrap();

    let resp = conn
        .post_json(
            "/v1/decisions",
            &[
                ("Authorization", "Bearer sk-or-teste-123"),
                ("Content-Type", "application/json"),
            ],
            br#"{"a":1}"#,
            Duration::from_secs(2),
            &cancel,
        )
        .unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.corpo, br#"{"ok":true}"#);

    let lista = vistos.lock().unwrap();
    assert_eq!(lista.len(), 2);
    assert!(lista[0].linha_inicio.starts_with("HEAD / "));
    assert!(lista[0].corpo.is_empty());
    assert!(
        !lista[0]
            .cabecalhos
            .iter()
            .any(|h| h.to_ascii_lowercase().starts_with("authorization:")),
        "preparar não pode enviar Authorization"
    );
    assert_eq!(
        srv.conexoes_aceitas.load(Ordering::Relaxed),
        1,
        "POST deveria reaproveitar a mesma conexão TCP aquecida por preparar()"
    );
}

#[test]
fn duzentos_pedidos_na_mesma_conexao_e_chunked() {
    let srv = ServidorLocal::iniciar(|mut stream| {
        while let Some(req) = ler_pedido_http(&mut stream) {
            if req.linha_inicio.contains("/chunked") {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: keep-alive\r\n\r\n\
                      5\r\n{\"a\":\r\n4\r\n123}\r\n0\r\n\r\n",
                );
            } else {
                let body = req.corpo;
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(hdr.as_bytes());
                let _ = stream.write_all(&body);
            }
            let _ = stream.flush();
        }
    });

    let cancel = Cancelamento::novo();
    let conn = Conexao::nova(srv.destino()).unwrap();
    for i in 0..200u32 {
        let corpo = format!("{{\"i\":{i}}}");
        let resp = conn
            .post_json(
                "/eco",
                &[("Content-Type", "application/json")],
                corpo.as_bytes(),
                Duration::from_secs(2),
                &cancel,
            )
            .unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.corpo, corpo.as_bytes());
    }
    let chunked = conn
        .post_json("/chunked", &[], b"{}", Duration::from_secs(2), &cancel)
        .unwrap();
    assert_eq!(chunked.status, 200);
    assert_eq!(chunked.corpo, br#"{"a":123}"#);
    assert_eq!(
        srv.conexoes_aceitas.load(Ordering::Relaxed),
        1,
        "todos os 201 pedidos deveriam usar a mesma conexão keep-alive"
    );
}

#[test]
fn resposta_lenta_byte_a_byte_corta_no_prazo_total() {
    let srv = ServidorLocal::iniciar(|mut stream| {
        if ler_pedido_http(&mut stream).is_some() {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n");
            let _ = stream.flush();
            for _ in 0..500 {
                if stream.write_all(b"a").is_err() {
                    break;
                }
                let _ = stream.flush();
                thread::sleep(Duration::from_millis(15));
            }
        }
    });

    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let conn = Conexao::nova(srv.destino()).unwrap();
        let t0 = Instant::now();
        let err = conn
            .post_json("/lento", &[], b"{}", Duration::from_millis(180), &cancel)
            .unwrap_err();
        let dt = t0.elapsed();
        assert_eq!(err, ErroRede::Prazo);
        if dt >= Duration::from_millis(450) {
            return Err(format!("prazo total lento levou {} ms", dt.as_millis()));
        }
        Ok(())
    });
}

#[test]
fn sem_resposta_e_cancelamento_rapido() {
    let srv = ServidorLocal::iniciar(|mut stream| {
        if ler_pedido_http(&mut stream).is_some() {
            thread::sleep(Duration::from_secs(5));
        }
    });

    // Prazo sem resposta
    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let conn = Conexao::nova(srv.destino()).unwrap();
        let t0 = Instant::now();
        let err = conn
            .post_json("/mudo", &[], b"{}", Duration::from_millis(120), &cancel)
            .unwrap_err();
        let dt = t0.elapsed();
        assert_eq!(err, ErroRede::Prazo);
        if dt >= Duration::from_millis(350) {
            return Err(format!("sem resposta levou {} ms", dt.as_millis()));
        }
        Ok(())
    });

    // Cancelamento de outra thread solta em poucos ms
    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let c2 = cancel.clone();
        let conn = Conexao::nova(srv.destino()).unwrap();
        let th = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            let t0 = Instant::now();
            c2.cancelar();
            t0
        });
        let err = conn
            .post_json("/mudo", &[], b"{}", Duration::from_secs(10), &cancel)
            .unwrap_err();
        let t0 = th.join().unwrap();
        let dt = t0.elapsed();
        assert_eq!(err, ErroRede::Cancelado);
        if dt >= Duration::from_millis(80) {
            return Err(format!("cancelamento levou {} ms", dt.as_millis()));
        }
        Ok(())
    });
}

#[test]
fn quedas_de_conexao_no_meio_e_entre_pedidos() {
    // 1. Cai no meio (fecha sem enviar resposta após ler o pedido)
    let srv_meio = ServidorLocal::iniciar(|mut stream| {
        let _ = ler_pedido_http(&mut stream);
        // drop fecha a conexão sem resposta
    });
    let cancel = Cancelamento::novo();
    let conn = Conexao::nova(srv_meio.destino()).unwrap();
    let err = conn
        .post_json("/cai", &[], b"{}", Duration::from_secs(2), &cancel)
        .unwrap_err();
    assert_eq!(err, ErroRede::ConexaoCaiu);

    // 2. Responde o 1o pedido com keep-alive e derruba no 2o
    let contador = Arc::new(AtomicUsize::new(0));
    let cnt_srv = Arc::clone(&contador);
    let srv_entre = ServidorLocal::iniciar(move |mut stream| {
        while ler_pedido_http(&mut stream).is_some() {
            let n = cnt_srv.fetch_add(1, Ordering::Relaxed);
            if n == 0 {
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\n{}",
                );
                let _ = stream.flush();
            } else {
                // Fecha abruptamente sem responder o 2o pedido na conexão reaproveitada
                break;
            }
        }
    });
    let conn2 = Conexao::nova(srv_entre.destino()).unwrap();
    assert_eq!(
        conn2
            .post_json("/1", &[], b"{}", Duration::from_secs(2), &cancel)
            .unwrap()
            .status,
        200
    );
    assert_eq!(
        conn2
            .post_json("/2", &[], b"{}", Duration::from_secs(2), &cancel)
            .unwrap_err(),
        ErroRede::ConexaoCaiu
    );
}

#[test]
fn redirecionamento_302_nao_segue_e_nao_repete_chave_e_status_erros() {
    let srv_alvo = ServidorLocal::iniciar(|mut stream| {
        let _ = ler_pedido_http(&mut stream);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
    });
    let porta_alvo = srv_alvo.porta;

    let srv = ServidorLocal::iniciar(move |mut stream| {
        while let Some(req) = ler_pedido_http(&mut stream) {
            let resp = if req.linha_inicio.contains("/302") {
                format!(
                    "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{porta_alvo}/roubo\r\nContent-Length: 0\r\nConnection: keep-alive\r\n\r\n"
                )
            } else if req.linha_inicio.contains("/401") {
                "HTTP/1.1 401 Unauthorized\r\nContent-Length: 4\r\nConnection: keep-alive\r\n\r\nauth"
                    .to_owned()
            } else if req.linha_inicio.contains("/429") {
                "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 5\r\nConnection: keep-alive\r\n\r\nlimit"
                    .to_owned()
            } else if req.linha_inicio.contains("/500") {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 3\r\nConnection: keep-alive\r\n\r\nerr"
                    .to_owned()
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: keep-alive\r\n\r\n{}"
                    .to_owned()
            };
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let cancel = Cancelamento::novo();
    let conn = Conexao::nova(srv.destino()).unwrap();

    let r302 = conn
        .post_json(
            "/302",
            &[("Authorization", "Bearer sk-or-teste-segredo")],
            b"{}",
            Duration::from_secs(2),
            &cancel,
        )
        .unwrap();
    assert_eq!(r302.status, 302);
    assert_eq!(
        srv_alvo.conexoes_aceitas.load(Ordering::Relaxed),
        0,
        "302 não pode seguir redirecionamento nem reenviar a chave"
    );

    assert_eq!(
        conn.post_json("/401", &[], b"{}", Duration::from_secs(2), &cancel)
            .unwrap()
            .status,
        401
    );
    assert_eq!(
        conn.post_json("/429", &[], b"{}", Duration::from_secs(2), &cancel)
            .unwrap()
            .status,
        429
    );
    assert_eq!(
        conn.post_json("/500", &[], b"{}", Duration::from_secs(2), &cancel)
            .unwrap()
            .status,
        500
    );
}

#[test]
fn corpo_acima_do_limite_e_cortado_em_65536_bytes_e_debug_nao_vaza() {
    let srv = ServidorLocal::iniciar(|mut stream| {
        if ler_pedido_http(&mut stream).is_some() {
            let grande = vec![b'Z'; LIMITE_CORPO + 20_000];
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                grande.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(&grande);
            let _ = stream.flush();
        }
    });

    let cancel = Cancelamento::novo();
    let conn = Conexao::nova(srv.destino()).unwrap();
    let resp = conn
        .post_json("/grande", &[], b"{}", Duration::from_secs(2), &cancel)
        .unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.corpo.len(), LIMITE_CORPO);

    let dbg = format!("{resp:?}");
    assert!(!dbg.contains("ZZZZ"));
}

#[test]
fn resposta_gzip_chega_aberta() {
    // `{"ok":"aaa…"}` com 500 letras, comprimido pelo Python.
    const GZIP: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 2, 10, 171, 86, 202, 207, 86, 178, 82, 74, 28, 5, 35, 14, 40,
        213, 2, 0, 89, 74, 59, 73, 253, 1, 0, 0,
    ];
    let srv = ServidorLocal::iniciar(|mut s| {
        let pedido = ler_pedido_http(&mut s).unwrap();
        let aceita = pedido.cabecalhos.iter().any(|l| {
            let l = l.to_ascii_lowercase();
            l.starts_with("accept-encoding:") && l.contains("gzip")
        });
        let status = if aceita { 200 } else { 406 };
        let cab = format!(
            "HTTP/1.1 {status} X\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n",
            GZIP.len()
        );
        s.write_all(cab.as_bytes()).unwrap();
        s.write_all(GZIP).unwrap();
    });
    let resp = Conexao::nova(srv.destino())
        .unwrap()
        .post_json(
            "/",
            &[],
            b"{}",
            Duration::from_secs(3),
            &Cancelamento::novo(),
        )
        .unwrap();
    assert_eq!(resp.status, 200, "o pedido não disse que aceita gzip");
    assert_eq!(
        resp.corpo,
        format!(r#"{{"ok":"{}"}}"#, "a".repeat(500)).into_bytes()
    );
}
