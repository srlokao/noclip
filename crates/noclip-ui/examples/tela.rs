//! Demonstração das vistas da cápsula. Sem argumentos, percorre todas em laço (e espera
//! enquanto o ponteiro estiver em cima). Fecha no Parar, no "Sair" do menu, no botão direito ou
//! com `--segundos N`. `--vista NOME[:VARIANTE]` fica parada numa vista e `--transicao DE,PARA`
//! mostra uma troca só.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{cell::RefCell, process::ExitCode, rc::Rc, time::Instant};

use noclip_core::{
    capsula::{AgenteVisto, Area, Machine, is_entry_view},
    contrato::{DoneKind, Icon, Phase, View},
};
use noclip_ui::janela::{Capsula, EstadoCapsula, EventoCampo, OpcoesCapsula, Ponteiro};
use windows::Win32::{
    Graphics::Dwm::DwmFlush,
    System::{
        ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
        },
        Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources, Sleep},
        WindowsProgramming::QueryProcessCycleTime,
    },
    UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
};

const ROTEIRO: &[&str] = &[
    "desconectado",
    "escolher:primeira",
    "parado",
    "parado:desperto",
    "agente",
    "agente:longo",
    "entrada",
    "entrada:3linhas",
    "menu",
    "dados",
    "escolher",
    "trabalhando",
    "trabalhando:longo",
    "trabalhando:agindo",
    "trabalhando:pausado",
    "trabalhando:desperto",
    "ouvindo",
    "confirmar",
    "confirmar:longo",
    "confirmar:lixeira",
    "assumir",
    "pronto",
    "pronto:desperto",
    "pronto:longo",
    "erro",
    "erro:tentar",
    "erro:longo",
    "pergunta",
];
const PASSO_S: f64 = 2.6;
const TICK_MS: u32 = 40;

#[derive(Default)]
struct ConfigExemplo {
    segundos: Option<f64>,
    reduzido: bool,
    em_prints: bool,
    dpi_forcado: Option<u32>,
    posicao: Option<(i32, i32)>,
    vista: Option<String>,
    campo: Option<String>,
    transicao: Option<(String, String)>,
    medir: bool,
    testar_mola_travada: bool,
    /// Quantas trocas de vista fazer em seguida, para medir tempo e memória.
    estresse: Option<usize>,
}

fn ler_args() -> ConfigExemplo {
    let mut cfg = ConfigExemplo::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--segundos" => {
                cfg.segundos = args
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .map(|v| v.max(0.1));
            }
            "--reduzido" => cfg.reduzido = true,
            "--em-prints" => cfg.em_prints = true,
            "--medir" => cfg.medir = true,
            "--testar-mola-travada" => cfg.testar_mola_travada = true,
            "--estresse" => cfg.estresse = args.next().and_then(|s| s.parse().ok()),
            "--escala" => {
                cfg.dpi_forcado = args
                    .next()
                    .and_then(|s| s.parse::<u32>().ok())
                    .map(|pct| 96 * pct / 100);
            }
            "--pos" => {
                cfg.posicao = args.next().and_then(|s| {
                    let (x, y) = s.split_once(',')?;
                    Some((x.parse().ok()?, y.parse().ok()?))
                });
            }
            "--vista" => cfg.vista = args.next(),
            "--campo" => cfg.campo = args.next(),
            "--transicao" => {
                cfg.transicao = args
                    .next()
                    .and_then(|s| s.split_once(',').map(|(a, b)| (a.into(), b.into())));
            }
            _ => {}
        }
    }
    cfg
}

/// Nível de voz de demonstração.
fn nivel(i: u32) -> f32 {
    let t = i as f32;
    (0.45 + 0.4 * (t * 0.55).sin() * (t * 0.17).cos()).clamp(0.05, 1.0)
}

