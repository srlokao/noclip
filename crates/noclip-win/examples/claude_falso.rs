use noclip_core::prompt::SYSTEM_FAZER;
use serde_json::{Value, json};
use std::{
    env,
    io::{self, BufRead},
    thread,
    time::Duration,
};

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let pasta = env::current_dir()?;
    let caso = pasta
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if args == ["auth", "status"] {
        match caso {
            "invalido" => println!("?"),
            "fora" => println!("{}", json!({"loggedIn":false})),
            _ => println!("{}", json!({"loggedIn":true})),
        }
        return Ok(());
    }
    if caso == "antes" {
        return Ok(());
    }
    let mut esperado = vec![
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--tools",
        "",
        "--safe-mode",
        "--strict-mcp-config",
        "--no-chrome",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--permission-prompts",
        "none",
        "--system-prompt",
        SYSTEM_FAZER,
        "--model",
    ];
    match caso {
        "haiku" => esperado.push("haiku"),
        "haiku_medium" => esperado.extend(["haiku", "--effort", "medium"]),
        "sonnet" => esperado.extend(["sonnet", "--effort", "low"]),
        _ => esperado.extend(["claude-sonnet-5-6", "--effort", "low"]),
    }
    if args != esperado || env::var_os("CLAUDECODE").is_some() {
        return Ok(());
    }
    for linha in io::stdin().lock().lines() {
        let msg: Value = serde_json::from_str(&linha?)?;
        let texto = msg["message"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default();
        let mut r = json!({"type":"result","result":texto});
        match texto {
            "durante" => break,
            "lento" => thread::sleep(Duration::from_millis(400)),
            "corrida" => thread::sleep(Duration::from_millis(10)),
            "pid" => r["result"] = json!(std::process::id().to_string()),
            "args" => r["result"] = json!(args.to_vec().join("\u{1f}")),
            "cota" | "hora" => println!(
                "{}",
                json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":if texto=="hora"{Some(1700000000)}else{None}}})
            ),
            "tool" => println!(
                "{}",
                json!({"type":"assistant","message":{"content":[{"type":"tool_use"}]}})
            ),
            "texto" => {
                println!("invalido\n{{\"type\":\"outro\"}}");
                println!(
                    "{}",
                    json!({"type":"system","subtype":"init","model":"claude-sonnet-5-6"})
                );
                println!(
                    "{}",
                    json!({"type":"assistant","message":{"content":[{"type":"text","text":"a"},{"type":"text","text":"b"}]}})
                );
                r["result"] = json!(" ");
            }
            t if t.starts_with("erro ") => r["is_error"] = json!(true),
            t if t.starts_with("foto") => {
                r["result"] = json!(msg.to_string());
                r["usage"] =
                    json!({"cache_read_input_tokens":100,"input_tokens":2.8,"output_tokens":true})
            }
            _ => {}
        }
        println!("{r}");
        if texto == "depois" {
            break;
        }
    }
    Ok(())
}
