#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use noclip_core::cancelamento::Cancelamento;
use noclip_win::baixar::{
    ErroDownload, NOME_EXE, find_existing_exe_com, instalar_de_origem, sha512_hex, verify_com,
};
use noclip_win::internet::Destino;

fn pasta_temp(nome: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "noclip_win_baixar_{nome}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn ler_cabecalhos(stream: &mut TcpStream) -> bool {
    let Ok(clone) = stream.try_clone() else {
        return false;
    };
    let mut reader = BufReader::new(clone);
    loop {
        let mut l = String::new();
        match reader.read_line(&mut l) {
            Ok(0) | Err(_) => return false,
            Ok(_) if l == "\r\n" || l == "\n" => return true,
            Ok(_) => {}
        }
    }
}

struct ServidorLocal {
    porta: u16,
    parar: Arc<AtomicBool>,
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
        let parar_th = Arc::clone(&parar);
        let handler = Arc::new(handler);

        let th = thread::spawn(move || {
            let mut filhos = Vec::new();
            while !parar_th.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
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

fn sem_temporarios_nem_exe(dir: &Path) {
    let itens: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        itens.is_empty(),
        "não deveria sobrar nenhum temporário nem .exe não conferido: {itens:?}"
    );
}

#[test]
fn sha512_vetores_conhecidos() {
    // Vetor 1: vazio
    assert_eq!(
        sha512_hex(b"").unwrap(),
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
    );

    // Vetor 2: "abc"
    assert_eq!(
        sha512_hex(b"abc").unwrap(),
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
    );

    // Vetor 3: 1 MB + 1 byte ('a' repetido 1.048.577 vezes) — cruza fronteira de pedaço de 1 MB.
    let grande = vec![b'a'; 1024 * 1024 + 1];
    let dir = pasta_temp("sha_1mb");
    let arq = dir.join("grande.bin");
    fs::write(&arq, &grande).unwrap();
    let hex = sha512_hex(&grande).unwrap();
    assert_eq!(
        hex,
        "bd7932b8b969a26c56fc029f2f3e2233707a7b9de05de1616b861499395d15382433fb28e219362acca125ef4c79e23419e2d648c9f460146379c9a1c589f436"
    );
    let c = Cancelamento::novo();
    assert!(verify_com(&arq, grande.len() as u64, &hex, &c));
    assert!(!verify_com(&arq, grande.len() as u64 - 1, &hex, &c));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn find_existing_exe_escolhe_primeiro_que_confere() {
    let dir = pasta_temp("find_existing");
    let ruim = dir.join("ruim.exe");
    let bom1 = dir.join("bom1.exe");
    let bom2 = dir.join("bom2.exe");
    let conteudo = b"conteudo-valido-agy";
    let resumo = sha512_hex(conteudo).unwrap();

    fs::write(&ruim, b"conteudo-corrompido").unwrap();
    fs::write(&bom1, conteudo).unwrap();
    fs::write(&bom2, conteudo).unwrap();

    let c = Cancelamento::novo();
    let achado = find_existing_exe_com(
        &[dir.join("ausente.exe"), ruim, bom1.clone(), bom2],
        conteudo.len() as u64,
        &resumo,
        &c,
    );
    assert_eq!(achado, Some(bom1));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn download_certo_e_progresso_limitado() {
    let dir = pasta_temp("certo");
    let corpo: Vec<u8> = (0..1_200_000u32).map(|i| (i % 251) as u8).collect();
    let resumo = sha512_hex(&corpo).unwrap();
    let corpo_srv = corpo.clone();

    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            corpo_srv.len()
        );
        let _ = stream.write_all(hdr.as_bytes());
        let _ = stream.write_all(&corpo_srv);
        let _ = stream.flush();
    });

    let c = Cancelamento::novo();
    let mut avisos = Vec::new();
    let destino = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        corpo.len() as u64,
        &resumo,
        Duration::from_secs(5),
        |msg| avisos.push(msg.to_owned()),
        &c,
    )
    .unwrap();

    assert_eq!(destino, dir.join(NOME_EXE));
    assert_eq!(fs::read(&destino).unwrap(), corpo);
    assert!(!avisos.is_empty());
    assert!(avisos[0].starts_with("Baixando o agente do Google   ·   "));
    assert!(avisos.len() <= 5, "avisos demais: {}", avisos.len());

