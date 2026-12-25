#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::cancelamento::Cancelamento;
use noclip_win::processo::{
    LIMITE_CMD_UTF16, LIMITE_SAIDA_RODAR, Processo, Recebido, STRIP_ENV_KEYS,
    montar_linha_de_comando, rodar, validar_executavel,
};
use serde_json::{Value, json};
use windows::Win32::Foundation::{CloseHandle, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount, OpenProcess,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::UI::Shell::CommandLineToArgvW;
use windows::core::PCWSTR;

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

fn compilar_exemplo(nome: &str) -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir.parent().unwrap().parent().unwrap();
    let out = Command::new("cargo")
        .args([
            "build",
            "-p",
            "noclip-win",
            "--example",
            nome,
            "--locked",
            "--message-format=json",
        ])
        .current_dir(workspace_root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "falha ao compilar exemplo {nome}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for linha in stdout.lines() {
        let Ok(v) = serde_json::from_str::<Value>(linha) else {
            continue;
        };
        if v.get("reason").and_then(Value::as_str) == Some("compiler-artifact")
            && v.get("target")
                .and_then(|t| t.get("name"))
                .and_then(Value::as_str)
                == Some(nome)
            && let Some(exe) = v.get("executable").and_then(Value::as_str)
        {
            return PathBuf::from(exe);
        }
    }
    panic!("executável do exemplo {nome} não encontrado na saída do cargo");
}

fn ia_falsa_exe() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| compilar_exemplo("ia_falsa"))
}

fn pai_falso_exe() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| compilar_exemplo("pai_falso"))
}

fn pid_vivo(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: consulta passiva da existência de processo pelo PID.
    let Ok(h) = (unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
    }) else {
        return false;
    };
    // SAFETY: `h` é um handle de processo válido.
    let vivo = unsafe { WaitForSingleObject(h, 0) != WAIT_OBJECT_0 };
    // SAFETY: fecha o handle aberto acima.
    let _ = unsafe { CloseHandle(h) };
    vivo
}

