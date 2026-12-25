//! Montagem pura das seções de diagnóstico (`Controller.diagnostic_sections` do Python).

use crate::contrato::Mode;
use crate::medidas::ResumoMedidas;

/// Uma seção exibida na janela de diagnóstico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Secao {
    pub titulo: String,
    pub linhas: Vec<(String, String)>,
}

/// Dados necessários para montar as seções do diagnóstico.
#[derive(Debug, Clone, Default)]
pub struct EntradaDiagnostico<'a> {
    pub conectando: bool,
    pub ocupado: bool,
    pub conectado: bool,
    pub ultimo_passo: &'a str,
    pub modo: Mode,
    pub modelo: &'a str,
    pub provedor: &'a str,
    pub navegacao_rapida: Option<&'a str>,
    pub imagem: bool,
    pub audio_modelo: bool,
    pub microfone: bool,
    pub destaques: bool,
    pub uia: bool,
    pub captura_rapida: bool,
    pub movimento_reduzido: bool,
    pub uso_ultimo_turno: &'a [(String, String)],
    pub medidas: ResumoMedidas,
    pub atalho: &'a str,
    /// Vazia, a seção "Programa" não aparece.
    pub versao: &'a str,
    pub ultima_queda: Option<&'a str>,
}

fn sim_nao(valor: bool) -> String {
    if valor {
        "Sim".to_owned()
    } else {
        "Não".to_owned()
    }
}

fn nome_provedor(provedor: &str) -> &'static str {
    match provedor {
        "claude" => "Claude",
        "codex" => "Codex",
        _ => "Gemini",
    }
}

fn nome_modo(modo: Mode) -> &'static str {
    match modo {
        Mode::Fazer => "Fazer",
        Mode::Mostrar => "Mostrar",
        Mode::Manual => "Manual",
    }
}

fn formatar_ms_inteiro(ms: f64) -> String {
    let s = format!("{ms:.0}");
    if s == "-0" { "0".to_owned() } else { s }
}