    // Só deve existir o arquivo final, nenhum .tmp.
    let arquivos: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(arquivos, vec![NOME_EXE]);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn download_corrompido_maior_e_menor() {
    let corpo = b"0123456789abcdef".to_vec();
    let resumo = sha512_hex(&corpo).unwrap();

    // 1. Corrompido (mesmo tamanho, conteúdo diferente)
    let dir = pasta_temp("corrompido");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 16\r\nConnection: close\r\n\r\nXXXX456789abcdef",
        );
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ErroDownload::ConferenciaReprovada(_)),
        "{err:?}"
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);

    // 2. Maior que o tamanho esperado
    let dir = pasta_temp("maior");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\nConnection: close\r\n\r\n0123456789abcdefXXXX",
        );
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ErroDownload::ConferenciaReprovada(ref m) if m.contains("Tamanho inválido")),
        "{err:?}"
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);

    // 3. Menor que o tamanho esperado
    let dir = pasta_temp("menor");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\nConnection: close\r\n\r\n01234567",
        );
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ErroDownload::ConferenciaReprovada(_)),
        "{err:?}"
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn download_conexao_cai_servidor_parado_redirect_e_404() {
    let resumo = sha512_hex(b"0123456789abcdef").unwrap();

    // 1. Conexão cai no meio
    let dir = pasta_temp("cai_meio");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 10000\r\nConnection: close\r\n\r\n0123",
        );
        let _ = stream.flush();
        // Fecha abruptamente sem mandar o resto.
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        10_000,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            ErroDownload::SemInternet(_) | ErroDownload::ConferenciaReprovada(_)
        ),
        "{err:?}"
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);

    // 2. Servidor parado (porta fechada)
    let dir = pasta_temp("parado");
    let porta_fechada = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let err = instalar_de_origem(
        &dir,
        Destino {
            host: "127.0.0.1".into(),
            porta: porta_fechada,
            seguro: false,
        },
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(matches!(err, ErroDownload::SemInternet(_)), "{err:?}");
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);

    // 3. Redirecionamento (302) não é seguido
    let dir = pasta_temp("redirect");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1/outro\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(
        matches!(err, ErroDownload::SemInternet(ref m) if m.contains("redirecionado")),
        "{err:?}"
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);

    // 4. 404
    let dir = pasta_temp("nao_encontrado");
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    });
    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        16,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(matches!(err, ErroDownload::SemInternet(_)), "{err:?}");
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn download_cancelar_no_meio_volta_em_ate_100ms() {
    let dir = pasta_temp("cancelar");
    let resumo = sha512_hex(b"x").unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let parar_srv = Arc::new(AtomicBool::new(false));
    let parar_c = Arc::clone(&parar_srv);
    let srv = ServidorLocal::iniciar(move |mut stream| {
        if !ler_cabecalhos(&mut stream) {
            return;
        }
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\nConnection: close\r\n\r\nabcd",
        );
        let _ = stream.flush();
        let _ = tx.send(());
        let inicio = Instant::now();
        while !parar_c.load(Ordering::Acquire) && inicio.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(10));
        }
    });

    let c = Cancelamento::novo();
    let cc = c.clone();
    let t = thread::spawn(move || {
        rx.recv().unwrap();
        thread::sleep(Duration::from_millis(15));
        let quando = Instant::now();
        cc.cancelar();
        quando
    });

    let err = instalar_de_origem(
        &dir,
        srv.destino(),
        "/agy.exe",
        1_000_000,
        &resumo,
        Duration::from_secs(5),
        |_| {},
        &c,
    )
    .unwrap_err();
    let fim = Instant::now();
    parar_srv.store(true, Ordering::Release);
    let quando = t.join().unwrap();

    assert_eq!(err, ErroDownload::Cancelado);
    assert!(
        fim.saturating_duration_since(quando) <= Duration::from_millis(100),
        "cancelar demorou {:?}",
        fim.saturating_duration_since(quando)
    );
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn download_pasta_sem_permissao() {
    let dir = pasta_temp("sem_perm");
    let bloqueada = dir.join("bloqueada");
    fs::create_dir_all(&bloqueada).unwrap();

    // Remove permissão de escrita na pasta de teste via icacls e restaura ao final.
    let out = std::process::Command::new("icacls")
        .args([&bloqueada.to_string_lossy(), "/deny", "*S-1-1-0:(W,AD,WD)"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let resumo = sha512_hex(b"abc").unwrap();
    let err = instalar_de_origem(
        &bloqueada,
        Destino {
            host: "127.0.0.1".into(),
            porta: 1,
            seguro: false,
        },
        "/agy.exe",
        3,
        &resumo,
        Duration::from_secs(2),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();

    let _ = std::process::Command::new("icacls")
        .args([&bloqueada.to_string_lossy(), "/remove:d", "*S-1-1-0"])
        .output();

    assert!(
        matches!(err, ErroDownload::SemPermissao(_)),
        "esperava SemPermissao, veio {err:?}"
    );
    sem_temporarios_nem_exe(&bloqueada);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn recusa_http_sem_tls_fora_de_127_0_0_1() {
    let dir = pasta_temp("sem_tls");
    let resumo = sha512_hex(b"abc").unwrap();
    let err = instalar_de_origem(
        &dir,
        Destino {
            host: "storage.googleapis.com".into(),
            porta: 80,
            seguro: false,
        },
        "/agy.exe",
        3,
        &resumo,
        Duration::from_secs(2),
        |_| {},
        &Cancelamento::novo(),
    )
    .unwrap_err();
    assert!(matches!(err, ErroDownload::SemInternet(_)), "{err:?}");
    sem_temporarios_nem_exe(&dir);
    let _ = fs::remove_dir_all(&dir);
}