fn contar_handles_atual() -> u32 {
    let mut n = 0u32;
    // SAFETY: consulta a contagem de handles do próprio processo.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

fn contar_threads_atual() -> usize {
    // SAFETY: snapshot somente leitura das threads do sistema.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return 0;
    };
    // SAFETY: obtém PID do próprio processo.
    let meu_pid = unsafe { GetCurrentProcessId() };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut count = 0usize;
    // SAFETY: `snap` é válido e `entry.dwSize` foi inicializado.
    if unsafe { Thread32First(snap, &mut entry) }.is_ok() {
        loop {
            if entry.th32OwnerProcessID == meu_pid {
                count += 1;
            }
            // SAFETY: iteração sobre o mesmo snapshot válido.
            if unsafe { Thread32Next(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    // SAFETY: fecha o handle do snapshot.
    let _ = unsafe { CloseHandle(snap) };
    count
}

fn parsear_command_line_w(cmd_utf16: &[u16]) -> Vec<String> {
    let mut argc = 0i32;
    // SAFETY: `cmd_utf16` termina em NUL.
    let argv = unsafe { CommandLineToArgvW(PCWSTR(cmd_utf16.as_ptr()), &mut argc) };
    assert!(!argv.is_null(), "CommandLineToArgvW retornou nulo");
    let mut res = Vec::with_capacity(argc as usize);
    for i in 0..(argc as usize) {
        // SAFETY: `argv` tem `argc` ponteiros válidos terminados em NUL.
        let p = unsafe { *argv.add(i) };
        // SAFETY: lê string UTF-16 terminada em NUL alocada por `CommandLineToArgvW`.
        let s = unsafe { p.to_string() }.unwrap();
        res.push(s);
    }
    // SAFETY: `argv` foi alocado por `CommandLineToArgvW` e deve ser liberado com `LocalFree`.
    let _ = unsafe { LocalFree(Some(HLOCAL(argv.cast()))) };
    res
}

#[test]
fn valida_extensao_e_caminho_do_executavel() {
    let dir = std::env::temp_dir().join(format!("noclip_proc_ext_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    for ext in ["cmd", "bat", "ps1", "CMD", "BAT", "PS1", "txt"] {
        let arq = dir.join(format!("falso.{ext}"));
        fs::write(&arq, b"echo oi").unwrap();
        let err = validar_executavel(&arq).unwrap_err();
        assert!(
            !err.message.is_empty(),
            "erro deve explicar recusa de .{ext}"
        );
    }

    assert!(validar_executavel(Path::new("ia_falsa.exe")).is_err());
    assert!(validar_executavel(&dir.join("nao_existe.exe")).is_err());
    assert!(validar_executavel(ia_falsa_exe()).is_ok());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linha_de_comando_ida_e_volta_e_limite() {
    let exe = Path::new(r"C:\Pasta Com Espaço\ia_falsa.exe");
    let instrucoes = "Você controla o PC.\nUse \"aspas\", barras \\\\ no fim\\\r\ne acentuação: çãõ áéíóú 🚀😀\nFim.";
    let args = [
        "",
        "simples",
        "com espaço",
        "com\ttab",
        r#"com "aspas" no meio"#,
        r#"termina com barra\"#,
        r#"duas barras\\"#,
        r#"barra antes de \"aspas\"\\"#,
        "linha1\nlinha2\r\nlinha3",
        "acento çãõüñ",
        "emoji 😀🚀🇧🇷",
        instrucoes,
    ];

    let cmd = montar_linha_de_comando(exe, &args).unwrap();
    let parsed = parsear_command_line_w(&cmd);
    assert_eq!(parsed[0], exe.to_str().unwrap());
    let esperados: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    assert_eq!(&parsed[1..], esperados.as_slice());

    // Também testa ida e volta passando de verdade para `ia_falsa.exe`!
    let p = Processo::iniciar(ia_falsa_exe(), &args, &std::env::temp_dir()).unwrap();
    p.enviar(&json!({"cmd": "args"})).unwrap();
    let cancel = Cancelamento::novo();
    let Recebido::Mensagem(resp) = p.receber(Duration::from_secs(5), &cancel) else {
        panic!("esperava resposta de args");
    };
    let recebidos: Vec<String> = resp["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(recebidos, esperados);

    // Acima de 32.767 unidades UTF-16 -> erro, nunca corta
    let gigante = "a".repeat(LIMITE_CMD_UTF16);
    assert!(montar_linha_de_comando(exe, &[gigante.as_str()]).is_err());
}

#[test]
fn remove_strip_env_keys_sem_diferenciar_maiusculas() {
    // Usa variável com caixa misturada de `_STRIP_ENV_KEYS` e valor fictício.
    // SAFETY: teste define uma variável fictícia e a remove ao final.
    unsafe {
        std::env::set_var("claudecode", "valor-teste-remover");
        std::env::set_var("NOCLIP_TESTE_MANTER_35", "ok");
    }

    let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
    p.enviar(&json!({"cmd": "env"})).unwrap();
    let cancel = Cancelamento::novo();
    let Recebido::Mensagem(resp) = p.receber(Duration::from_secs(5), &cancel) else {
        panic!("esperava lista de chaves de ambiente");
    };

    // SAFETY: limpa as variáveis de teste.
    unsafe {
        std::env::remove_var("claudecode");
        std::env::remove_var("NOCLIP_TESTE_MANTER_35");
    }

    let chaves: Vec<String> = resp["chaves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_ascii_uppercase())
        .collect();

    for proibida in STRIP_ENV_KEYS {
        assert!(
            !chaves.iter().any(|k| k == proibida),
            "variável {proibida} vazou para o filho"
        );
    }
    assert!(
        chaves.iter().any(|k| k == "NOCLIP_TESTE_MANTER_35"),
        "variável normal deveria ser preservada"
    );
}

#[test]
fn conversa_completa_grande_meia_linha_utf8_lixo_e_teto_64mb() {
    let cancel = Cancelamento::novo();
    let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
    assert!(p.vivo());

    // Eco
    p.enviar(&json!({"cmd": "eco", "v": "olá 🚀"})).unwrap();
    assert_eq!(
        p.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"eco": "olá 🚀"}))
    );

    // Linha de 10 MB
    p.enviar(&json!({"cmd": "grande", "bytes": 10 * 1024 * 1024}))
        .unwrap();
    let Recebido::Mensagem(v10) = p.receber(Duration::from_secs(10), &cancel) else {
        panic!("esperava linha de 10 MB");
    };
    assert_eq!(v10["dados"].as_str().unwrap().len(), 10 * 1024 * 1024);

    // Meia linha
    p.enviar(&json!({"cmd": "meia_linha"})).unwrap();
    assert_eq!(
        p.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"meia": "completa"}))
    );

    // UTF-8 inválido -> troca por U+FFFD
    p.enviar(&json!({"cmd": "utf8_invalido"})).unwrap();
    let Recebido::Mensagem(vu) = p.receber(Duration::from_secs(5), &cancel) else {
        panic!("esperava mensagem com UTF-8 substituído");
    };
    let s = vu["texto"].as_str().unwrap();
    assert!(s.starts_with('a') && s.ends_with('b') && s.contains('\u{FFFD}'));

    // Lixo, vazia e JSON que não é objeto são ignorados
    p.enviar(&json!({"cmd": "lixo"})).unwrap();
    assert_eq!(
        p.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"ok": "depois_do_lixo"}))
    );

    // Linha > 64 MB encerra o processo com erro
    p.enviar(&json!({"cmd": "gigante", "bytes": 65 * 1024 * 1024}))
        .unwrap();
    assert_eq!(p.receber(Duration::from_secs(15), &cancel), Recebido::Fim);
    assert!(
        p.erro_leitura().is_some(),
        "deveria registrar erro de linha > 64 MB"
    );
    let inicio = Instant::now();
    while p.vivo() && inicio.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !p.vivo(),
        "filho deveria ter sido encerrado após estourar 64 MB"
    );
}

