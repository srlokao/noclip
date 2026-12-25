//! Programa filho falso usado nas provas de `processo.rs` (nunca executa IA real).

use std::env;
use std::io::{self, BufRead, Write};
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use noclip_core::cancelamento::Cancelamento;
use noclip_win::internet::{Conexao, Destino, ErroRede};
use serde_json::{Value, json};

fn escrever_linha(out: &mut impl Write, v: &Value) {
    if let Ok(s) = serde_json::to_string(v) {
        let _ = writeln!(out, "{s}");
        let _ = out.flush();
    }
}

fn spawn_neto(ms: u64) -> Option<u32> {
    let exe = env::current_exe().ok()?;
    let child = Command::new(exe)
        .args(["--dormir", &ms.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    Some(child.id())
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if let Some(modo) = args.get(1).map(String::as_str) {
        match modo {
            "--dormir" => {
                let ms: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60_000);
                thread::sleep(Duration::from_millis(ms));
                return ExitCode::SUCCESS;
            }
            "--sair" => {
                let cod: u8 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                if let Some(texto) = args.get(3) {
                    let mut out = io::stdout().lock();
                    let _ = out.write_all(texto.as_bytes());
                    let _ = out.flush();
                }
                return ExitCode::from(cod);
            }
            "--neto-e-dormir" => {
                let ms: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(60_000);
                if let Some(pid) = spawn_neto(60_000) {
                    let mut out = io::stdout().lock();
                    let _ = writeln!(out, "neto={pid}");
                    let _ = out.flush();
                }
                thread::sleep(Duration::from_millis(ms));
                return ExitCode::SUCCESS;
            }
            "--saida-grande" => {
                let total: usize = args
                    .get(2)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(2 * 1024 * 1024);
                let mut out = io::stdout().lock();
                let bloco = vec![b'A'; 64 * 1024];
                let mut restante = total;
                while restante > 0 {
                    let n = restante.min(bloco.len());
                    if out.write_all(&bloco[..n]).is_err() {
                        break;
                    }
                    restante -= n;
                }
                let _ = out.flush();
                return ExitCode::SUCCESS;
            }
            "--https-teste" => {
                let porta: u16 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
                return rodar_https_teste(porta);
            }
            _ => {}
        }
    }

    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    let mut ignorar_eof = false;

    for linha_res in stdin.lock().lines() {
        let Ok(linha) = linha_res else {
            break;
        };
        let Ok(msg) = serde_json::from_str::<Value>(&linha) else {
            continue;
        };
        let cmd = msg.get("cmd").and_then(Value::as_str).unwrap_or("");
        match cmd {
            "eco" => {
                escrever_linha(
                    &mut out,
                    &json!({"eco": msg.get("v").cloned().unwrap_or(Value::Null)}),
                );
            }
            "grande" => {
                let n = msg
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(10 * 1024 * 1024) as usize;
                let _ = out.write_all(b"{\"dados\":\"");
                let bloco = vec![b'x'; 64 * 1024];
                let mut rem = n;
                while rem > 0 {
                    let k = rem.min(bloco.len());
                    let _ = out.write_all(&bloco[..k]);
                    rem -= k;
                }
                let _ = out.write_all(b"\"}\n");
                let _ = out.flush();
            }
            "gigante" => {
                let n = msg
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .unwrap_or(65 * 1024 * 1024) as usize;
                let _ = out.write_all(b"{\"dados\":\"");
                let bloco = vec![b'y'; 64 * 1024];
                let mut rem = n;
                while rem > 0 {
                    let k = rem.min(bloco.len());
                    if out.write_all(&bloco[..k]).is_err() {
                        return ExitCode::SUCCESS;
                    }
                    rem -= k;
                }
                let _ = out.write_all(b"\"}\n");
                let _ = out.flush();
            }
            "meia_linha" => {
                let _ = out.write_all(b"{\"meia\":");
                let _ = out.flush();
                thread::sleep(Duration::from_millis(20));
                let _ = out.write_all(b"\"completa\"}\n");
                let _ = out.flush();
            }
            "utf8_invalido" => {
                let _ = out.write_all(b"{\"texto\":\"a\xff\xfeb\"}\n");
                let _ = out.flush();
            }
            "lixo" => {
                let _ = out.write_all(b"\n   \nnao eh json\n[1,2,3]\n\"texto\"\n123\n");
                let _ = out.write_all(b"{\"ok\":\"depois_do_lixo\"}\n");
                let _ = out.flush();
            }
            "parar_de_ler" => {
                escrever_linha(&mut out, &json!({"parado": true}));
                thread::sleep(Duration::from_secs(60));
                return ExitCode::SUCCESS;
            }
            "demora" => {
                let ms = msg.get("ms").and_then(Value::as_u64).unwrap_or(5_000);
                thread::sleep(Duration::from_millis(ms));
                escrever_linha(&mut out, &json!({"ok": "demorou"}));
            }
            "neto" => {
                let pid = spawn_neto(60_000).unwrap_or(0);
                escrever_linha(&mut out, &json!({"neto_pid": pid}));
            }
            "ignorar_eof" => {
                ignorar_eof = true;
                escrever_linha(&mut out, &json!({"ok": "vai_ignorar_eof"}));
            }
            "cair" => {
                let cod = msg.get("codigo").and_then(Value::as_u64).unwrap_or(7) as i32;
                escrever_linha(&mut out, &json!({"antes": "queda"}));
                std::process::exit(cod);
            }
            "env" => {
                let chaves: Vec<String> = env::vars().map(|(k, _)| k).collect();
                escrever_linha(&mut out, &json!({"chaves": chaves}));
            }
            "args" => {
                escrever_linha(&mut out, &json!({"args": &args[1..]}));
            }
            _ => {}
        }
    }

    if ignorar_eof {
        thread::sleep(Duration::from_secs(60));
    }
    ExitCode::SUCCESS
}

fn rodar_https_teste(porta: u16) -> ExitCode {
    let cancel = Cancelamento::novo();
    let conn = match Conexao::nova(Destino {
        host: "127.0.0.1".to_owned(),
        porta,
        seguro: true,
    }) {
        Ok(c) => c,
        Err(e) => {
            println!("{}", json!({"aceitou": false, "erro": format!("{e:?}")}));
            return ExitCode::SUCCESS;
        }
    };
    match conn.post_json(
        "/v1/decisions",
        &[("Authorization", "Bearer sk-or-teste-123")],
        b"{}",
        Duration::from_secs(3),
        &cancel,
    ) {
        Ok(resp) => {
            println!("{}", json!({"aceitou": true, "status": resp.status}));
            ExitCode::from(1)
        }
        Err(e) => {
            let recusado_tls = matches!(e, ErroRede::Outro(_));
            println!(
                "{}",
                json!({"aceitou": false, "erro": format!("{e:?}"), "recusado_tls": recusado_tls})
            );
            if recusado_tls {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
    }
}
