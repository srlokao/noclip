//! Claude Code e Codex de mentira para `tests/agente.rs`. O caso é o nome da pasta de trabalho.
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead, Read},
    thread,
    time::Duration,
};

fn diz(v: Value) {
    println!("{v}");
}

fn le() -> Value {
    let mut s = String::new();
    let _ = io::stdin().lock().read_line(&mut s);
    serde_json::from_str(&s).unwrap_or_default()
}

fn pergunta(ferramenta: &str, entrada: Value) -> String {
    diz(json!({"type":"control_request","request_id":ferramenta,
        "request":{"subtype":"can_use_tool","tool_name":ferramenta,"input":entrada}}));
    let r = le();
    if r["response"]["request_id"] != ferramenta {
        return "perdido".into();
    }
    r["response"]["response"]["behavior"].to_string()
}

fn usa(ferramenta: &str, entrada: Value) {
    diz(
        json!({"type":"assistant","session_id":"nova","message":{"content":[
        {"type":"tool_use","name":ferramenta,"input":entrada}]}}),
    );
}

fn claude(caso: &str, args: &[String]) {
    let pedido = le()["message"]["content"].as_str().unwrap_or("").to_owned();
    diz(json!({"type":"system","subtype":"init","session_id":"nova"}));
    if args.iter().any(|a| a == "sumida") {
        diz(
            json!({"type":"result","subtype":"error_during_execution","is_error":true,
            "errors":["No conversation found with session ID: sumida"]}),
        );
        return;
    }
    let erro = match caso {
        "cota" => "Claude AI usage limit reached",
        "login" => "Not logged in · Please run /login",
        _ => "",
    };
    if !erro.is_empty() {
        diz(json!({"type":"result","subtype":"success","is_error":true,"result":erro}));
        return;
    }
    let dentro = json!({"file_path":"src/login.ts"});
    usa("Edit", dentro.clone());
    match caso {
        "cai" => return,
        "eterno" => thread::sleep(Duration::from_secs(120)),
        _ => {}
    }
    let r = [
        pergunta("Edit", dentro),
        pergunta("Write", json!({"file_path":"../fora.txt"})),
        pergunta("Bash", json!({"command":"git push"})),
    ];
    diz(json!({"type":"control_request","request_id":"x","request":{"subtype":"hook_callback"}}));
    let outro = le()["response"]["subtype"].to_string();
    let retomou = args.windows(2).any(|a| a == ["--resume", "nova"]);
    diz(json!({"type":"result","subtype":"success","is_error":false,
        "result":format!("{} {outro} {retomou} {}", r.join(" "), pedido.len())}));
    // O de verdade também espera a entrada fechar.
    let _ = io::stdin().read_to_end(&mut Vec::new());
}

fn codex(args: &[String]) {
    let _ = io::stdin().read_to_end(&mut Vec::new());
    let retomou = args.windows(3).any(|a| a[0] == "resume" && a[2] == "fio");
    diz(json!({"type":"thread.started","thread_id":"fio"}));
    diz(json!({"type":"item.completed","item":{"type":"agent_message","text":"Vou olhar."}}));
    diz(json!({"type":"item.started","item":{"type":"command_execution","command":"npm test"}}));
    diz(
        json!({"type":"item.completed","item":{"type":"file_change","changes":[{"path":"a/b.ts"}]}}),
    );
    let rede = args.iter().any(|a| a.ends_with("network_access=true"));
    diz(
        json!({"type":"item.completed","item":{"type":"agent_message",
        "text":format!("rede {rede} retomou {retomou}")}}),
    );
    diz(json!({"type":"turn.completed"}));
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let caso = env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    if args.first().is_some_and(|a| a == "exec") {
        codex(&args)
    } else {
        claude(&caso, &args)
    }
}
