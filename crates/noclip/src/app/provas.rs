//! A casca inteira ligada a uma IA, um PC e um microfone de mentira. Nada aqui usa mouse, teclado,
//! foco, internet, microfone ou os dados da pessoa; a cápsula aparece por menos de dois segundos.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    process::Command as Processo,
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use noclip_core::{
    cancelamento::Cancelamento,
    capsula::{Area, Field},
    config::Config,
    contrato::{
        Area as Regiao, Axis, Check, Click, Clock, Connection, DiagError, Event, FocusInfo, Frame,
        Hands, Mode, Model, ModelError, Phase, Picture, PointInfo, Provedor, Rect, Screen, TabInfo,
        Turn, UIElement, View, WindowInfo,
    },
    estado::Estado,
};
use noclip_win::{
    agente::OpcoesAgentes,
    atalho::ID_ATALHO_PADRAO,
    entrada::Passagem,
    inspecao::{AFINIDADE_EXCLUIR_CAPTURA, afinidade_captura, enviar_atalho, janela_visivel},
    sistema,
    trabalhador::{Conexao, Corpo},
    voz::{AparelhoVoz, Espera, VoiceRecorder},
};

use super::{
    ARQUIVO_QUEDA, App, Casca, Comeco, Fora, Ligacoes, MAX_VOICE_DURATION, Montagem, Saida,
    Situacao, travar,
};

const PRAZO: Duration = Duration::from_secs(5);
/// As provas criam cápsulas e uma delas mede tempo: rodam uma de cada vez.
static UMA_CAPSULA: Mutex<()> = Mutex::new(());

fn exclusivo() -> MutexGuard<'static, ()> {
    UMA_CAPSULA.lock().unwrap_or_else(PoisonError::into_inner)
}

// --------------------------------------------------------------------------- o PC de mentira

const TELA: Rect = Rect {
    left: 0,
    top: 0,
    right: 64,
    bottom: 64,
};

struct Nada;

fn janela() -> WindowInfo {
    WindowInfo {
        id: 1,
        hwnd: 1,
        pid: 1,
        title: String::new(),
        app: "notepad.exe".into(),
        minimized: false,
        active: true,
        rect: Some(TELA),
        elevated: false,
    }
}

fn foto() -> Picture {
    Picture {
        mime: "image/jpeg",
        bytes: vec![1],
    }
}

impl Screen for Nada {
    fn monitor_rect(&mut self, _: Option<isize>) -> Result<Rect, DiagError> {
        Ok(TELA)
    }
    fn frame_rect(&mut self, _: isize) -> Option<Rect> {
        Some(TELA)
    }
    fn owner(&mut self, _: isize) -> Option<isize> {
        None
    }
    fn popups(&mut self, _: isize) -> Vec<isize> {
        Vec::new()
    }
    fn over_own_ui(&mut self, _: i32, _: i32) -> bool {
        false
    }
    fn grab(&mut self, _: Rect) -> Result<Frame, DiagError> {
        Ok(Frame {
            width: 64,
            height: 64,
            bgrx: vec![7; 64 * 64 * 4],
        })
    }
    fn mark(&mut self) -> u64 {
        1
    }
    fn changed_since(&mut self, _: u64, _: Rect) -> Option<bool> {
        Some(true)
    }
    fn picture(&mut self, _: &Frame, _: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(foto())
    }
    fn small_picture(&mut self, _: &Frame, _: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(foto())
    }
    fn zoom(&mut self, _: &Frame, _: Regiao) -> Result<(Picture, Rect), DiagError> {
        Ok((foto(), TELA))
    }
    fn foreground(&mut self) -> Option<WindowInfo> {
        Some(janela())
    }
    fn windows(&mut self) -> Vec<WindowInfo> {
        vec![janela()]
    }
    fn window(&mut self, id: u32) -> Option<WindowInfo> {
        (id == 1).then(janela)
    }
    fn window_at(&mut self, _: i32, _: i32) -> Option<WindowInfo> {
        Some(janela())
    }
    fn focus(&mut self, _: isize) -> bool {
        true
    }
    fn tabs(&mut self, _: bool) -> Vec<TabInfo> {
        Vec::new()
    }
    fn select_tab(&mut self, _: u32) -> bool {
        true
    }
    fn tab_point(&mut self, _: u32) -> Option<(i32, i32)> {
        None
    }
    fn app_names(&mut self, _: Duration) -> Vec<String> {
        Vec::new()
    }
    fn find_app(&mut self, _: &str) -> Option<String> {
        None
    }
    fn open_app(&mut self, _: &str) -> Option<String> {
        None
    }
    fn open_url(&mut self, _: &str) -> bool {
        false
    }
    fn elements(&mut self, _: isize, _: Rect, _: &[isize]) -> Vec<UIElement> {
        Vec::new()
    }
    fn verify(&mut self, _: u32, _: isize, _: Rect) -> Option<UIElement> {
        None
    }
    fn at_point(&mut self, _: i32, _: i32) -> PointInfo {
        PointInfo::default()
    }
    fn focused(&mut self, _: Option<isize>) -> FocusInfo {
        FocusInfo::default()
    }
    fn password_seen(&mut self) -> bool {
        false
    }
}