/// Leva a `Machine` ao estado `nome[:variante]`.
fn aplicar(m: &mut Machine, estado: &str) {
    let (nome, variante) = estado.split_once(':').unwrap_or((estado, ""));
    m.connected = nome != "desconectado";
    m.hint = "Ctrl+Alt+M".into();
    m.lines = 1;
    m.draft = false;
    m.audio = true;
    m.agente = None;
    m.paused = false;
    m.retry = false;
    m.primeira_vez = false;
    m.hover = None;
    m.stop();
    let longo = variante == "longo";
    match nome {
        "desconectado" => {
            m.login = Some("Entrar com Google".into());
            m.idle();
        }
        "parado" => {
            m.idle();
            if variante == "desperto" {
                m.hover = Some(Area::Bar);
            }
        }
        "entrada" => {
            m.open_entry();
            if variante == "3linhas" {
                m.lines = 3;
                m.draft = true;
            }
        }
        "menu" => {
            m.startup = true;
            m.show(View::Menu);
        }
        "dados" => m.show(View::Dados),
        "escolher" => {
            m.primeira_vez = variante == "primeira";
            m.show(View::Escolher);
        }
        "ouvindo" => {
            m.listen();
            for i in 0..28 {
                m.push_level(nivel(i));
            }
            m.elapsed = 7.0;
        }
        "confirmar" => match variante {
            "longo" => m.confirm(
                "Posso enviar este e-mail para a equipe?",
                "Assunto: relatório da semana. Vai com dois anexos, a planilha de horas e o resumo \
                 das entregas, para as cinco pessoas da lista do projeto.",
                "Enviar",
                Icon::Enviar,
            ),
            "lixeira" => m.confirm(
                "Apagar 3 arquivos?",
                "Eles vão para a Lixeira.",
                "Apagar",
                Icon::Lixeira,
            ),
            _ => m.confirm("Posso enviar o e-mail?", "", "Enviar", Icon::Enviar),
        },
        "assumir" => m.handoff("Faça o login no site e clique em Continuar quando terminar."),
        "pronto" => {
            m.finish(
            DoneKind::Done,
            if longo {
                "Encontrei três voos para sexta-feira. O mais barato sai às 7h20 e chega às 9h05, \
                 sem escalas. Os outros dois saem à tarde e custam um pouco mais."
            } else {
                "O lo-fi já está tocando"
            },
        );
            if variante == "desperto" {
                m.hover = Some(Area::Bar);
            }
        }
        "erro" => {
            m.finish(
                DoneKind::Error,
                if longo {
                    "Não consegui abrir o site: a conexão caiu duas vezes durante o carregamento. \
                 Confira a internet e peça de novo."
                } else {
                    "Não consegui abrir o site"
                },
            );
            m.retry = matches!(variante, "tentar" | "longo");
        }
        "agente" => {
            let (texto, icone) = match variante {
                "longo" => (
                    "Claude: rodando os testes da loja depois de corrigir o total do carrinho",
                    Icon::Buscar,
                ),
                _ => ("Claude: editando conta.py", Icon::Lapis),
            };
            m.agente = Some(AgenteVisto {
                texto: texto.into(),
                icone,
            });
            m.idle();
        }
        "pergunta" => m.finish(DoneKind::Ask, "Qual dos dois arquivos devo enviar?"),
        _ => {
            let (texto, icone, fase) = match variante {
                "longo" => (
                    "Lendo a página para achar o primeiro resultado da busca",
                    Icon::Olho,
                    Phase::Pensando,
                ),
                "agindo" => ("Clicando no vídeo escolhido", Icon::Mouse, Phase::Agindo),
                _ => (
                    "Pesquisando lo-fi no YouTube",
                    Icon::Buscar,
                    Phase::Pensando,
                ),
            };
            m.busy = true;
            if m.view == View::Trabalhando {
                m.activity(texto, Some(icone), Some(fase));
            } else {
                m.working(texto, Some(icone), fase);
            }
            m.paused = variante == "pausado";
            if variante == "desperto" {
                m.hover = Some(Area::Bar);
            }
        }
    }
}

