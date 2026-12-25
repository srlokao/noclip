//! Processo pai falso para provar que matar o pai à força encerra filho e neto (Job Object).

use std::env;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use noclip_core::cancelamento::Cancelamento;
use noclip_win::processo::{Processo, Recebido};
use serde_json::json;

fn main() -> ExitCode {
    let Some(exe_filho) = env::args().nth(1).map(PathBuf::from) else {
        return ExitCode::from(2);
    };
    let pasta = env::temp_dir();
    let Ok(proc_filho) = Processo::iniciar(&exe_filho, &[] as &[&str], &pasta) else {
        return ExitCode::from(3);
    };
    if proc_filho.enviar(&json!({"cmd": "neto"})).is_err() {
        return ExitCode::from(4);
    }
    let cancel = Cancelamento::novo();
    let neto_pid = match proc_filho.receber(Duration::from_secs(5), &cancel) {
        Recebido::Mensagem(v) => v.get("neto_pid").and_then(|x| x.as_u64()).unwrap_or(0),
        _ => return ExitCode::from(5),
    };
    {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "filho={} neto={}", proc_filho.pid(), neto_pid);
        let _ = out.flush();
    }
    // Fica vivo aguardando ser morto à força pelo teste.
    thread::sleep(Duration::from_secs(60));
    ExitCode::SUCCESS
}