/// Só conta os cliques: nenhuma entrada de verdade sai daqui.
struct Maos(Arc<AtomicUsize>);

impl Hands for Maos {
    fn click(
        &mut self,
        _: (i32, i32),
        _: Click,
        _: u32,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        check()?;
        if let Some(antes) = before {
            antes()?;
        }
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn drag(
        &mut self,
        _: (i32, i32),
        _: (i32, i32),
        _: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        check()
    }
    fn scroll(
        &mut self,
        _: (i32, i32),
        _: i32,
        _: Axis,
        _: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError> {
        check()
    }
    fn type_text(&mut self, _: &str, _: bool, _: bool, check: Check<'_>) -> Result<(), DiagError> {
        check()
    }
    fn press_key(&mut self, _: &str, check: Check<'_>) -> Result<(), DiagError> {
        check()
    }
    fn press_hotkey(&mut self, _: &str, check: Check<'_>) -> Result<(), DiagError> {
        check()
    }
    fn watch(&mut self, _: bool) {}
    fn arm(&mut self, _: bool) {}
    fn idle_for(&mut self) -> Option<Duration> {
        Some(Duration::from_secs(10))
    }
    fn point_out(&mut self, _: Rect, _: Option<Rect>, _: Option<(i32, i32)>, _: &str) {}
    fn hide_cursor(&mut self) {}
    fn clear(&mut self) {}
}

struct RelogioDeParede(Instant);

impl Clock for RelogioDeParede {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&self, tempo: Duration, cancel: &Cancelamento) -> bool {
        cancel.esperar(tempo)
    }
}

// --------------------------------------------------------------------------- a IA de mentira

/// Recebe o número do quadro, os bytes do áudio e o cancelamento; devolve o JSON da ação.
type Resposta =
    Arc<dyn Fn(&str, Option<&[u8]>, &Cancelamento) -> Result<String, ModelError> + Send + Sync>;

struct Ia(Resposta);

impl Model for Ia {
    fn label(&self) -> &str {
        "IA de mentira"
    }
    fn accepts_audio(&self) -> bool {
        true
    }
    fn alive(&self) -> bool {
        true
    }
    fn warm(&mut self) {}
    fn begin_task(&mut self, _: &Cancelamento) -> Result<(), ModelError> {
        Ok(())
    }
    fn turns(&self) -> u32 {
        0
    }
    fn ask(&mut self, turno: Turn<'_>, c: &Cancelamento) -> Result<String, ModelError> {
        let resto = turno.prompt.rsplit("\"frame_id\":\"").next().unwrap();
        let quadro = resto.split('"').next().unwrap();
        (self.0)(quadro, turno.audio.map(|a| a.como_bytes()), c)
    }
    fn last_usage(&self) -> &[(&'static str, u64)] {
        &[]
    }
}

struct ConexaoFalsa(Resposta);

impl Conexao for ConexaoFalsa {
    fn localizar(&mut self, _: &Cancelamento) -> Option<PathBuf> {
        Some(PathBuf::from("ia-de-mentira.exe"))
    }
    fn falta(&self) -> (String, bool) {
        (String::new(), false)
    }
    fn baixar(&mut self, _: &mut dyn FnMut(&str), _: &Cancelamento) -> Result<PathBuf, String> {
        Err(String::new())
    }
    fn conectar(
        &mut self,
        _: &Path,
        _: bool,
        _: &mut dyn FnMut(&str),
        _: &Cancelamento,
    ) -> Result<Box<dyn Model>, ModelError> {
        Ok(Box::new(Ia(Arc::clone(&self.0))))
    }
}

fn pronto(quadro: &str) -> Result<String, ModelError> {
    Ok(format!(
        r#"{{"frame_id":"{quadro}","action":"done","reason":"Feito."}}"#
    ))
}

/// Uma IA que pensa até a pessoa cancelar.
fn pensando() -> Resposta {
    Arc::new(|_, _, c| {
        while c.esperar(Duration::from_secs(1)) {}
        Err(ModelError::Cancelled)
    })
}

// --------------------------------------------------------------------------- o microfone de mentira

#[derive(Clone, Copy, PartialEq)]
enum Som {
    Voz,
    Mudo,
    NaoAbre,
}

/// Entrega um pedaço de 50 ms a cada 10 ms.
struct Aparelho {
    som: Som,
    sinal: Arc<(Mutex<bool>, Condvar)>,
    fila: VecDeque<usize>,
    pronto: Option<usize>,
    pedaco: Vec<u8>,
}

impl AparelhoVoz for Aparelho {
    fn abrir(&mut self, _: usize, tamanho: usize) -> Result<(), u32> {
        self.pedaco = 8_000i16.to_le_bytes().repeat(tamanho / 2);
        if self.som == Som::NaoAbre {
            Err(2)
        } else {
            Ok(())
        }
    }
    fn despertador(&self) -> Arc<dyn Fn() + Send + Sync> {
        let sinal = Arc::clone(&self.sinal);
        Arc::new(move || {
            *travar(&sinal.0) = true;
            sinal.1.notify_all();
        })
    }
    fn entregar_pedaco(&mut self, indice: usize) -> Result<(), u32> {
        self.fila.push_back(indice);
        Ok(())
    }
    fn comecar(&mut self) -> Result<(), u32> {
        Ok(())
    }
    fn esperar(&mut self, prazo: Duration) -> Espera {
        let passo = if self.som == Som::Voz {
            prazo.min(Duration::from_millis(10))
        } else {
            prazo
        };
        let (acordou, _) = self
            .sinal
            .1
            .wait_timeout_while(travar(&self.sinal.0), passo, |s| !*s)
            .unwrap();
        if !*acordou && self.som == Som::Voz {
            self.pronto = self.fila.pop_front();
        }
        Espera::Sinalizado
    }
    fn pedaco_pronto(&mut self, indice: usize) -> Option<&[u8]> {
        (self.pronto == Some(indice)).then_some(&self.pedaco)
    }
    fn zerar_pedaco(&mut self, indice: usize) {
        if self.pronto == Some(indice) {
            self.pronto = None;
        }
    }
    fn parar(&mut self) {}
    fn fechar(&mut self) {}
}

// --------------------------------------------------------------------------- a casca montada

struct Prova {
    casca: Casca,
    vistas: RefCell<Vec<View>>,
    cliques: Arc<AtomicUsize>,
    corpos: Arc<AtomicUsize>,
}

impl Prova {
    fn nova(som: Som, ia: Resposta) -> Self {
        Self::com_corpo(som, ia, |_| {})
    }

