#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::config::Config;
use serde_json::Value;

const CASOS_JSONL: &str = include_str!("config_python.jsonl");

#[test]
fn compara_tabela_gerada_pelo_python_campo_a_campo() {
    let linhas: Vec<&str> = CASOS_JSONL
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert!(
        linhas.len() >= 60,
        "esperava pelo menos 60 casos, mas havia {}",
        linhas.len()
    );

    let mut diferencas_propositais = 0usize;

    for (indice, linha) in linhas.iter().enumerate() {
        let registro: Value = serde_json::from_str(linha)
            .unwrap_or_else(|e| panic!("linha {} inválida no jsonl: {e}", indice + 1));

        let nome = registro["nome"].as_str().unwrap();
        let entrada = registro["entrada"].as_str().unwrap();
        let mut esperado = registro["python"].as_object().unwrap().clone();
        // Diferença proposital: sem escolha válida, o Python usa o Gemini e o Rust, o Claude.
        if esperado["agent_provider"] == "gemini" && !entrada.to_lowercase().contains("gemini") {
            esperado["agent_provider"] = "claude".into();
        }
        let diff = registro.get("diferenca_proposital").and_then(Value::as_str);

        let obtido = Config::ler(entrada);

        match diff {
            Some("bom") => {
                // Diferença proposital: o Python usa read_text(encoding="utf-8") e falha no BOM,
                // caindo nos padrões; o Rust aceita BOM no começo do arquivo.
                diferencas_propositais += 1;
                assert_eq!(esperado["uia_max_ms"].as_i64(), Some(400), "caso {nome}");
                assert_eq!(esperado["enable_uia"].as_bool(), Some(true), "caso {nome}");
                assert_eq!(obtido.uia_max_ms, 250, "caso {nome}");
                assert!(!obtido.enable_uia, "caso {nome}");
                continue;
            }
            Some("inteiro_gigante") => {
                // Diferença proposital: o Python tem inteiros de precisão arbitrária;
                // o Rust satura em i64::MAX em vez de falhar ou descartar o campo.
                diferencas_propositais += 1;
                assert_eq!(obtido.max_actions, i64::MAX, "caso {nome}");
                continue;
            }
            Some(outra) => panic!("diferença proposital desconhecida '{outra}' no caso {nome}"),
            None => {}
        }

        macro_rules! confere_bool {
            ($campo:ident) => {
                assert_eq!(
                    obtido.$campo,
                    esperado[stringify!($campo)].as_bool().unwrap(),
                    "caso '{nome}', campo '{}'",
                    stringify!($campo)
                );
            };
        }

        macro_rules! confere_i64 {
            ($campo:ident) => {
                assert_eq!(
                    obtido.$campo,
                    esperado[stringify!($campo)].as_i64().unwrap(),
                    "caso '{nome}', campo '{}'",
                    stringify!($campo)
                );
            };
        }

        macro_rules! confere_str {
            ($campo:ident) => {
                assert_eq!(
                    obtido.$campo,
                    esperado[stringify!($campo)].as_str().unwrap(),
                    "caso '{nome}', campo '{}'",
                    stringify!($campo)
                );
            };
        }

        confere_bool!(enable_uia);
        confere_bool!(enable_mss);
        confere_bool!(enable_dxcam);
        confere_bool!(enable_overlay);
        confere_bool!(enable_audio);
        confere_bool!(enable_batch_steps);
        confere_bool!(enable_local_shortcuts);
        confere_bool!(reduced_motion);
        confere_bool!(glass_live);
        confere_bool!(use_system_prompt_append);
        confere_bool!(som_enabled);
        confere_str!(mode_default);
        confere_str!(hotkey);
        confere_i64!(max_actions);
        confere_i64!(max_internal_steps);
        confere_i64!(max_seconds);
        confere_i64!(max_batch_steps);
        confere_i64!(max_failures);
        confere_i64!(frame_ttl_seconds);
        confere_str!(capture_format);
        confere_i64!(capture_quality);
        confere_str!(capture_scope);
        confere_i64!(pre_click_warn_ms);
        confere_i64!(glide_ms);
        confere_i64!(settle_max_ms);
        confere_i64!(settle_poll_ms);
        confere_i64!(auto_resume_ms);
        confere_i64!(mouse_override_px);
        confere_bool!(new_session_per_task);
        confere_i64!(max_turns_per_session);
        confere_i64!(uia_max_ms);
        confere_i64!(uia_max_nodes);
        confere_i64!(preview_width);
        confere_bool!(enable_decisions);
        confere_bool!(enable_decisions_vision);
        confere_i64!(decisions_vision_timeout_ms);
        confere_str!(decisions_provider);
        confere_i64!(decisions_timeout_ms);
        confere_str!(agent_provider);
        confere_str!(agent_model);
        confere_str!(agent_effort);
    }

    assert_eq!(diferencas_propositais, 2);
}