#[test]
fn filho_que_cai_entrega_mensagem_antes_de_fim() {
    let cancel = Cancelamento::novo();
    let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
    p.enviar(&json!({"cmd": "cair", "codigo": 7})).unwrap();

    assert_eq!(
        p.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"antes": "queda"}))
    );
    assert_eq!(p.receber(Duration::from_secs(5), &cancel), Recebido::Fim);
    let inicio = Instant::now();
    while p.vivo() && inicio.elapsed() < Duration::from_secs(2) {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!p.vivo());
    assert!(p.enviar(&json!({"cmd": "eco", "v": 1})).is_err());
}

#[test]
fn dois_filhos_ao_mesmo_tempo_nao_vazam_canos() {
    let cancel = Cancelamento::novo();
    let p1 = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
    let p2 = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();

    p1.enviar(&json!({"cmd": "eco", "v": 1})).unwrap();
    p2.enviar(&json!({"cmd": "eco", "v": 2})).unwrap();
    assert_eq!(
        p1.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"eco": 1}))
    );
    assert_eq!(
        p2.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"eco": 2}))
    );

    // Encerra p1: p2 continua vivo e funcionando normalmente
    p1.encerrar();
    assert!(!p1.vivo());
    assert!(p2.vivo());

    p2.enviar(&json!({"cmd": "eco", "v": 3})).unwrap();
    assert_eq!(
        p2.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"eco": 3}))
    );

    // Fecha entrada de p2: p2 deve ver EOF imediatamente (prova que p1 não herdou o stdin de p2)
    p2.fechar_entrada();
    assert_eq!(p2.receber(Duration::from_secs(5), &cancel), Recebido::Fim);
}

#[test]
fn cancelar_durante_receber_e_encerrar_de_outra_thread_em_menos_de_50ms() {
    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
        let c2 = cancel.clone();
        let th = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            let t0 = Instant::now();
            c2.cancelar();
            t0
        });
        let r = p.receber(Duration::from_secs(10), &cancel);
        let t0 = th.join().unwrap();
        let dt = t0.elapsed();
        assert_eq!(r, Recebido::Cancelado);
        if dt >= Duration::from_millis(50) {
            return Err(format!(
                "cancelar durante receber levou {} ms",
                dt.as_millis()
            ));
        }
        Ok(())
    });

    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let p = Arc::new(
            Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap(),
        );
        let p2 = Arc::clone(&p);
        let th = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            let t0 = Instant::now();
            p2.encerrar();
            t0
        });
        let r = p.receber(Duration::from_secs(10), &cancel);
        let t0 = th.join().unwrap();
        let dt = t0.elapsed();
        assert_eq!(r, Recebido::Fim);
        if dt >= Duration::from_millis(50) {
            return Err(format!(
                "encerrar de outra thread levou {} ms",
                dt.as_millis()
            ));
        }
        Ok(())
    });
}

