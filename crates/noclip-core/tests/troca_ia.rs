#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::{config::Config, contrato::Provedor};

#[test]
fn trocar_a_ia_mexe_so_nela_e_nao_estraga_arquivo_ilegivel() {
    let pasta = std::env::temp_dir().join(format!("noclip_troca_ia_{}", std::process::id()));
    std::fs::create_dir_all(&pasta).unwrap();
    let arquivo = pasta.join("config.json");
    assert!(!Config::ia_escolhida(&arquivo));

    Config::trocar_ia(&arquivo, Provedor::Codex).unwrap();
    assert!(Config::ia_escolhida(&arquivo));
    assert_eq!(Config::carregar(&arquivo).agent_provider, "codex");

    std::fs::write(
        &arquivo,
        r#"{"agent_provider":"claude","agent_model":"claude-sonnet-5-6","agent_effort":"low","hotkey":"ctrl+alt+j","futura":[1]}"#,
    )
    .unwrap();
    Config::trocar_ia(&arquivo, Provedor::Gemini).unwrap();
    let cfg = Config::carregar(&arquivo);
    assert_eq!(cfg.agent_provider, "gemini");
    assert_eq!(cfg.agent_model, "");
    assert_eq!(cfg.agent_effort, "");
    assert_eq!(cfg.hotkey, "ctrl+alt+j");
    assert!(cfg.desconhecidas().contains_key("futura"));

    std::fs::write(&arquivo, "{quebrado").unwrap();
    assert!(!Config::ia_escolhida(&arquivo));
    assert!(Config::trocar_ia(&arquivo, Provedor::Claude).is_err());
    assert_eq!(std::fs::read_to_string(&arquivo).unwrap(), "{quebrado");
    std::fs::remove_dir_all(&pasta).unwrap();
}
