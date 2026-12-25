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

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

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

fn chunk(out: &Saida, sid: &str, text: &str) {
    enviar(
        out,
        &json!({
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": text}
                }
            }
        }),
    );
}

fn fim(out: &Saida, req_id: &Value, stop_reason: &str) {
    enviar(
        out,
        &json!({"id": req_id, "result": {"stopReason": stop_reason}}),
    );
}

fn opcoes(model_atual: &str, level_atual: &str, com_helium: bool, com_medium: bool) -> Value {
    let mut o = vec![json!({
        "id": "mode",
        "currentValue": "default",
        "options": [{"value": "default", "name": "Default"}]
    })];
    if com_helium {
        o.push(json!({
            "id": "model",
            "currentValue": model_atual,
            "options": [
                {"value": "gemini-helium-medium", "name": "Gemini Helium Medium"},
                {"value": "gemini-helium-low", "name": "Gemini Helium Low"}
            ]
        }));
    }
    if com_medium {
        o.push(json!({
            "id": "thought_level",
            "currentValue": level_atual,
            "options": [
                {"value": "low", "name": "Low"},
                {"value": "medium", "name": "Medium"}
            ]
        }));
    } else {
        o.push(json!({
            "id": "thought_level",
            "currentValue": "low",
            "options": [{"value": "low", "name": "Low"}]
        }));
    }
    Value::Array(o)
}

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args != ["acp", "--process-per-session", "--disable-telemetry"]
        || env::var_os("GEMINI_API_KEY").is_some()
        || env::var_os("GOOGLE_API_KEY").is_some()
    {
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
    let mut sess_seq: u32 = 0;
    let mut authed = false;
    let mut ultimo_cancel = String::new();
    let mut fechadas: Vec<String> = Vec::new();
    let mut ultimo_negado = String::new();
    let prefixo_sys = format!("{SYSTEM_FAZER}\n\n");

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
            if let Some(err) = msg.get("error") {
                ultimo_negado =
                    format!("{}:{}", msg["id"], err["code"].as_i64().unwrap_or_default());
            } else if let Some(res) = msg.get("result") {
                ultimo_negado = format!(
                    "{}:{}",
                    msg["id"],
                    res["outcome"]["outcome"].as_str().unwrap_or_default()
                );
            }
            continue;
        };
        let req_id = msg.get("id").cloned().unwrap_or(Value::Null);
        let params = &msg["params"];

        match method {
            "initialize" => {
                if caso == "rpc_init_erro" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32603, "message": "segredo-conta-xyz"}}),
                    );
                    continue;
                }
                if caso == "rpc_init_cota" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": 429, "message": "RESOURCE_EXHAUSTED: quota"}}),
                    );
                    continue;
                }
                if caso == "rpc_init_login" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32000, "message": "unauthenticated"}}),
                    );
                    continue;
                }
                let can_image = caso != "sem_imagem";
                let can_audio = caso != "sem_imagem" && caso != "sem_audio";
                let can_close = matches!(caso.as_str(), "com_close" | "c_troca");
                let mut res = json!({
                    "agentCapabilities": {
                        "promptCapabilities": {"image": can_image, "audio": can_audio},
                        "sessionCapabilities": {"close": can_close}
                    }
                });
                if matches!(caso.as_str(), "login" | "c_login") {
                    res["authMethods"] = json!([{"id": "oauth-personal"}]);
                }
                enviar(&out, &json!({"id": req_id, "result": res}));
            }
            "authenticate" => {
                authed = true;
                enviar(&out, &json!({"id": req_id, "result": {}}));
            }
            "session/new" => {
                if matches!(caso.as_str(), "login" | "c_login") && !authed {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32000, "message": "auth required"}}),
                    );
                    continue;
                }
                if caso == "login_sem_oauth" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32000, "message": "auth required"}}),
                    );
                    continue;
                }
                sess_seq += 1;
                if caso == "sessao_sem_id" || (caso == "sessao_sem_id_2" && sess_seq == 2) {
                    enviar(&out, &json!({"id": req_id, "result": {}}));
                    continue;
                }
                if (caso == "warm_falha" && sess_seq == 2)
                    || (caso == "warm_sempre_falha" && sess_seq >= 2)
                {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32603, "message": "boom"}}),
                    );
                    continue;
                }
                let sid = format!("s{sess_seq}");
                let model_atual = if gravar
                    || matches!(caso.as_str(), "modelo_nao_confirmado" | "modelo_recusado")
                {
                    "outro"
                } else {
                    "gemini-helium-medium"
                };
                let level_atual =
                    if matches!(caso.as_str(), "warm_opcoes_alteradas" | "warm_vencida")
                        && sess_seq >= 2
                    {
                        "low"
                    } else {
                        "medium"
                    };
                let res = match caso.as_str() {
                    "avail_models" | "c_avail_models" => json!({
                        "sessionId": sid,
                        "configOptions": opcoes("outro", "medium", false, true),
                        "models": {"availableModels": [{"modelId": "helium-m", "name": "Gemini Helium"}]}
                    }),
                    "sem_helium" => json!({
                        "sessionId": sid,
                        "configOptions": opcoes("outro", "medium", false, true),
                        "models": {"availableModels": [{"modelId": "outro-m", "name": "Outro"}]}
                    }),
                    "nivel_indisponivel" | "c_nivel_indisponivel" => json!({
                        "sessionId": sid,
                        "configOptions": opcoes(model_atual, "low", true, false)
                    }),
                    _ => json!({
                        "sessionId": sid,
                        "configOptions": opcoes(model_atual, level_atual, true, true)
                    }),
                };
                if caso == "warm_lento" && sess_seq >= 2 {
                    let out_c = Arc::clone(&out);
                    thread::spawn(move || {
                        thread::sleep(Duration::from_millis(120));
                        enviar(&out_c, &json!({"id": req_id, "result": res}));
                    });
                    continue;
                }
                enviar(&out, &json!({"id": req_id, "result": res}));
                if caso == "antes" {
                    break;
                }
            }
            "session/set_config_option" => {
                if caso == "warm_vencida" && params["sessionId"] == "s2" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "error": {"code": -32602, "message": "session expired"}}),
                    );
                    continue;
                }
                if caso == "modelo_nao_confirmado" {
                    enviar(
                        &out,
                        &json!({"id": req_id, "result": {"configOptions": []}}),
                    );
                    continue;
                }
                if caso == "modelo_recusado" {
                    enviar(
                        &out,
                        &json!({
                            "id": req_id,
                            "result": {"configOptions": opcoes("outro", "medium", true, true)}
                        }),
                    );
                    continue;
                }
                let cfg_id = params["configId"].as_str().unwrap_or_default();
                let val = params["value"].as_str().unwrap_or_default();
                let com_medium =
                    !matches!(caso.as_str(), "nivel_indisponivel" | "c_nivel_indisponivel");
                let mut o = opcoes("outro", "medium", true, com_medium);
                if let Some(arr) = o.as_array_mut() {
                    for x in arr {
                        if x["id"].as_str() == Some(cfg_id) {
                            x["currentValue"] = json!(val);
                        }
                    }
                }
                enviar(&out, &json!({"id": req_id, "result": {"configOptions": o}}));
            }
            "session/set_model" => {
                enviar(
                    &out,
                    &json!({"id": req_id, "result": {"modelId": params["modelId"]}}),
                );
            }
            "session/close" => {
                if let Some(sid) = params["sessionId"].as_str() {
                    fechadas.push(sid.to_owned());
                }
                enviar(&out, &json!({"id": req_id, "result": {}}));
            }
            "session/cancel" => {
                ultimo_cancel = params["sessionId"].as_str().unwrap_or_default().to_owned();
            }
            "session/prompt" => {
                let sid = params["sessionId"].as_str().unwrap_or("s1").to_owned();
                let texto_bruto = params["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let texto = texto_bruto
                    .strip_prefix(&prefixo_sys)
                    .unwrap_or(&texto_bruto)
                    .to_owned();

                if let Some(resto) = texto.strip_prefix("rpc ") {
                    let mut partes = resto.splitn(2, ' ');
                    let code: i64 = partes.next().and_then(|s| s.parse().ok()).unwrap_or(-32603);
                    let motivo = partes.next().unwrap_or("erro");
                    enviar(
                        &out,
                        &json!({
                            "id": req_id,
                            "error": {"code": code, "message": motivo, "data": "dados-privados"}
                        }),
                    );
                    continue;
                }

                match texto.as_str() {
                    "durante" => break,
                    "depois" => {
                        chunk(&out, &sid, "depois");
                        fim(&out, &req_id, "end_turn");
                        break;
                    }
                    "lento" => {
                        if caso == "c_cancelar" {
                            continue;
                        }
                        let out_c = Arc::clone(&out);
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(250));
                            chunk(&out_c, &sid, "lento-atrasado");
                            fim(&out_c, &req_id, "end_turn");
                        });
                    }
                    "corrida" => {
                        let out_c = Arc::clone(&out);
                        thread::spawn(move || {
                            thread::sleep(Duration::from_millis(10));
                            chunk(&out_c, &sid, "corrida-ok");
                            fim(&out_c, &req_id, "end_turn");
                        });
                    }
                    "id_sessao" => {
                        chunk(&out, &sid, &format!("{}:{sid}", std::process::id()));
                        fim(&out, &req_id, "end_turn");
                    }
                    "ultimo_cancel" => {
                        chunk(&out, &sid, &ultimo_cancel);
                        fim(&out, &req_id, "end_turn");
                    }
                    "fechadas" => {
                        chunk(&out, &sid, &fechadas.join(","));
                        fim(&out, &req_id, "end_turn");
                    }
                    "contagem_new" => {
                        chunk(&out, &sid, &sess_seq.to_string());
                        fim(&out, &req_id, "end_turn");
                    }
                    "ultimo_negado" => {
                        chunk(&out, &sid, &ultimo_negado);
                        fim(&out, &req_id, "end_turn");
                    }
                    "permissao" => {
                        enviar(
                            &out,
                            &json!({
                                "id": 99,
                                "method": "session/request_permission",
                                "params": {"sessionId": sid}
                            }),
                        );
                        chunk(&out, &sid, "ignorado");
                        fim(&out, &req_id, "end_turn");
                    }
                    "permissao_sem_sid" => {
                        enviar(
                            &out,
                            &json!({
                                "id": 99,
                                "method": "session/request_permission",
                                "params": {}
                            }),
                        );
                        chunk(&out, &sid, "ignorado");
                        fim(&out, &req_id, "end_turn");
                    }
                    "permissao_outra" => {
                        enviar(
                            &out,
                            &json!({
                                "id": 99,
                                "method": "session/request_permission",
                                "params": {"sessionId": "outra"}
                            }),
                        );
                        chunk(&out, &sid, "ok");
                        fim(&out, &req_id, "end_turn");
                    }
                    "pedido_desconhecido" => {
                        enviar(
                            &out,
                            &json!({"id": 98, "method": "custom/method", "params": {}}),
                        );
                        chunk(&out, &sid, "ok");
                        fim(&out, &req_id, "end_turn");
                    }
                    "ferramenta" => {
                        enviar(
                            &out,
                            &json!({
                                "method": "session/update",
                                "params": {
                                    "sessionId": sid,
                                    "update": {"sessionUpdate": "tool_call"}
                                }
                            }),
                        );
                        chunk(&out, &sid, "ok");
                        fim(&out, &req_id, "end_turn");
                    }
                    "cortada" => {
                        chunk(&out, &sid, "ok");
                        fim(&out, &req_id, "max_tokens");
                    }
                    "sem_stop" => {
                        chunk(&out, &sid, "ok");
                        enviar(&out, &json!({"id": req_id, "result": {}}));
                    }
                    "estoura_bytes" => {
                        chunk(&out, &sid, &"x".repeat(40_000));
                        chunk(&out, &sid, &"y".repeat(30_000));
                        fim(&out, &req_id, "end_turn");
                    }
                    "estoura_pedacos" => {
                        for _ in 0..2001 {
                            chunk(&out, &sid, "a");
                        }
                        fim(&out, &req_id, "end_turn");
                    }
                    "outra_sessao" => {
                        chunk(&out, "outra", "lixo");
                        chunk(&out, &sid, "ok");
                        chunk(&out, "outra", "mais lixo");
                        fim(&out, &req_id, "end_turn");
                    }
                    "ruido" => {
                        enviar_linha_crua(&out, "nao e json valido {{{");
                        enviar(&out, &json!({"id": 99999, "result": {"antigo": true}}));
                        enviar(
                            &out,
                            &json!({"method": "evento/desconhecido", "params": {"x": 1}}),
                        );
                        chunk(&out, "sessao-errada", "VAZOU");
                        enviar(
                            &out,
                            &json!({
                                "method": "session/update",
                                "params": {
                                    "sessionId": "sessao-errada",
                                    "update": {"usage": {"inputTokens": 999, "outputTokens": 999}}
                                }
                            }),
                        );
                        chunk(&out, &sid, "par");
                        chunk(&out, &sid, "te");
                        enviar(
                            &out,
                            &json!({
                                "id": req_id,
                                "result": {
                                    "stopReason": "end_turn",
                                    "usage": {"inputTokens": 10, "outputTokens": 5, "totalTokens": 15}
                                }
                            }),
                        );
                    }
                    t if t.starts_with("grande") => {
                        let txt = params["prompt"][0]["text"].as_str().unwrap_or_default();
                        let b64 = params["prompt"][1]["data"].as_str().unwrap_or_default();
                        let resumo = json!({
                            "text_len": txt.len(),
                            "text_hash": fnv1a64(txt.as_bytes()),
                            "img_mime": params["prompt"][1]["mimeType"],
                            "img_b64_len": b64.len(),
                            "img_b64_hash": fnv1a64(b64.as_bytes()),
                        });
                        chunk(&out, &sid, &resumo.to_string());
                        fim(&out, &req_id, "end_turn");
                    }
                    t if t.starts_with("foto") || t == "eco_cru" => {
                        chunk(&out, &sid, &params.to_string());
                        enviar(
                            &out,
                            &json!({
                                "id": req_id,
                                "result": {
                                    "stopReason": "end_turn",
                                    "usage": {"inputTokens": 12, "outputTokens": 6, "totalTokens": 18, "thoughtTokens": 2}
                                }
                            }),
                        );
                    }
                    _ => {
                        chunk(&out, &sid, &texto);
                        fim(&out, &req_id, "end_turn");
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