#[test]
fn filho_que_para_de_ler_nao_trava_enviar_e_encerra_rapido() {
    dentro_do_prazo(|| {
        let cancel = Cancelamento::novo();
        let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
        p.enviar(&json!({"cmd": "parar_de_ler"})).unwrap();
        assert_eq!(
            p.receber(Duration::from_secs(5), &cancel),
            Recebido::Mensagem(json!({"parado": true}))
        );

        // Envia mensagens grandes (~256 KB cada) até encher o pipe e a fila curta: não pode travar
        let grande = json!({"payload": "x".repeat(256 * 1024)});
        let mut falhou_fila = false;
        let t_envio = Instant::now();
        for _ in 0..40 {
            if p.enviar(&grande).is_err() {
                falhou_fila = true;
                break;
            }
        }
        assert!(
            falhou_fila,
            "fila curta deveria recusar quando filho para de ler"
        );
        assert!(
            t_envio.elapsed() < Duration::from_secs(2),
            "enviar não deve travar"
        );

        let t0 = Instant::now();
        drop(p);
        let dt = t0.elapsed();
        if dt >= Duration::from_millis(50) {
            return Err(format!(
                "drop com filho travado levou {} ms",
                dt.as_millis()
            ));
        }
        Ok(())
    });
}

#[test]
fn filho_que_ignora_eof_e_morto_no_encerrar() {
    let cancel = Cancelamento::novo();
    let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &std::env::temp_dir()).unwrap();
    let pid = p.pid();
    p.enviar(&json!({"cmd": "ignorar_eof"})).unwrap();
    assert_eq!(
        p.receber(Duration::from_secs(5), &cancel),
        Recebido::Mensagem(json!({"ok": "vai_ignorar_eof"}))
    );
    p.fechar_entrada();
    thread::sleep(Duration::from_millis(40));
    assert!(p.vivo(), "filho deveria continuar vivo ignorando EOF");
    p.encerrar();
    assert!(!pid_vivo(pid));
}

#[test]
fn matar_pai_a_forca_mata_filho_e_neto() {
    let mut pai = Command::new(pai_falso_exe())
        .arg(ia_falsa_exe())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pai_pid = pai.id();

    let mut linha = String::new();
    BufReader::new(pai.stdout.take().unwrap())
        .read_line(&mut linha)
        .unwrap();
    let mut filho_pid = 0u32;
    let mut neto_pid = 0u32;
    for parte in linha.split_whitespace() {
        if let Some(v) = parte.strip_prefix("filho=") {
            filho_pid = v.parse().unwrap();
        } else if let Some(v) = parte.strip_prefix("neto=") {
            neto_pid = v.parse().unwrap();
        }
    }
    assert!(filho_pid > 0 && neto_pid > 0, "linha inesperada: {linha:?}");
    assert!(pid_vivo(filho_pid), "filho deveria estar vivo");
    assert!(pid_vivo(neto_pid), "neto deveria estar vivo");

    // Mata o pai à força via TerminateProcess (como se o Noclip tivesse caído)
    // SAFETY: abre o processo filho que nós mesmos criamos para terminá-lo à força.
    let h_pai =
        unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pai_pid) }.unwrap();
    let t0 = Instant::now();
    // SAFETY: termina apenas `pai_falso`, criado por este teste.
    unsafe { TerminateProcess(h_pai, 9) }.unwrap();
    // SAFETY: aguarda saída de `pai_falso`.
    let _ = unsafe { WaitForSingleObject(h_pai, 2_000) };
    // SAFETY: fecha o handle aberto acima.
    let _ = unsafe { CloseHandle(h_pai) };
    let _ = pai.wait();

    while (pid_vivo(filho_pid) || pid_vivo(neto_pid)) && t0.elapsed() < Duration::from_secs(3) {
        thread::sleep(Duration::from_millis(2));
    }
    let ms = t0.elapsed().as_millis();
    eprintln!("[medicao] matar pai à força -> filho e neto sumiram em {ms} ms");
    assert!(
        !pid_vivo(filho_pid),
        "filho continuou vivo após morte do pai"
    );
    assert!(!pid_vivo(neto_pid), "neto continuou vivo após morte do pai");
}