fn ler_memoria_e_gdi() -> (usize, usize, u32) {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: consulta uso de memória e objetos GDI do próprio processo.
    unsafe {
        let proc = GetCurrentProcess();
        let ok = K32GetProcessMemoryInfo(
            proc,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        );
        let gdi = GetGuiResources(proc, GR_GDIOBJECTS);
        if ok.as_bool() {
            (pmc.WorkingSetSize, pmc.PrivateUsage, gdi)
        } else {
            (0, 0, gdi)
        }
    }
}

fn ler_ciclos_processo() -> u64 {
    let mut ciclos = 0u64;
    // SAFETY: consulta contador de ciclos do próprio processo.
    unsafe {
        let _ = QueryProcessCycleTime(GetCurrentProcess(), &mut ciclos);
    }
    ciclos
}

/// Muda a `Machine` e só então atualiza a cápsula, sem nada emprestado.
fn mudar(estado: &EstadoCapsula, maquina: &RefCell<Machine>, f: impl FnOnce(&mut Machine)) {
    let copia = {
        let mut m = maquina.borrow_mut();
        f(&mut m);
        m.clone()
    };
    estado.atualizar(&copia);
}

fn enviar_pedido(estado: &EstadoCapsula, maquina: &RefCell<Machine>) {
    let texto = estado.texto_do_campo();
    let limpo = texto.trim();
    if limpo.is_empty() {
        return;
    }
    let pedido = limpo.to_owned();
    estado.limpar_campo();
    mudar(estado, maquina, |m| {
        m.busy = true;
        m.working(pedido, Some(Icon::Buscar), Phase::Pensando);
    });
}

fn ao_ponteiro(
    estado: &EstadoCapsula,
    maquina: &RefCell<Machine>,
    ponteiro: Ponteiro,
    modo_automatico: bool,
) {
    match ponteiro {
        Ponteiro::Sobre(a) => mudar(estado, maquina, |m| m.hover = a),
        Ponteiro::Apertou(a) => mudar(estado, maquina, |m| m.press = Some(a)),
        Ponteiro::Soltou(_) => mudar(estado, maquina, |m| m.press = None),
        Ponteiro::Clicou(Area::Stop | Area::Quit) | Ponteiro::BotaoDireito => estado.encerrar(),
        Ponteiro::Clicou(Area::Bar)
            if !modo_automatico && maquina.borrow().view == View::Parado =>
        {
            mudar(estado, maquina, |m| m.open_entry());
            estado.pedir_foco();
        }
        Ponteiro::Clicou(Area::Send) if is_entry_view(maquina.borrow().view) => {
            enviar_pedido(estado, maquina);
        }
        Ponteiro::Clicou(Area::Close) => {
            estado.devolver_foco();
            mudar(estado, maquina, |m| m.idle());
        }
        Ponteiro::Clicou(a) => mudar(estado, maquina, |m| match a {
            Area::Pause => m.paused = !m.paused,
            Area::More => m.show(View::Menu),
            Area::Mode(modo) => m.mode = modo,
            Area::Motion => m.reduced = !m.reduced,
            _ => {}
        }),
    }
}

fn ao_campo(estado: &EstadoCapsula, maquina: &RefCell<Machine>, evento: EventoCampo) {
    match evento {
        EventoCampo::Mudou { rascunho, linhas } => mudar(estado, maquina, |m| {
            m.draft = rascunho;
            m.lines = linhas;
        }),
        EventoCampo::Enviar => enviar_pedido(estado, maquina),
        EventoCampo::Escape => {
            estado.devolver_foco();
            mudar(estado, maquina, |m| m.idle());
        }
        EventoCampo::Diagnostico => {}
    }
}