    fn com_corpo(som: Som, ia: Resposta, ver: impl FnOnce(&Ligacoes) + 'static) -> Self {
        Self::com_dados(som, ia, ver, None)
    }

    fn com_dados(
        som: Som,
        ia: Resposta,
        ver: impl FnOnce(&Ligacoes) + 'static,
        pasta_dados: Option<PathBuf>,
    ) -> Self {
        let mut config = Config::default();
        config.enable_local_shortcuts = false;
        config.enable_decisions = false;
        config.settle_max_ms = 40;
        config.settle_poll_ms = 10;
        let cliques = Arc::<AtomicUsize>::default();
        let corpos = Arc::<AtomicUsize>::default();
        let casca = Casca::montar(Montagem {
            agentes: OpcoesAgentes {
                pasta_dados: std::env::temp_dir().join("noclip-provas-sem-agentes"),
                preferido: None,
                achar_exe: |_| None,
                raizes: vec![],
                fechadas: vec![],
                largas: vec![],
            },
            config: Arc::new(config),
            estado: Estado::default(),
            pasta_dados,
            msg_mostrar: 0,
            conexao: Box::new(ConexaoFalsa(ia)),
            corpo: {
                let (cliques, corpos) = (Arc::clone(&cliques), Arc::clone(&corpos));
                Box::new(move |l| {
                    ver(&l);
                    Box::new(move || {
                        corpos.fetch_add(1, Ordering::SeqCst);
                        Ok(Corpo {
                            screen: Box::new(Nada),
                            hands: Box::new(Maos(Arc::clone(&cliques))),
                            clock: Box::new(RelogioDeParede(Instant::now())),
                            decider: None,
                            agentes: None,
                            nova_tarefa: Box::new(|_| {}),
                            aquecer: Box::new(|_| {}),
                        })
                    })
                })
            },
            router: None,
            gravador: VoiceRecorder::com_fabrica(move || {
                Box::new(Aparelho {
                    som,
                    sinal: Arc::default(),
                    fila: VecDeque::new(),
                    pronto: None,
                    pedaco: Vec::new(),
                })
            }),
            pedir_foco: false,
            inicia_com_windows: false,
            fora: Fora {
                iniciar_com_windows: |ligar| {
                    anotar(format!("windows {ligar}"));
                    if ligar {
                        Ok(())
                    } else {
                        Err(std::io::ErrorKind::PermissionDenied.into())
                    }
                },
                abrir_pagina: |ia| {
                    anotar(format!("pagina {}", ia.nome()));
                    true
                },
                abrir_login: |ia| {
                    anotar(format!("login {}", ia.nome()));
                    false
                },
            },
            parado_para_atualizar: Duration::from_millis(200),
        })
        .unwrap();
        Self {
            casca,
            vistas: RefCell::default(),
            cliques,
            corpos,
        }
    }

    /// Mexe no programa como um aviso da cápsula faria; os efeitos saem no aviso seguinte.
    fn agir<T>(&self, f: impl FnOnce(&mut App) -> T) -> T {
        let saida = f(&mut self.casca.fila.dono.borrow_mut());
        self.casca.capsula.acordador().acordar();
        saida
    }

    fn ate(&self, o_que: &str, cond: impl Fn(&App) -> bool) {
        let chegou = self.casca.capsula.atender_ate(PRAZO, || {
            let Ok(app) = self.casca.fila.dono.try_borrow() else {
                return false;
            };
            let vista = app.controller.machine.view;
            let mut vistas = self.vistas.borrow_mut();
            if vistas.last() != Some(&vista) {
                vistas.push(vista);
            }
            cond(&app)
        });
        let app = self.casca.fila.dono.borrow();
        assert!(
            chegou,
            "não chegou a {o_que}: {:?} {:?}",
            app.controller.machine.view, app.controller.machine.result
        );
    }

    fn conectar(&self) {
        self.agir(|a| a.controller.login());
        self.ate("conectado", |a| a.controller.machine.connected);
        assert_eq!(self.corpos.load(Ordering::SeqCst), 1);
    }