#[test]
fn duzentos_ciclos_sem_vazar_processos_threads_ou_handles() {
    let cancel = Cancelamento::novo();
    let pasta = std::env::temp_dir();

    // Aquecimento para estabilizar pools do sistema
    for _ in 0..3 {
        let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &pasta).unwrap();
        p.enviar(&json!({"cmd": "eco", "v": 0})).unwrap();
        assert_eq!(
            p.receber(Duration::from_secs(5), &cancel),
            Recebido::Mensagem(json!({"eco": 0}))
        );
    }

    let handles_antes = contar_handles_atual();
    let threads_antes = contar_threads_atual();
    let mut ultimo_pid = 0u32;

    for i in 0..200u32 {
        let p = Processo::iniciar(ia_falsa_exe(), &[] as &[&str], &pasta).unwrap();
        ultimo_pid = p.pid();
        p.enviar(&json!({"cmd": "eco", "v": i})).unwrap();
        assert_eq!(
            p.receber(Duration::from_secs(5), &cancel),
            Recebido::Mensagem(json!({"eco": i}))
        );
        drop(p);
    }

    assert!(!pid_vivo(ultimo_pid));
    thread::sleep(Duration::from_millis(50));
    let handles_depois = contar_handles_atual();
    let threads_depois = contar_threads_atual();

    eprintln!(
        "[medicao] 200 ciclos: handles {handles_antes}->{handles_depois}, threads {threads_antes}->{threads_depois}"
    );
    assert!(
        handles_depois <= handles_antes + 16,
        "vazamento de handles: antes={handles_antes} depois={handles_depois}"
    );
    assert!(
        threads_depois <= threads_antes + 2,
        "vazamento de threads: antes={threads_antes} depois={threads_depois}"
    );
}

#[test]
fn rodar_normal_limite_1mb_prazo_e_cancelamento() {
    let pasta = std::env::temp_dir();
    let cancel = Cancelamento::novo();

    // Normal com código de saída
    let out = rodar(
        ia_falsa_exe(),
        &["--sair", "42", "autenticado ok"],
        &pasta,
        Duration::from_secs(5),
        &cancel,
    )
    .unwrap();
    assert_eq!(out.codigo, 42);
    assert_eq!(out.saida, "autenticado ok");

    // Saída acima de 1 MB é limitada a 1 MB
    let grande = rodar(
        ia_falsa_exe(),
        &["--saida-grande", &(2 * 1024 * 1024).to_string()],
        &pasta,
        Duration::from_secs(10),
        &cancel,
    )
    .unwrap();
    assert_eq!(grande.codigo, 0);
    assert_eq!(grande.saida.len(), LIMITE_SAIDA_RODAR);

    // Prazo mata a árvore inteira (filho + neto)
    let err = rodar(
        ia_falsa_exe(),
        &["--neto-e-dormir", "30000"],
        &pasta,
        Duration::from_millis(120),
        &cancel,
    )
    .unwrap_err();
    assert_eq!(err.stage, "timeout");

    // Cancelamento mata a árvore inteira rapidamente
    dentro_do_prazo(|| {
        let c = Cancelamento::novo();
        let c2 = c.clone();
        let th = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            let t0 = Instant::now();
            c2.cancelar();
            t0
        });
        let err = rodar(
            ia_falsa_exe(),
            &["--neto-e-dormir", "30000"],
            &pasta,
            Duration::from_secs(10),
            &c,
        )
        .unwrap_err();
        let t0 = th.join().unwrap();
        assert_eq!(err.stage, "cancel");
        let dt = t0.elapsed();
        if dt >= Duration::from_millis(100) {
            return Err(format!("rodar cancelado levou {} ms", dt.as_millis()));
        }
        Ok(())
    });
}