fn main() -> ExitCode {
    let t0 = Instant::now();
    // SAFETY: ativa DPI por monitor v2 antes de criar qualquer janela.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let cfg = ler_args();
    let modo_automatico = cfg.vista.is_some()
        || cfg.campo.is_some()
        || cfg.transicao.is_some()
        || cfg.estresse.is_some()
        || cfg.medir
        || cfg.testar_mola_travada;
    let primeiro = match (&cfg.vista, &cfg.transicao) {
        (Some(v), _) => v.clone(),
        (None, Some((de, _))) => de.clone(),
        _ if cfg.campo.is_some() => "entrada".into(),
        _ if cfg.testar_mola_travada => "trabalhando".into(),
        _ => ROTEIRO[0].into(),
    };
    let mut inicial = OpcoesCapsula::default().maquina;
    inicial.reduced = cfg.reduzido;
    aplicar(&mut inicial, &primeiro);

    let Ok(capsula) = Capsula::criar_com_opcoes(OpcoesCapsula {
        dpi_forcado: cfg.dpi_forcado,
        posicao_inicial: cfg.posicao,
        maquina: inicial.clone(),
        ..OpcoesCapsula::default()
    }) else {
        eprintln!("Não foi possível criar a cápsula.");
        return ExitCode::from(1);
    };
    let maquina = Rc::new(RefCell::new(inicial));
    let m_ponteiro = Rc::clone(&maquina);
    capsula.ao_ponteiro(move |estado, p| ao_ponteiro(estado, &m_ponteiro, p, modo_automatico));
    let m_campo = Rc::clone(&maquina);
    capsula.ao_campo(move |estado, ev| ao_campo(estado, &m_campo, ev));

    capsula.mostrar();
    if let Some(texto) = &cfg.campo {
        // Sem pedir foco: só preenche o campo para fotos e inspeção.
        capsula.definir_texto_do_campo(&texto.replace("\\n", "\n"));
    }
    let ms_visivel = t0.elapsed().as_secs_f64() * 1000.0;
    // SAFETY: aguarda o primeiro frame composto pelo DWM.
    unsafe {
        let _ = DwmFlush();
    }

    if cfg.medir {
        let g = capsula.geometria();
        println!(
            "READY visivel_ms={:.2} flush_ms={:.2} entrada=({},{},{},{}) desenho=({},{},{},{})",
            ms_visivel,
            t0.elapsed().as_secs_f64() * 1000.0,
            g.entrada.x,
            g.entrada.y,
            g.entrada.largura,
            g.entrada.altura,
            g.desenho.x,
            g.desenho.y,
            g.desenho.largura,
            g.desenho.altura,
        );
    }

    if let Some(trocas) = cfg.estresse {
        let mut feitas = 0usize;
        let mut base = None;
        let mut tempos_ms = Vec::<(f64, &str)>::new();
        capsula.iniciar_timer(10, move |estado| {
            // Uma volta de aquecimento antes da linha de base; 5 trocas por tique, para o
            // compositor confirmar entre os turnos.
            if base.is_none() {
                for nome in ROTEIRO {
                    mudar(estado, &maquina, |m| aplicar(m, nome));
                }
                base = Some(ler_memoria_e_gdi());
                return;
            }
            for _ in 0..5 {
                let nome = ROTEIRO[feitas % ROTEIRO.len()];
                let t = Instant::now();
                mudar(estado, &maquina, |m| aplicar(m, nome));
                tempos_ms.push((t.elapsed().as_secs_f64() * 1000.0, nome));
                feitas += 1;
            }
            if feitas >= trocas {
                let (ws0, priv0, gdi0) = base.unwrap_or((0, 0, 0));
                let (ws1, priv1, gdi1) = ler_memoria_e_gdi();
                println!(
                    "ESTRESSE trocas={feitas} ws0={ws0} priv0={priv0} gdi0={gdi0} ws1={ws1} priv1={priv1} \
                     gdi1={gdi1} delta_priv={} delta_gdi={}",
                    priv1 as isize - priv0 as isize,
                    gdi1 as isize - gdi0 as isize
                );
                tempos_ms.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (pior, qual) = tempos_ms[tempos_ms.len() - 1];
                println!(
                    "TROCA_MS mediana={:.2} p95={:.2} pior={pior:.2} ({qual})",
                    tempos_ms[tempos_ms.len() / 2].0,
                    tempos_ms[tempos_ms.len() * 95 / 100].0,
                );
                estado.encerrar();
            }
        });
        capsula.executar_laco();
        return ExitCode::SUCCESS;
    }

    let inicio = Instant::now();
    let mut anterior = 0.0f64;
    let mut no_passo = 0.0f64;
    let mut passo = 0usize;
    let mut medicao = None::<(Instant, u64)>;
    let mut capturavel = false;
    let mut fase = 0u8;
    let mut amostra = 28u32;

    capsula.iniciar_timer(TICK_MS, move |estado| {
        let agora = inicio.elapsed().as_secs_f64();
        let delta = agora - anterior;
        anterior = agora;

        if cfg.em_prints && !capturavel {
            capturavel = true;
            estado.definir_excluir_captura(false);
        }
        if cfg.medir && medicao.is_none() && agora >= 0.35 {
            medicao = Some((Instant::now(), ler_ciclos_processo()));
        }

        if cfg.testar_mola_travada {
            if fase == 0 && agora >= 0.25 {
                fase = 1;
                mudar(estado, &maquina, |m| aplicar(m, "confirmar:longo"));
                println!("MOLA_DISPARADA t_ms={:.1}", agora * 1000.0);
            } else if fase == 1 && agora >= 0.30 {
                fase = 2;
                println!(
                    "SLEEP_INICIO t_ms={:.1}",
                    inicio.elapsed().as_secs_f64() * 1000.0
                );
                // SAFETY: bloqueia a thread da UI de propósito para provar que o compositor continua.
                unsafe { Sleep(700) };
                println!(
                    "SLEEP_FIM t_ms={:.1}",
                    inicio.elapsed().as_secs_f64() * 1000.0
                );
            }
        } else if let Some((_, para)) = &cfg.transicao {
            if fase == 0 && agora >= 0.8 {
                fase = 1;
                println!("TRANSICAO t_ms={:.1}", agora * 1000.0);
                mudar(estado, &maquina, |m| aplicar(m, para));
            }
        } else if cfg.vista.is_none()
            && cfg.campo.is_none()
            && maquina.borrow().hover.is_none()
            && !estado.campo_com_foco()
            && estado.texto_do_campo().is_empty()
        {
            no_passo += delta;
            if no_passo >= PASSO_S {
                no_passo = 0.0;
                passo = (passo + 1) % ROTEIRO.len();
                mudar(estado, &maquina, |m| aplicar(m, ROTEIRO[passo]));
            }
        }

        // A voz varia a cada dois tiques; em `--em-prints` fica parada, para comparar.
        if !cfg.em_prints && maquina.borrow().view == View::Ouvindo {
            amostra += 1;
            if amostra.is_multiple_of(2) {
                mudar(estado, &maquina, |m| {
                    m.push_level(nivel(amostra / 2));
                    m.elapsed += TICK_MS as f32 * 2.0 / 1000.0;
                });
            }
        }

        if cfg.segundos.is_some_and(|lim| agora >= lim) {
            if cfg.medir {
                let (ws, priv_b, gdi) = ler_memoria_e_gdi();
                let (dt_s, ciclos) = medicao.map_or((0.0, 0), |(t, c)| {
                    (
                        t.elapsed().as_secs_f64(),
                        ler_ciclos_processo().saturating_sub(c),
                    )
                });
                println!(
                    "METRIC ws_bytes={ws} priv_bytes={priv_b} gdi_objs={gdi} cyc_dt_s={dt_s:.4} \
                     proc_cycles={ciclos}"
                );
            }
            estado.encerrar();
        }
    });

    capsula.executar_laco();
    ExitCode::SUCCESS
}