    fn mandar(&self, texto: &str) {
        self.agir(|a| {
            let agora = a.agora();
            assert!(a.controller.send(texto, agora));
        });
    }

    fn gravar(&self) {
        self.agir(|a| {
            let agora = a.agora();
            a.controller.mic_down(agora);
            a.controller.mic_up(agora);
            assert!(a.controller.recording());
        });
    }

    /// Só `next_deadline()` manda no relógio da cápsula: o da voz parou.
    fn relogio_da_voz_parado(&self) {
        let app = self.casca.fila.dono.borrow();
        assert_eq!(app.proximo_nivel, None);
        assert!(!app.controller.recording());
    }

    fn encerrar(&self, prazo: Duration) -> (bool, Duration) {
        let inicio = Instant::now();
        let limpo = self.casca.encerrar(prazo);
        (limpo, inicio.elapsed())
    }
}

thread_local! {
    /// O que o menu pediu fora do Noclip, nesta prova.
    static PEDIDOS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn anotar(pedido: String) {
    PEDIDOS.with_borrow_mut(|p| p.push(pedido));
}

// --------------------------------------------------------------------------- 1. pedido inteiro

#[test]
fn prova_1_do_pedido_ao_resultado() {
    let _vez = exclusivo();
    let passo = AtomicUsize::new(0);
    let p = Prova::nova(
        Som::Mudo,
        Arc::new(move |quadro, _, _| {
            thread::sleep(Duration::from_millis(60));
            if passo.fetch_add(1, Ordering::SeqCst) == 0 {
                Ok(format!(
                    r#"{{"frame_id":"{quadro}","action":"click","x":500,"y":500,"reason":"Abrir"}}"#
                ))
            } else {
                pronto(quadro)
            }
        }),
    );
    assert!(!p.agir(|a| a.controller.send("cedo demais", Duration::ZERO)));
    p.conectar();
    assert!(p.casca.fila.dono.borrow().estado.logged_in);
    p.agir(|a| a.controller.set_mode(Mode::Manual));
    p.mandar("abra o menu");
    p.ate("pergunta de confirmação", |a| a.controller.has_card());
    assert_eq!(p.cliques.load(Ordering::SeqCst), 0, "clicou sem a resposta");
    p.agir(|a| a.controller.answer(true));
    p.ate("resultado", |a| a.controller.machine.view == View::Pronto);

    assert_eq!(p.cliques.load(Ordering::SeqCst), 1);
    assert_eq!(
        p.casca.fila.dono.borrow().controller.machine.result,
        "Feito."
    );
    assert_eq!(
        *p.vistas.borrow(),
        [
            // Conectando.
            View::Trabalhando,
            View::Parado,
            View::Trabalhando,
            View::Confirmar,
            View::Trabalhando,
            View::Pronto,
        ]
    );
    assert!(p.encerrar(PRAZO).0);
}

// --------------------------------------------------------------------------- 2. eventos

#[test]
fn prova_2_mil_eventos_chegam_todos_e_nenhum_fica_parado() {
    let _vez = exclusivo();
    let perguntou = Arc::<AtomicBool>::default();
    let p = Prova::nova(Som::Mudo, {
        let (perguntou, pensar) = (Arc::clone(&perguntou), pensando());
        Arc::new(move |quadro, audio, c| {
            perguntou.store(true, Ordering::Release);
            pensar(quadro, audio, c)
        })
    });
    p.conectar();
    p.mandar("trabalhe");
    // Daqui em diante o motor de verdade está quieto.
    p.ate("IA pensando", |_| perguntou.load(Ordering::Acquire));
    let (task, eventos) = {
        let app = p.casca.fila.dono.borrow();
        (app.controller.current_task(), Arc::clone(&app.eventos))
    };
    let emitir = super::emissor(Arc::clone(&eventos), p.casca.capsula.acordador());
    let atividade = move |i: usize| Event::Activity {
        task,
        text: format!("passo {i}"),
        icon: None,
        phase: Phase::Agindo,
    };

    // Um por vez: nada depois dele para empurrá-lo.
    let saiu = Arc::new(Mutex::new(Instant::now()));
    let visto = Arc::new(AtomicUsize::new(usize::MAX));
    let emissora = thread::spawn({
        let (saiu, visto) = (Arc::clone(&saiu), Arc::clone(&visto));
        move || {
            for i in 0..300 {
                *travar(&saiu) = Instant::now();
                emitir(atividade(i));
                let inicio = Instant::now();
                while visto.load(Ordering::Acquire) != i {
                    assert!(inicio.elapsed() < PRAZO, "evento {i} parado na fila");
                    thread::sleep(Duration::from_micros(200));
                }
            }
            // Agora todos de uma vez.
            for i in 300..1_300 {
                emitir(atividade(i));
            }
        }
    });
    let tempos = RefCell::new(Vec::new());
    let ultimo = RefCell::new(0);
    p.ate("último evento", |a| {
        let Some(i) = a.controller.last_step().strip_prefix("passo ") else {
            return false;
        };
        let i: usize = i.parse().unwrap();
        assert!(i >= *ultimo.borrow(), "fora de ordem");
        *ultimo.borrow_mut() = i;
        if i < 300 && visto.swap(i, Ordering::AcqRel) != i {
            tempos.borrow_mut().push(travar(&saiu).elapsed());
        }
        i == 1_299
    });
    emissora.join().unwrap();
    assert!(travar(&eventos).is_empty());

    let mut tempos = tempos.into_inner();
    tempos.sort();
    let (mediana, pior) = (tempos[tempos.len() / 2], tempos[tempos.len() - 1]);
    eprintln!("do motor à cápsula: mediana {mediana:?}, pior {pior:?}");
    assert_eq!(tempos.len(), 300);
    assert!(mediana < Duration::from_millis(5), "mediana {mediana:?}");
    assert!(p.encerrar(PRAZO).0);
}

// --------------------------------------------------------------------------- 3. voz

#[test]
fn prova_3_voz_vira_pedido() {
    let _vez = exclusivo();
    let ouvido = Arc::new(Mutex::new(None));
    let p = Prova::nova(Som::Voz, {
        let ouvido = Arc::clone(&ouvido);
        Arc::new(move |quadro, audio, _| {
            *travar(&ouvido) = audio.map(<[u8]>::len);
            pronto(quadro)
        })
    });
    p.conectar();
    assert!(p.casca.fila.dono.borrow().controller.machine.audio);

    p.gravar();
    p.ate("onda andando", |a| {
        a.controller
            .machine
            .levels
            .iter()
            .filter(|n| **n > 0.0)
            .count()
            >= 4
    });
    assert_eq!(
        p.casca.fila.dono.borrow().controller.machine.view,
        View::Ouvindo
    );
    p.agir(|a| a.controller.finish_voice());
    p.ate("resultado", |a| a.controller.machine.view == View::Pronto);
    p.relogio_da_voz_parado();
    let tamanho = travar(&ouvido).take().expect("o áudio não chegou à IA");
    assert!(tamanho > 4_800, "{tamanho} bytes");

    // Cancelar: nada chega à IA.
    p.gravar();
    p.ate("gravando", |a| !a.controller.machine.levels.is_empty());
    p.agir(|a| a.controller.cancel_voice());
    p.ate("cancelado", |a| a.proximo_nivel.is_none());
    p.relogio_da_voz_parado();

    // Limite de 15 s, com o relógio da casca adiantado.
    p.gravar();
    p.ate("gravando", |a| {
        a.controller
            .machine
            .levels
            .iter()
            .filter(|n| **n > 0.0)
            .count()
            >= 4
    });
    assert_eq!(*travar(&ouvido), None, "a gravação cancelada chegou à IA");
    p.agir(|a| a.origem = a.origem.checked_sub(MAX_VOICE_DURATION).unwrap());
    p.ate("resultado pelo limite", |a| {
        a.controller.machine.view == View::Pronto && !a.controller.recording()
    });
    p.ate("áudio na IA", |_| travar(&ouvido).is_some());
    p.relogio_da_voz_parado();
    assert!(p.encerrar(PRAZO).0);
}

/// A pessoa solta o botão entre a falha do aparelho e a próxima leitura do volume.
#[test]
fn prova_3_falha_do_microfone_nao_vira_audio_curto() {
    let _vez = exclusivo();
    let p = Prova::nova(
        Som::NaoAbre,
        Arc::new(|_, _, _| panic!("a IA não podia ser chamada")),
    );
    p.conectar();
    p.gravar();
    p.ate("começou", |a| a.proximo_nivel.is_some());
    p.agir(|a| a.proximo_nivel = None);
    p.ate("falhou", |a| {
        matches!(a.gravador.situacao(), Situacao::Falhou(_))
    });
    p.agir(|a| a.controller.finish_voice());
    p.ate("aviso", |a| a.controller.machine.view == View::Erro);
    assert_eq!(
        p.casca.fila.dono.borrow().controller.machine.result,
        "Não foi possível abrir o microfone."
    );
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_3_microfone_mudo_e_microfone_que_nao_abre() {
    let _vez = exclusivo();
    for (som, aviso) in [
        (
            Som::Mudo,
            "Áudio curto demais. Segure o microfone para falar.",
        ),
        (Som::NaoAbre, "Não foi possível abrir o microfone."),
    ] {
        let p = Prova::nova(
            som,
            Arc::new(|_, _, _| panic!("a IA não podia ser chamada")),
        );
        p.conectar();
        p.gravar();
        if som == Som::Mudo {
            p.ate("gravando", |a| !a.controller.machine.levels.is_empty());
            p.agir(|a| a.controller.finish_voice());
        }
        p.ate("aviso", |a| a.controller.machine.view == View::Erro);
        assert_eq!(p.casca.fila.dono.borrow().controller.machine.result, aviso);
        p.relogio_da_voz_parado();
        assert!(p.encerrar(PRAZO).0);
    }
}

// --------------------------------------------------------------------------- 4. encerrar

#[test]
fn prova_4_encerrar_com_o_motor_parado() {
    let _vez = exclusivo();
    let p = Prova::nova(Som::Mudo, pensando());
    let (limpo, tempo) = p.encerrar(PRAZO);
    assert!(limpo && tempo < Duration::from_secs(1), "{limpo} {tempo:?}");
}

/// O motor segura a cápsula aberta para cliques e a devolve ao ser cancelado: o Windows só o deixa
/// seguir se a thread da cápsula responder.
#[test]
fn prova_4_encerrar_enquanto_o_motor_depende_da_capsula() {
    let _vez = exclusivo();
    let capsula = Arc::<Mutex<Vec<isize>>>::default();
    let abriu = Arc::<AtomicBool>::default();
    let p = Prova::nova(Som::Mudo, {
        let (capsula, abriu) = (Arc::clone(&capsula), Arc::clone(&abriu));
        Arc::new(move |_, _, c| {
            let passagem = Passagem::abrir(&travar(&capsula));
            abriu.store(true, Ordering::Release);
            while c.esperar(Duration::from_secs(1)) {}
            thread::sleep(Duration::from_millis(100));
            drop(passagem);
            Err(ModelError::Cancelled)
        })
    });
    *travar(&capsula) = p.casca.capsula.janelas();
    p.casca.capsula.mostrar();
    p.conectar();
    p.mandar("clique");
    p.ate("passagem aberta", |_| abriu.load(Ordering::Acquire));
    let (limpo, tempo) = p.encerrar(Duration::from_secs(3));
    assert!(limpo && tempo < Duration::from_secs(1), "{limpo} {tempo:?}");
}

#[test]
fn prova_4_motor_preso_e_leitura_presa_nao_terminam() {
    let _vez = exclusivo();
    let solto = Arc::<AtomicBool>::default();
    let p = Prova::nova(Som::Mudo, {
        let solto = Arc::clone(&solto);
        Arc::new(move |_, _, _| {
            while !solto.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(5));
            }
            Err(ModelError::Cancelled)
        })
    });
    p.conectar();
    p.mandar("trave");
    p.ate("trabalhando", |a| a.controller.machine.busy);
    // Dá tempo de a IA de mentira começar.
    let _ = p
        .casca
        .capsula
        .atender_ate(Duration::from_millis(150), || false);
    let prazo = Duration::from_millis(400);
    let (limpo, tempo) = p.encerrar(prazo);
    solto.store(true, Ordering::Release);
    assert!(!limpo, "o motor preso passou por terminado");
    assert!(
        tempo >= prazo && tempo < prazo + Duration::from_millis(300),
        "{tempo:?}"
    );

    drop(p);

    // O motor termina, mas uma leitura ficou presa em outro programa.
    let guardada = Rc::new(RefCell::new(None));
    let p = Prova::com_corpo(Som::Mudo, pensando(), {
        let guardada = Rc::clone(&guardada);
        move |l| *guardada.borrow_mut() = Some(Arc::clone(&l.leitura_presa))
    });
    guardada
        .borrow()
        .as_ref()
        .unwrap()
        .store(true, Ordering::Release);
    assert!(!p.encerrar(PRAZO).0);
}

// --------------------------------------------------------------------------- 5. processo que cai

/// Roda `teste` sozinho em outro processo, com `NOCLIP_PROVA_FILHO` ligada.
fn filho(teste: &str) -> std::process::Output {
    Processo::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("app::provas::{teste}"),
            "--nocapture",
            "--test-threads=1",
        ])
        .env("NOCLIP_PROVA_FILHO", std::process::id().to_string())
        .output()
        .unwrap()
}

