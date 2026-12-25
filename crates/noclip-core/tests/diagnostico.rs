#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::{
    contrato::Mode,
    diagnostico::{EntradaDiagnostico, secoes, texto},
    medidas::{MAX_AMOSTRAS_POR_ETAPA, Medidas, arredondar_3},
};

#[test]
fn programa_mostra_versao_e_queda_e_tudo_vira_texto() {
    let mut entrada = EntradaDiagnostico {
        versao: "1.2.3",
        ..Default::default()
    };
    let s = secoes(&entrada);
    let ultima = s.last().unwrap();
    assert_eq!(ultima.titulo, "Programa");
    assert_eq!(ultima.linhas[0], ("Versão".into(), "1.2.3".into()));
    assert_eq!(ultima.linhas[1], ("Última queda".into(), "Nenhuma".into()));

    entrada.ultima_queda = Some("24/12/2026 15:04, x.rs:7");
    let t = texto(&secoes(&entrada));
    assert!(t.starts_with("Noclip · Diagnóstico\r\n\r\nAgora\r\nSituação: Desconectado\r\n"));
    assert!(t.ends_with(
        "\r\n\r\nPrograma\r\nVersão: 1.2.3\r\nÚltima queda: 24/12/2026 15:04, x.rs:7\r\n"
    ));
}

#[test]
fn secoes_padrao_desconectado_sem_vazias() {
    let entrada = EntradaDiagnostico {
        provedor: "gemini",
        atalho: "Ctrl+Alt+M",
        ..Default::default()
    };
    let s = secoes(&entrada);
    let titulos: Vec<&str> = s.iter().map(|x| x.titulo.as_str()).collect();
    assert_eq!(titulos, vec!["Agora", "Recursos", "Atalhos"]);
    assert_eq!(s[0].linhas[0], ("Situação".into(), "Desconectado".into()));
    assert_eq!(s[0].linhas[1], ("Último passo".into(), "Nenhum".into()));
    assert_eq!(s[0].linhas[2], ("Modo".into(), "Fazer".into()));
    assert_eq!(s[0].linhas[3], ("Modelo".into(), "Nenhum".into()));
    assert_eq!(
        s[2].linhas[0],
        ("Ctrl+Alt+M".into(), "Abrir ou fechar o campo".into())
    );
    assert_eq!(s[2].linhas[4], ("F1".into(), "Diagnóstico".into()));
    assert!(s.iter().all(|sec| !sec.linhas.is_empty()));
}

#[test]
fn secoes_completas_com_latencia_roteamento_contadores_e_uso() {
    let m = Medidas::new();
    m.record("capture", 12.4);
    m.record("capture", 12.6); // mediana 12.5 -> 12 (meio para o par)
    m.record("custom_stage", 3.5); // 3.5 -> 4 (meio para o par)
    m.record("acp", 100.5); // 100.5 -> 100 (meio para o par)
    m.inc("local_hit", 3);
    m.inc("gemini_calls", 2);
    m.inc("extra_counter", 7);
    m.motivo_ia("complex");

    let uso: Vec<(String, String)> = (0..10)
        .map(|i| (format!("k{i}"), format!("v{i}")))
        .collect();

    let entrada = EntradaDiagnostico {
        conectando: false,
        ocupado: true,
        conectado: true,
        ultimo_passo: "Clicando no botão",
        modo: Mode::Mostrar,
        modelo: "claude-sonnet",
        provedor: "claude",
        navegacao_rapida: Some("Ativa"),
        imagem: true,
        audio_modelo: true,
        microfone: false,
        destaques: true,
        uia: true,
        captura_rapida: false,
        movimento_reduzido: true,
        uso_ultimo_turno: &uso,
        medidas: m.resumo(),
        atalho: "",
        ..Default::default()
    };

    let s = secoes(&entrada);
    let titulos: Vec<&str> = s.iter().map(|x| x.titulo.as_str()).collect();
    assert_eq!(
        titulos,
        vec![
            "Agora",
            "Latência (mediana / p95)",
            "Recursos",
            "Uso do último turno",
            "Roteamento",
            "Contadores",
            "Atalhos",
        ]
    );

    assert_eq!(s[0].linhas[0], ("Situação".into(), "Trabalhando".into()));
    assert_eq!(s[0].linhas[2], ("Modo".into(), "Mostrar".into()));
    assert_eq!(s[0].linhas[4], ("Navegação rápida".into(), "Ativa".into()));

    // Latência: rótulos conhecidos primeiro na ordem fixa, depois extras na ordem de inserção.
    assert_eq!(
        s[1].linhas,
        vec![
            ("Resposta do Claude (acp)".into(), "100 ms / 100 ms".into()),
            ("Capturar".into(), "12 ms / 13 ms".into()),
            ("custom_stage".into(), "4 ms / 4 ms".into()),
        ]
    );

    // Uso limitado a 8 linhas.
    assert_eq!(s[3].linhas.len(), 8);

    // Roteamento com nome do provedor "Claude" e motivo.
    assert_eq!(s[4].linhas[0], ("Atalhos locais".into(), "3".into()));
    assert_eq!(s[4].linhas[5], ("Pedidos com Claude".into(), "0".into()));
    assert_eq!(s[4].linhas[6], ("Chamadas ao Claude".into(), "2".into()));
    assert_eq!(
        s[4].linhas[7],
        (
            "Último motivo para usar Claude".into(),
            "Pedido fora dos atalhos".into()
        )
    );

    // Contadores extras fora das rotas.
    assert_eq!(s[5].linhas, vec![("extra_counter".into(), "7".into())]);

    // Atalho indisponível.
    assert_eq!(
        s[6].linhas[0],
        ("Tecla global".into(), "Indisponível".into())
    );
}

#[test]
fn arredondamento_meio_para_o_par() {
    // Em IEEE 754: 0.0005 > 5e-4 (-> 0.001) e 1.0005 < 1.0005 (-> 1.0), igual ao Python round(x, 3).
    assert_eq!(arredondar_3(0.0005), 0.001);
    assert_eq!(arredondar_3(1.0005), 1.0);
    assert_eq!(arredondar_3(0.0015), 0.002);
    assert_eq!(arredondar_3(2.675), 2.675);
    assert_eq!(format!("{:.0}", 0.5_f64), "0");
    assert_eq!(format!("{:.0}", 1.5_f64), "2");
    assert_eq!(format!("{:.0}", 2.5_f64), "2");
    assert_eq!(format!("{:.0}", 3.5_f64), "4");
}

#[test]
fn janela_deslizante_4096_amostras() {
    let m = Medidas::new();
    for i in 1..=(MAX_AMOSTRAS_POR_ETAPA + 50) {
        m.record("capture", i as f64);
    }
    let r = m.resumo();
    assert_eq!(r.etapas[0].1.contagem, MAX_AMOSTRAS_POR_ETAPA);
}