/// Monta as seções de diagnóstico na mesma ordem, títulos e textos de `diagnostic_sections`.
/// Seções vazias não aparecem.
pub fn secoes(entrada: &EntradaDiagnostico<'_>) -> Vec<Secao> {
    let situacao = if entrada.conectando {
        "Conectando"
    } else if entrada.ocupado {
        "Trabalhando"
    } else if entrada.conectado {
        "Conectado"
    } else {
        "Desconectado"
    };

    let mut agora = vec![
        ("Situação".to_owned(), situacao.to_owned()),
        (
            "Último passo".to_owned(),
            if entrada.ultimo_passo.is_empty() {
                "Nenhum".to_owned()
            } else {
                entrada.ultimo_passo.to_owned()
            },
        ),
        ("Modo".to_owned(), nome_modo(entrada.modo).to_owned()),
        (
            "Modelo".to_owned(),
            if entrada.modelo.is_empty() {
                "Nenhum".to_owned()
            } else {
                entrada.modelo.to_owned()
            },
        ),
    ];
    if let Some(nav) = entrada.navegacao_rapida {
        agora.push(("Navegação rápida".to_owned(), nav.to_owned()));
    }

    let recursos = vec![
        ("Imagem".to_owned(), sim_nao(entrada.imagem)),
        ("Áudio no modelo".to_owned(), sim_nao(entrada.audio_modelo)),
        ("Microfone".to_owned(), sim_nao(entrada.microfone)),
        ("Destaques na tela".to_owned(), sim_nao(entrada.destaques)),
        ("Acessibilidade (UIA)".to_owned(), sim_nao(entrada.uia)),
        ("Captura rápida".to_owned(), sim_nao(entrada.captura_rapida)),
        (
            "Movimento reduzido".to_owned(),
            sim_nao(entrada.movimento_reduzido),
        ),
    ];

    let mut saida = vec![
        Secao {
            titulo: "Agora".to_owned(),
            linhas: agora,
        },
        Secao {
            titulo: "Recursos".to_owned(),
            linhas: recursos,
        },
    ];

    if !entrada.uso_ultimo_turno.is_empty() {
        let linhas: Vec<(String, String)> =
            entrada.uso_ultimo_turno.iter().take(8).cloned().collect();
        if !linhas.is_empty() {
            saida.push(Secao {
                titulo: "Uso do último turno".to_owned(),
                linhas,
            });
        }
    }

    let pname = nome_provedor(entrada.provedor);

    if !entrada.medidas.contadores.is_empty() {
        let rotas: [(&str, String); 7] = [
            ("local_hit", "Atalhos locais".to_owned()),
            ("decisions_hit", "Decisões aceitas".to_owned()),
            ("visual_clicks", "Cliques por visão".to_owned()),
            ("visual_checks", "Verificações visuais".to_owned()),
            ("decisions_expired", "Decisões fora do prazo".to_owned()),
            ("gemini_tasks", format!("Pedidos com {pname}")),
            ("gemini_calls", format!("Chamadas ao {pname}")),
        ];
        let mut linhas: Vec<(String, String)> = rotas
            .iter()
            .map(|(chave, rotulo)| {
                let valor = entrada
                    .medidas
                    .contadores
                    .iter()
                    .find(|(k, _)| k == chave)
                    .map_or(0, |(_, v)| *v);
                (rotulo.clone(), valor.to_string())
            })
            .collect();

        if let Some(motivo) = entrada.medidas.motivo_ia
            && let Some(desc) = descricao_motivo(motivo)
        {
            linhas.push((format!("Último motivo para usar {pname}"), desc.to_owned()));
        }

        saida.push(Secao {
            titulo: "Roteamento".to_owned(),
            linhas,
        });

        let outros: Vec<(String, String)> = entrada
            .medidas
            .contadores
            .iter()
            .filter(|(k, _)| !rotas.iter().any(|(rk, _)| rk == k))
            .take(10)
            .map(|(k, v)| ((*k).to_owned(), v.to_string()))
            .collect();
        if !outros.is_empty() {
            saida.push(Secao {
                titulo: "Contadores".to_owned(),
                linhas: outros,
            });
        }
    }

    if !entrada.medidas.etapas.is_empty() {
        let rotulos: [(&str, String); 15] = [
            ("vision", "Visão local".to_owned()),
            ("acp", format!("Resposta do {pname} (acp)")),
            ("session", "Preparar sessão".to_owned()),
            ("first_action", "Até a primeira ação".to_owned()),
            ("task", "Tarefa completa".to_owned()),
            ("decisions", "Decisão rápida".to_owned()),
            ("decider_vision", "Decider com imagem".to_owned()),
            ("decider_target", "Escolha do destino".to_owned()),
            ("act", "Executar ação".to_owned()),
            ("settle", "Esperar a tela".to_owned()),
            ("capture", "Capturar".to_owned()),
            ("uia", "Ler controles".to_owned()),
            ("tabs", "Janelas e abas".to_owned()),
            ("resize", "Redimensionar".to_owned()),
            ("encode", "Codificar imagem".to_owned()),
        ];

        let mut linhas = Vec::with_capacity(entrada.medidas.etapas.len());
        for (chave, rotulo) in &rotulos {
            if let Some((_, r)) = entrada.medidas.etapas.iter().find(|(k, _)| k == chave) {
                linhas.push((
                    rotulo.clone(),
                    format!(
                        "{} ms / {} ms",
                        formatar_ms_inteiro(r.mediana_ms),
                        formatar_ms_inteiro(r.p95_ms)
                    ),
                ));
            }
        }
        for (chave, r) in &entrada.medidas.etapas {
            if !rotulos.iter().any(|(rk, _)| rk == chave) {
                linhas.push((
                    (*chave).to_owned(),
                    format!(
                        "{} ms / {} ms",
                        formatar_ms_inteiro(r.mediana_ms),
                        formatar_ms_inteiro(r.p95_ms)
                    ),
                ));
            }
        }

        if !linhas.is_empty() {
            saida.insert(
                1,
                Secao {
                    titulo: "Latência (mediana / p95)".to_owned(),
                    linhas,
                },
            );
        }
    }

    let (chave_atalho, valor_atalho) = if entrada.atalho.is_empty() {
        ("Tecla global".to_owned(), "Indisponível".to_owned())
    } else {
        (
            entrada.atalho.to_owned(),
            "Abrir ou fechar o campo".to_owned(),
        )
    };
    saida.push(Secao {
        titulo: "Atalhos".to_owned(),
        linhas: vec![
            (chave_atalho, valor_atalho),
            ("Enter".to_owned(), "Enviar".to_owned()),
            ("Shift+Enter".to_owned(), "Nova linha".to_owned()),
            ("Esc".to_owned(), "Fechar ou parar".to_owned()),
            ("F1".to_owned(), "Diagnóstico".to_owned()),
        ],
    });

    if !entrada.versao.is_empty() {
        saida.push(Secao {
            titulo: "Programa".to_owned(),
            linhas: vec![
                ("Versão".to_owned(), entrada.versao.to_owned()),
                (
                    "Última queda".to_owned(),
                    entrada.ultima_queda.unwrap_or("Nenhuma").to_owned(),
                ),
            ],
        });
    }

    saida.retain(|s| !s.linhas.is_empty());
    saida
}

/// O diagnóstico em texto, para a pessoa colar numa conversa.
pub fn texto(secoes: &[Secao]) -> String {
    let mut texto = "Noclip · Diagnóstico\r\n".to_owned();
    for secao in secoes {
        texto.push_str(&format!("\r\n{}\r\n", secao.titulo));
        for (chave, valor) in &secao.linhas {
            texto.push_str(&format!("{chave}: {valor}\r\n"));
        }
    }
    texto
}

fn descricao_motivo(motivo: &str) -> Option<&'static str> {
    match motivo {
        "complex" => Some("Pedido fora dos atalhos"),
        "unavailable" => Some("Decider indisponível"),
        "uncertain" => Some("Sem decisão segura"),
        "timeout" => Some("Prazo do Decider esgotado"),
        "changed" => Some("Janela ou alvo mudou"),
        "no_target" => Some("Sem alvo identificável"),
        "privacy" => Some("Restrição de captura"),
        "loading" => Some("Resultados ainda não identificados"),
        "voice" => Some("Pedido por voz"),
        "followup" => Some("Continuação da conversa"),
        "show" => Some("Modo Mostrar"),
        _ => None,
    }
}