fn sou_o_filho() -> bool {
    std::env::var_os("NOCLIP_PROVA_FILHO").is_some()
}

/// Pasta combinada entre a prova e o processo filho dela.
fn pasta_do_filho() -> PathBuf {
    let pai =
        std::env::var("NOCLIP_PROVA_FILHO").unwrap_or_else(|_| std::process::id().to_string());
    std::env::temp_dir().join(format!("noclip_filho_{pai}"))
}

#[test]
fn prova_5_na_marra_fecha_na_hora_com_thread_presa() {
    if sou_o_filho() {
        thread::spawn(|| {
            loop {
                thread::park();
            }
        });
        sistema::encerrar_na_marra(73);
    }
    assert_eq!(
        filho("prova_5_na_marra_fecha_na_hora_com_thread_presa")
            .status
            .code(),
        Some(73)
    );
}

#[test]
fn prova_5_queda_solta_o_que_estava_preso_e_anota_so_a_linha() {
    let pasta = pasta_do_filho();
    if sou_o_filho() {
        crate::ao_cair(|| println!("SOLTOU"), Some(pasta));
        panic!("texto da pessoa");
    }
    let cair = || {
        let saida = filho("prova_5_queda_solta_o_que_estava_preso_e_anota_so_a_linha");
        let texto = String::from_utf8_lossy(&saida.stdout);
        assert!(!saida.status.success());
        assert_eq!(texto.matches("SOLTOU").count(), 1, "{texto}");
    };
    // Sem a pasta de dados, a queda não cria nada.
    cair();
    assert!(!pasta.exists());

    std::fs::create_dir_all(&pasta).unwrap();
    cair();
    let nota = std::fs::read_to_string(pasta.join(ARQUIVO_QUEDA)).unwrap();
    std::fs::remove_dir_all(&pasta).unwrap();
    let fim = format!(", versão {}, provas.rs:", env!("CARGO_PKG_VERSION"));
    assert!(nota.contains(&fim) && !nota.contains("pessoa"), "{nota}");
}

