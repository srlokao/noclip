//! Um trabalho com o agente de verdade: `provar_agente claude|codex <pasta> <pedido> [publicar] [continuar]`.
//! Gasta a cota da conta. Mostra os avisos na ordem em que a cápsula os recebe.
use noclip_core::{
    agente::{Agente, Agentes, AvisoAgente, PedidoAgente, montar_texto},
    contrato::Event,
};
use noclip_win::agente::{Central, OpcoesAgentes};
use std::{env, sync::mpsc, time::Instant};

fn main() -> Result<(), String> {
    let a: Vec<_> = env::args().skip(1).collect();
    let [quem, pasta, tarefa, ..] = a.as_slice() else {
        return Err("uso: provar_agente claude|codex <pasta> <pedido>".into());
    };
    let quem = Agente::de_nome(quem).ok_or("agente desconhecido")?;
    let tem = |s: &str| a.iter().skip(3).any(|x| x == s);
    let pasta = std::fs::canonicalize(pasta).map_err(|e| e.to_string())?;
    let pasta = pasta.to_string_lossy().trim_start_matches(r"\\?\").into();
    let dados = env::temp_dir().join("noclip-provar-agente");
    let (tx, rx) = mpsc::channel();
    let mut central = Central::nova(
        OpcoesAgentes::reais(dados, None),
        Box::new(move |e| drop(tx.send(e))),
    );
    let inicio = Instant::now();
    central.iniciar(PedidoAgente {
        quem,
        pasta,
        texto: montar_texto(tarefa, tarefa, tem("publicar")),
        publicar: tem("publicar"),
        continuar: tem("continuar"),
    })?;
    for ev in rx {
        println!("{:.1}s {ev:?}", inicio.elapsed().as_secs_f32());
        if !matches!(ev, Event::Agente(AvisoAgente::Andando { .. })) {
            break;
        }
    }
    println!("{}", central.resumo());
    Ok(())
}
