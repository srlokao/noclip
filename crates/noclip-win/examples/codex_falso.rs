use noclip_core::prompt::SYSTEM_FAZER;
use serde_json::{Value, json};
use std::{
    env,
    fs::OpenOptions,
    io::{self, BufRead, Write},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

type Saida = Arc<Mutex<io::Stdout>>;

fn enviar(out: &Saida, v: &Value) {
    let mut g = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = writeln!(g, "{v}");
    let _ = g.flush();
}

fn enviar_linha_crua(out: &Saida, s: &str) {
    let mut g = out.lock().unwrap_or_else(|e| e.into_inner());
    let _ = writeln!(g, "{s}");
    let _ = g.flush();
}

fn parte(out: &Saida, th_id: &str, turn_id: &str, delta: &str) {
    enviar(
        out,
        &json!({
            "method": "item/agentMessage/delta",
            "params": {"threadId": th_id, "turnId": turn_id, "delta": delta}
        }),
    );
}

fn fim(out: &Saida, th_id: &str, turn_id: &str, status: &str) {
    enviar(
        out,
        &json!({
            "method": "turn/completed",
            "params": {"threadId": th_id, "turn": {"id": turn_id, "status": status}}
        }),
    );
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args != ["app-server", "--stdio"] || env::var_os("OPENAI_API_KEY").is_some() {
        return Ok(());
    }
    let pasta = env::current_dir()?;
    let caso = pasta
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();
    let gravar = caso.starts_with("c_");
    let gravar_path = pasta.join("gravar.jsonl");

    if caso == "cai_init" {
        return Ok(());
    }

    let out = Arc::new(Mutex::new(io::stdout()));
    let mut thread_seq: u32 = 0;
    let mut turn_seq: u32 = 0;
    let mut ultimo_negado = String::new();
    let mut ultimo_interrupt = String::new();

    for linha in io::stdin().lock().lines() {
        let linha = linha?;
        if gravar
            && let Ok(mut f) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&gravar_path)
        {
            let _ = writeln!(f, "{linha}");
        }
        let Ok(msg) = serde_json::from_str::<Value>(&linha) else {
            continue;
        };
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            // Resposta do cliente a um pedido do servidor (ex: -32601).
            if let Some(err) = msg.get("error") {
                ultimo_negado =
                    format!("{}:{}", msg["id"], err["code"].as_i64().unwrap_or_default());
            }
            continue;
        };
        let req_id = msg.get("id").cloned();
        let params = &msg["params"];

        match method {
            "initialize" => {
                if caso == "rpc_init_erro" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32000, "message": "segredo-conta-xyz"}}),
                    );
                    continue;
                }
                if caso == "rpc_init_cota" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": 429, "message": "rate_limit exceeded"}}),
                    );
                    continue;
                }
                if caso == "rpc_init_login" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": 401, "message": "unauthenticated"}}),
                    );
                    continue;
                }
                enviar(
                    &out,
                    &json!({"id": req_id, "result": {"userAgent": "codex-falso"}}),
                );
            }
            "initialized" => {}
            "thread/start" => {
                if params["baseInstructions"].as_str() != Some(SYSTEM_FAZER)
                    || params["sandbox"] != "read-only"
                    || params["config"]["include_permissions_instructions"] != false
                {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32602, "message": "baseInstructions"}}),
                    );
                    continue;
                }
                thread_seq += 1;
                if caso == "thread_sem_id" || (caso == "thread_sem_id_2" && thread_seq == 2) {
                    enviar(&out, &json!({"id": req_id, "result": {"thread": {}}}));
                    continue;
                }
                let tid = format!("th-{thread_seq}");
                let model = params
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("gpt-6.3-astra");
                enviar(
                    &out,
                    &json!({"id": req_id, "result": {"thread": {"id": tid}, "model": model}}),
                );
                if caso == "antes" {
                    break;
                }
            }
            "turn/interrupt" => {
                ultimo_interrupt = format!(
                    "{}:{}",
                    params["threadId"].as_str().unwrap_or_default(),
                    params["turnId"].as_str().unwrap_or_default()
                );
            }
            "turn/start" => {
                let texto = params["input"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let th_id = params["threadId"].as_str().unwrap_or("th-1").to_owned();

                if texto == "turn_sem_id" {
                    enviar(&out, &json!({"id": req_id, "result": {"turn": {}}}));
                    continue;
                }
                if let Some(motivo) = texto.strip_prefix("rpc ") {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32000, "message": motivo, "data": "dados-privados"}}),
                    );
                    continue;
                }

                turn_seq += 1;
                let turn_id = format!("turn-{turn_seq}");
                if texto == "adiantado" {
                    enviar(
                        &out,
                        &json!({"id": 98, "method": "item/requestApproval", "params": {}}),
                    );
                }
                if texto.starts_with("adiantad") {
                    parte(&out, &th_id, &turn_id, "cedo");
                    fim(&out, &th_id, &turn_id, "completed");
                }
                enviar(
                    &out,
                    &json!({"id": req_id, "result": {"turn": {"id": turn_id}}}),
                );

                match texto.as_str() {
                    "durante" => break,
                    "adiantado" | "adiantada" => {}
                    "lento" => {
                        let out_c = Arc::clone(&out);
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(250));
                            parte(&out_c, &th_id, &turn_id, "lento-atrasado");
                            fim(&out_c, &th_id, &turn_id, "completed");
                        });
                    }
                    "corrida" => {
                        let out_c = Arc::clone(&out);
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(10));
                            parte(&out_c, &th_id, &turn_id, "corrida-ok");
                            fim(&out_c, &th_id, &turn_id, "completed");
                        });
                    }
                    "id_sessao" => {
                        let resp = format!("{}:{th_id}", std::process::id());
                        parte(&out, &th_id, &turn_id, &resp);
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    "ultimo_negado" => {
                        parte(&out, &th_id, &turn_id, &ultimo_negado);
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    "ultimo_interrupt" => {
                        parte(&out, &th_id, &turn_id, &ultimo_interrupt);
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    "permissao" => {
                        enviar(
                            &out,
                            &json!({"id": 99, "method": "item/requestApproval", "params": {}}),
                        );
                        parte(&out, &th_id, &turn_id, "ignorado");
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    "interrompido" => {
                        fim(&out, &th_id, &turn_id, "interrupted");
                    }
                    "ruido" => {
                        enviar_linha_crua(&out, "nao e json valido {{{");
                        enviar(&out, &json!({"id": 99999, "result": {"antigo": true}}));
                        enviar(
                            &out,
                            &json!({"method": "evento/desconhecido", "params": {"x": 1}}),
                        );
                        parte(&out, &th_id, "turn-errado", "VAZOU");
                        enviar(
                            &out,
                            &json!({
                                "method": "thread/tokenUsage/updated",
                                "params": {
                                    "threadId": th_id,
                                    "turnId": "turn-errado",
                                    "tokenUsage": {"last": {"inputTokens": 999, "outputTokens": 999, "totalTokens": 1998}}
                                }
                            }),
                        );
                        fim(&out, &th_id, "turn-errado", "completed");
                        parte(&out, &th_id, &turn_id, "par");
                        parte(&out, &th_id, &turn_id, "te");
                        enviar(
                            &out,
                            &json!({
                                "method": "thread/tokenUsage/updated",
                                "params": {
                                    "threadId": th_id,
                                    "turnId": turn_id,
                                    "tokenUsage": {"last": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}}
                                }
                            }),
                        );
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    "depois" => {
                        parte(&out, &th_id, &turn_id, "depois");
                        fim(&out, &th_id, &turn_id, "completed");
                        break;
                    }
                    t if t.starts_with("fail ") => {
                        let motivo = &t[5..];
                        enviar(
                            &out,
                            &json!({
                                "method": "turn/completed",
                                "params": {
                                    "threadId": th_id,
                                    "turn": {
                                        "id": turn_id,
                                        "status": "failed",
                                        "error": {"message": motivo}
                                    }
                                }
                            }),
                        );
                    }
                    t if t.starts_with("foto") => {
                        parte(&out, &th_id, &turn_id, &params.to_string());
                        enviar(
                            &out,
                            &json!({
                                "method": "thread/tokenUsage/updated",
                                "params": {
                                    "threadId": th_id,
                                    "turnId": turn_id,
                                    "tokenUsage": {"last": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15, "cachedInputTokens": 3}}
                                }
                            }),
                        );
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                    _ => {
                        parte(&out, &th_id, &turn_id, &texto);
                        fim(&out, &th_id, &turn_id, "completed");
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