// --------------------------------------------------------------------------- 6. realces e janelas

#[test]
fn prova_6_preferencias_e_limpeza_chegam_aos_realces() {
    let _vez = exclusivo();
    let p = Prova::nova(
        Som::Mudo,
        Arc::new(|quadro, _, _| {
            thread::sleep(Duration::from_millis(150));
            Ok(format!(
                r#"{{"frame_id":"{quadro}","action":"highlight","x":500,"y":500,"reason":"Aqui."}}"#
            ))
        }),
    );
    p.conectar();
    // No modo Mostrar, terminar tira só o halo: os destaques ficam para a pessoa ver.
    p.agir(|a| a.controller.set_mode(Mode::Mostrar));
    let (halo, destaques) = {
        let app = p.casca.fila.dono.borrow();
        (
            app.realces.hwnd_halo().0 as usize,
            app.realces.hwnd_destaques().0 as usize,
        )
    };
    let escondido = |h| afinidade_captura(h).unwrap() == AFINIDADE_EXCLUIR_CAPTURA;

    let inicial = p.casca.fila.dono.borrow().controller.machine.visible;
    for _ in 0..2 {
        let visivel = !p.casca.fila.dono.borrow().controller.machine.visible;
        p.agir(|a| a.controller.toggle_capture());
        p.ate("prints", |_| {
            escondido(halo) != visivel && escondido(destaques) != visivel
        });
    }
    assert_eq!(
        p.casca.fila.dono.borrow().controller.machine.visible,
        inicial
    );

    for _ in 0..2 {
        p.agir(|a| a.controller.toggle_motion());
        p.ate("efeitos", |a| {
            a.realces.movimento_reduzido() == a.controller.machine.reduced
        });
    }

    // Começar a tarefa limpa os destaques; terminar esconde o halo.
    let controle = p.casca.fila.dono.borrow().realces.controle();
    controle.show_target((300, 300), "aqui", "fazer");
    p.ate("destaque na tela", |_| janela_visivel(destaques));
    p.mandar("limpe");
    p.ate("sem destaque", |_| !janela_visivel(destaques));
    controle.follow(300, 300);
    p.ate("halo na tela", |_| janela_visivel(halo));
    p.ate("resultado", |a| a.controller.machine.view == View::Pronto);
    p.ate("sem halo", |_| !janela_visivel(halo));
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_6_o_motor_conhece_as_janelas_do_noclip() {
    let _vez = exclusivo();
    let guardadas = Rc::new(RefCell::new(None));
    let p = Prova::com_corpo(Som::Mudo, pensando(), {
        let guardadas = Rc::clone(&guardadas);
        move |l| *guardadas.borrow_mut() = Some(l.janelas.clone())
    });
    let janelas = guardadas.borrow_mut().take().unwrap();
    let capsula = &p.casca.capsula;
    assert_eq!(janelas.lista(), capsula.janelas());
    assert_eq!(janelas.lista()[0], capsula.hwnd_desenho().0 as isize);

    janelas.diagnostico.store(77, Ordering::Release);
    assert_eq!(janelas.lista().last(), Some(&77));
    // Fechada a janela, o número dela sai da lista no aviso seguinte.
    p.agir(|_| ());
    p.ate("lista limpa", |_| janelas.lista().len() == 3);
    assert!(p.encerrar(PRAZO).0);
}

// --------------------------------------------------------------------------- 7. menu e versão nova

fn clicar(p: &Prova, area: Area) {
    p.agir(|a| {
        let agora = a.agora();
        a.controller.click(area, Field::default(), agora);
    });
}

fn pasta_de_prova(nome: &str) -> PathBuf {
    let pasta = std::env::temp_dir().join(format!("noclip_prova_{nome}_{}", std::process::id()));
    std::fs::create_dir_all(&pasta).unwrap();
    pasta
}

#[test]
fn prova_7_menu_mexe_no_windows_e_conta_quando_nao_deu() {
    let _vez = exclusivo();
    let p = Prova::nova(Som::Mudo, pensando());
    p.agir(|a| a.controller.toggle_menu());
    clicar(&p, Area::Startup);
    p.ate("ligado", |a| a.controller.machine.startup);
    // A segunda vez falha: o interruptor volta para o que vale de verdade.
    clicar(&p, Area::Startup);
    p.ate("erro", |a| a.controller.machine.view == View::Erro);
    assert!(p.casca.fila.dono.borrow().controller.machine.startup);
    assert_eq!(PEDIDOS.take(), ["windows true", "windows false"]);
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_7_trocar_de_ia_grava_e_pede_para_reabrir() {
    let _vez = exclusivo();
    let pasta = pasta_de_prova("ia");
    let p = Prova::com_dados(Som::Mudo, pensando(), |_| {}, Some(pasta.clone()));
    clicar(&p, Area::Ia(Provedor::Codex));
    p.ate("saindo", |a| a.fechando);
    assert_eq!(p.casca.fila.dono.borrow().saida, Saida::Reabrir);
    assert!(p.encerrar(PRAZO).0);
    let config = Config::carregar(&pasta.join("config.json"));
    assert_eq!(config.agent_provider, "codex");
    std::fs::remove_dir_all(&pasta).unwrap();
    drop(p);

    // Sem onde gravar, nada muda.
    let p = Prova::nova(Som::Mudo, pensando());
    clicar(&p, Area::Ia(Provedor::Codex));
    p.ate("erro", |a| a.controller.machine.view == View::Erro);
    let app = p.casca.fila.dono.borrow();
    assert_eq!(app.controller.machine.ia, Provedor::Claude);
    assert_eq!(app.saida, Saida::Fim);
    drop(app);
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_7_primeira_abertura_pergunta_a_ia_e_a_escolhida_ja_entra() {
    let _vez = exclusivo();
    let pasta = pasta_de_prova("primeira");
    let p = Prova::com_dados(Som::Mudo, pensando(), |_| {}, Some(pasta.clone()));
    p.casca.capsula.mostrar();
    p.casca.comecar(Comeco::Perguntar);
    p.ate("a pergunta", |a| {
        a.controller.machine.view == View::Escolher
    });
    // Sem conexão, o atalho esconde e mostra a cápsula sem perder a pergunta.
    let hwnd = p.casca.capsula.hwnd_entrada().0 as usize;
    for visivel in [false, true] {
        enviar_atalho(hwnd, ID_ATALHO_PADRAO).unwrap();
        let mudou = || janela_visivel(hwnd) == visivel;
        assert!(p.casca.capsula.atender_ate(PRAZO, mudou));
    }
    assert_eq!(
        p.casca.fila.dono.borrow().controller.machine.view,
        View::Escolher
    );

    // Vale também para a que já era a padrão: é a pessoa quem está escolhendo.
    clicar(&p, Area::Ia(Provedor::Claude));
    p.ate("saindo", |a| a.fechando);
    assert_eq!(p.casca.fila.dono.borrow().saida, Saida::Reabrir);
    assert!(p.encerrar(PRAZO).0);
    assert!(Config::ia_escolhida(&pasta.join("config.json")));
    std::fs::remove_dir_all(&pasta).unwrap();
    drop(p);

    // O Noclip que abre em seguida entra nela, mesmo sem nunca ter entrado.
    let p = Prova::nova(Som::Mudo, pensando());
    p.casca.comecar(Comeco::Sozinho);
    assert!(!p.casca.fila.dono.borrow().controller.connecting());
    p.casca.comecar(Comeco::Entrar);
    p.ate("conectado", |a| a.controller.machine.connected);
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_7_apagar_dados_so_no_segundo_clique() {
    let _vez = exclusivo();
    let p = Prova::nova(Som::Mudo, pensando());
    p.agir(|a| a.controller.toggle_menu());
    clicar(&p, Area::Erase);
    p.ate("armado", |a| a.controller.machine.erase_armed);
    assert!(!p.casca.fila.dono.borrow().fechando);
    thread::sleep(Duration::from_millis(700));
    clicar(&p, Area::Erase);
    p.ate("saindo", |a| a.fechando);
    assert_eq!(p.casca.fila.dono.borrow().saida, Saida::Apagar);
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_7_versao_nova_espera_o_noclip_ficar_parado() {
    let _vez = exclusivo();
    let p = Prova::nova(Som::Mudo, pensando());
    p.conectar();
    p.mandar("pense");
    p.agir(|a| a.versao_pronta.store(true, Ordering::Release));
    let atender = |ms| {
        p.casca
            .capsula
            .atender_ate(Duration::from_millis(ms), || false)
    };
    atender(500);
    assert!(
        !p.casca.fila.dono.borrow().fechando,
        "saiu no meio do pedido"
    );

    // Menu aberto também é uso.
    p.agir(|a| {
        a.controller.cancel_task();
        a.controller.toggle_menu();
    });
    atender(500);
    assert!(
        !p.casca.fila.dono.borrow().fechando,
        "saiu com o menu aberto"
    );

    let recolheu = Instant::now();
    p.agir(|a| a.controller.collapse());
    p.ate("saindo", |a| a.fechando);
    assert!(
        recolheu.elapsed() >= Duration::from_millis(200),
        "saiu cedo"
    );
    assert_eq!(p.casca.fila.dono.borrow().saida, Saida::Atualizar);
    assert!(p.encerrar(PRAZO).0);
}

#[test]
fn prova_7_cartoes_abrem_a_pagina_e_o_login() {
    let _vez = exclusivo();
    for (estado, pedido, vista) in [
        (
            Connection::PrecisaInstalar,
            "pagina claude",
            View::Desconectado,
        ),
        // O login de mentira não abre: a pessoa fica sabendo.
        (Connection::PrecisaEntrar, "login claude", View::Erro),
    ] {
        let p = Prova::nova(Som::Mudo, pensando());
        p.agir(|a| {
            a.controller.login();
            let _ = a.controller.take_effects();
            let attempt = a.controller.current_attempt();
            let agora = a.agora();
            a.controller.on_event(
                Event::Connection {
                    attempt,
                    state: estado,
                },
                agora,
            );
        });
        p.ate("cartão", |a| a.controller.has_card());
        p.agir(|a| a.controller.answer(true));
        p.ate("resposta", |a| {
            PEDIDOS.with_borrow(|v| !v.is_empty()) && a.controller.machine.view == vista
        });
        assert_eq!(PEDIDOS.take(), [pedido]);
        assert!(p.encerrar(PRAZO).0);
    }
}
