#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use noclip_core::cancelamento::Cancelamento;
use noclip_core::config::Config;
use noclip_core::contrato::{
    Area, Axis, Check, Click, Clock, Command, Connection, DiagError, DoneKind, Event, FocusInfo,
    Frame, Hands, Icon, Mode, Model, ModelError, Phase, Picture, PointInfo, Rect, Screen, TabInfo,
    Turn, UIElement, WindowInfo,
};
use noclip_core::medidas::Medidas;
use noclip_core::voz::Wav;
use noclip_win::ia::ConexaoReal;
use noclip_win::trabalhador::{Conexao, Corpo, Pecas, Trabalhador};

// --------------------------------------------------------------------------- apoio mínimo

const RECT_TELA: Rect = Rect {
    left: 0,
    top: 0,
    right: 64,
    bottom: 64,
};

fn janela_padrao() -> WindowInfo {
    WindowInfo {
        id: 1,
        hwnd: 1,
        pid: 1,
        title: String::new(),
        app: "notepad.exe".into(),
        minimized: false,
        active: true,
        rect: Some(RECT_TELA),
        elevated: false,
    }
}

fn quadro_falso() -> Frame {
    Frame {
        width: 64,
        height: 64,
        bgrx: vec![7u8; 64 * 64 * 4],
    }
}

struct TelaFalsa {
    falhar_grab: bool,
}

impl TelaFalsa {
    fn nova() -> Self {
        Self { falhar_grab: false }
    }
}

impl Screen for TelaFalsa {
    fn monitor_rect(&mut self, _: Option<isize>) -> Result<Rect, DiagError> {
        Ok(RECT_TELA)
    }
    fn frame_rect(&mut self, _: isize) -> Option<Rect> {
        Some(RECT_TELA)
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
        if self.falhar_grab {
            return Err(DiagError::new("NOCLIP-E02", "capture", "Falha na captura."));
        }
        Ok(quadro_falso())
    }
    fn mark(&mut self) -> u64 {
        1
    }
    fn changed_since(&mut self, _: u64, _: Rect) -> Option<bool> {
        Some(true)
    }
    fn picture(&mut self, f: &Frame, _: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(Picture {
            mime: "image/jpeg",
            bytes: vec![f.bgrx[0]],
        })
    }
    fn small_picture(&mut self, f: &Frame, _: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        Ok(Picture {
            mime: "image/jpeg",
            bytes: vec![f.bgrx[0]],
        })
    }
    fn zoom(&mut self, f: &Frame, _: Area) -> Result<(Picture, Rect), DiagError> {
        Ok((
            Picture {
                mime: "image/jpeg",
                bytes: vec![f.bgrx[0]],
            },
            RECT_TELA,
        ))
    }
    fn foreground(&mut self) -> Option<WindowInfo> {
        Some(janela_padrao())
    }
    fn windows(&mut self) -> Vec<WindowInfo> {
        vec![janela_padrao()]
    }
    fn window(&mut self, id: u32) -> Option<WindowInfo> {
        (id == 1).then(janela_padrao)
    }
    fn window_at(&mut self, _: i32, _: i32) -> Option<WindowInfo> {
        Some(janela_padrao())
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
    fn open_app(&mut self, n: &str) -> Option<String> {
        Some(n.to_owned())
    }
    fn open_url(&mut self, _: &str) -> bool {
        true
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

struct MaosFalsas {
    destaques: Arc<Mutex<Vec<String>>>,
}

impl MaosFalsas {
    fn novas(destaques: Arc<Mutex<Vec<String>>>) -> Self {
        Self { destaques }
    }
}

impl Hands for MaosFalsas {
    fn click(
        &mut self,
        _: (i32, i32),
        _: Click,
        _: u32,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        check()?;
        if let Some(b) = before {
            b()?;
        }
        check()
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
    fn point_out(&mut self, _: Rect, _: Option<Rect>, _: Option<(i32, i32)>, text: &str) {
        self.destaques.lock().unwrap().push(text.to_owned());
    }
    fn hide_cursor(&mut self) {}
    fn clear(&mut self) {}
}

struct RelogioFalso {
    ms: AtomicU64,
}

impl RelogioFalso {
    fn novo() -> Self {
        Self {
            ms: AtomicU64::new(1000),
        }
    }
}

impl Clock for RelogioFalso {
    fn now(&self) -> Duration {
        Duration::from_millis(self.ms.load(Ordering::SeqCst))
    }
    fn sleep(&self, time: Duration, cancel: &Cancelamento) -> bool {
        let passo = time.min(Duration::from_millis(5));
        if !cancel.esperar(passo) {
            return false;
        }
        self.ms
            .fetch_add(time.as_millis().max(1) as u64, Ordering::SeqCst);
        !cancel.cancelado()
    }
}

// --------------------------------------------------------------------------- coletor de eventos

#[derive(Clone)]
struct Coletor {
    inner: Arc<(Mutex<Vec<Event>>, Condvar)>,
}

impl Coletor {
    fn novo() -> Self {
        Self {
            inner: Arc::new((Mutex::new(Vec::new()), Condvar::new())),
        }
    }

    fn emissor(&self) -> Box<dyn Fn(Event) + Send> {
        let inner = Arc::clone(&self.inner);
        Box::new(move |ev| {
            let (m, cv) = &*inner;
            m.lock().unwrap().push(ev);
            cv.notify_all();
        })
    }

    fn esperar<F>(&self, prazo: Duration, mut cond: F) -> Vec<Event>
    where
        F: FnMut(&[Event]) -> bool,
    {
        let (m, cv) = &*self.inner;
        let fim = Instant::now() + prazo;
        let mut guard = m.lock().unwrap();
        while !cond(&guard) {
            let Some(rest) = fim.checked_duration_since(Instant::now()) else {
                panic!("prazo esgotado esperando evento; recebidos: {:?}", *guard);
            };
            let (g, _) = cv.wait_timeout(guard, rest).unwrap();
            guard = g;
        }
        guard.clone()
    }

    fn eventos(&self) -> Vec<Event> {
        self.inner.0.lock().unwrap().clone()
    }

    fn limpar(&self) {
        self.inner.0.lock().unwrap().clear();
    }
}

fn extrair_frame_id(prompt: &str) -> String {
    prompt
        .rsplit("\"frame_id\":\"")
        .next()
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned()
}

// --------------------------------------------------------------------------- Modelo e Conexão falsos

type AcaoAsk = Box<dyn FnMut(&str, &Cancelamento) -> Result<String, ModelError> + Send>;

struct EstadoModelo {
    respostas: VecDeque<AcaoAsk>,
    prompts: Vec<String>,
    warms: usize,
    drops: usize,
    morrer_apos_ask: bool,
    vivo: bool,
}

impl EstadoModelo {
    fn novo() -> Self {
        Self {
            respostas: VecDeque::new(),
            prompts: Vec::new(),
            warms: 0,
            drops: 0,
            morrer_apos_ask: false,
            vivo: true,
        }
    }
}

struct ModeloFalso {
    estado: Arc<Mutex<EstadoModelo>>,
    label: String,
    audio: bool,
    turns: u32,
}

impl ModeloFalso {
    fn novo(estado: Arc<Mutex<EstadoModelo>>) -> Self {
        Self {
            estado,
            label: "Modelo Falso".into(),
            audio: true,
            turns: 0,
        }
    }
}

impl Drop for ModeloFalso {
    fn drop(&mut self) {
        self.estado.lock().unwrap().drops += 1;
    }
}

impl Model for ModeloFalso {
    fn label(&self) -> &str {
        &self.label
    }
    fn accepts_audio(&self) -> bool {
        self.audio
    }
    fn alive(&self) -> bool {
        self.estado.lock().unwrap().vivo
    }
    fn warm(&mut self) {
        self.estado.lock().unwrap().warms += 1;
    }
    fn begin_task(&mut self, c: &Cancelamento) -> Result<(), ModelError> {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(())
    }
    fn turns(&self) -> u32 {
        self.turns
    }
    fn ask(&mut self, turn: Turn<'_>, c: &Cancelamento) -> Result<String, ModelError> {
        let mut acao = {
            let mut st = self.estado.lock().unwrap();
            st.prompts.push(turn.prompt.to_owned());
            st.respostas.pop_front()
        };
        let fid = extrair_frame_id(turn.prompt);
        self.turns += 1;
        let res = if let Some(ref mut f) = acao {
            f(&fid, c)
        } else {
            Ok(format!(
                r#"{{"frame_id":"{fid}","action":"done","reason":"Feito."}}"#
            ))
        };
        let mut st = self.estado.lock().unwrap();
        if st.morrer_apos_ask {
            st.vivo = false;
        }
        res
    }
    fn last_usage(&self) -> &[(&'static str, u64)] {
        &[]
    }
}

fn resp_done(msg: &'static str) -> AcaoAsk {
    Box::new(move |fid, c| {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(format!(
            r#"{{"frame_id":"{fid}","action":"done","reason":"{msg}"}}"#
        ))
    })
}

fn resp_click(x: u16, y: u16, msg: &'static str) -> AcaoAsk {
    Box::new(move |fid, c| {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(format!(
            r#"{{"frame_id":"{fid}","action":"click","x":{x},"y":{y},"reason":"{msg}"}}"#
        ))
    })
}

fn resp_highlight(msg: &'static str) -> AcaoAsk {
    Box::new(move |fid, c| {
        if c.cancelado() {
            return Err(ModelError::Cancelled);
        }
        Ok(format!(
            r#"{{"frame_id":"{fid}","action":"highlight","x":500,"y":500,"reason":"{msg}"}}"#
        ))
    })
}

type FnLocalizar = Box<dyn FnMut(&Cancelamento) -> Option<PathBuf> + Send>;
type FnBaixar =
    Box<dyn FnMut(&mut dyn FnMut(&str), &Cancelamento) -> Result<PathBuf, String> + Send>;
type FnConectar = Box<
    dyn FnMut(
            &Path,
            bool,
            &mut dyn FnMut(&str),
            &Cancelamento,
        ) -> Result<Box<dyn Model>, ModelError>
        + Send,
>;

struct ConexaoFalsa {
    falta_texto: String,
    can_download: bool,
    localizar_calls: Arc<AtomicUsize>,
    baixar_calls: Arc<AtomicUsize>,
    conectar_calls: Arc<AtomicUsize>,
    pode_entrar_hist: Arc<Mutex<Vec<bool>>>,
    on_localizar: FnLocalizar,
    on_baixar: FnBaixar,
    on_conectar: FnConectar,
}

impl ConexaoFalsa {
    fn pronta(estado_modelo: Arc<Mutex<EstadoModelo>>) -> Self {
        Self {
            falta_texto: String::new(),
            can_download: true,
            localizar_calls: Arc::new(AtomicUsize::new(0)),
            baixar_calls: Arc::new(AtomicUsize::new(0)),
            conectar_calls: Arc::new(AtomicUsize::new(0)),
            pode_entrar_hist: Arc::new(Mutex::new(Vec::new())),
            on_localizar: Box::new(|_| Some(PathBuf::from("fake-ia.exe"))),
            on_baixar: Box::new(|avisar, _| {
                avisar("Baixando…");
                Ok(PathBuf::from("fake-ia-baixado.exe"))
            }),
            on_conectar: Box::new(move |_, _, _, _| {
                estado_modelo.lock().unwrap().vivo = true;
                Ok(Box::new(ModeloFalso::novo(Arc::clone(&estado_modelo))))
            }),
        }
    }
}

impl Conexao for ConexaoFalsa {
    fn localizar(&mut self, c: &Cancelamento) -> Option<PathBuf> {
        self.localizar_calls.fetch_add(1, Ordering::SeqCst);
        (self.on_localizar)(c)
    }
    fn falta(&self) -> (String, bool) {
        (self.falta_texto.clone(), self.can_download)
    }
    fn baixar(
        &mut self,
        avisar: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<PathBuf, String> {
        self.baixar_calls.fetch_add(1, Ordering::SeqCst);
        (self.on_baixar)(avisar, c)
    }
    fn conectar(
        &mut self,
        exe: &Path,
        pode_entrar: bool,
        avisar: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<Box<dyn Model>, ModelError> {
        self.conectar_calls.fetch_add(1, Ordering::SeqCst);
        self.pode_entrar_hist.lock().unwrap().push(pode_entrar);
        (self.on_conectar)(exe, pode_entrar, avisar, c)
    }
}

fn config_teste() -> Arc<Config> {
    let mut cfg = Config::default();
    cfg.enable_local_shortcuts = false;
    cfg.enable_uia = false;
    cfg.settle_max_ms = 40;
    cfg.settle_poll_ms = 10;
    cfg.auto_resume_ms = 200;
    Arc::new(cfg)
}

fn criar_corpo_falso(
    destaques: Arc<Mutex<Vec<String>>>,
    aquecer_calls: Arc<AtomicUsize>,
    nova_tarefa_calls: Arc<AtomicUsize>,
    falhar_grab: bool,
) -> Corpo {
    let mut tela = TelaFalsa::nova();
    tela.falhar_grab = falhar_grab;
    Corpo {
        screen: Box::new(tela),
        hands: Box::new(MaosFalsas::novas(destaques)),
        clock: Box::new(RelogioFalso::novo()),
        decider: None,
        agentes: None,
        nova_tarefa: Box::new(move |_| {
            nova_tarefa_calls.fetch_add(1, Ordering::SeqCst);
        }),
        aquecer: Box::new(move |_| {
            aquecer_calls.fetch_add(1, Ordering::SeqCst);
        }),
    }
}

// --------------------------------------------------------------------------- 1. Comandos

#[test]
fn comando_connect_sucesso_aquece_e_reusa_corpo() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let corpo_criacoes = Arc::new(AtomicUsize::new(0));
    let aquecer_calls = Arc::new(AtomicUsize::new(0));
    let nova_tarefa_calls = Arc::new(AtomicUsize::new(0));
    let destaques = Arc::new(Mutex::new(Vec::new()));

    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    let est_c = Arc::clone(&est);
    conn.on_conectar = Box::new(move |_, pode_entrar, avisar, _| {
        assert!(pode_entrar);
        avisar("Autenticando…");
        Ok(Box::new(ModeloFalso::novo(Arc::clone(&est_c))))
    });

    let cc = Arc::clone(&corpo_criacoes);
    let aq = Arc::clone(&aquecer_calls);
    let nt = Arc::clone(&nova_tarefa_calls);
    let ds = Arc::clone(&destaques);

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(move || {
            cc.fetch_add(1, Ordering::SeqCst);
            Ok(criar_corpo_falso(
                Arc::clone(&ds),
                Arc::clone(&aq),
                Arc::clone(&nt),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 1,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    assert_eq!(
        evs,
        vec![
            Event::Connection {
                attempt: 1,
                state: Connection::Progress {
                    text: "Autenticando…".into(),
                },
            },
            Event::Connection {
                attempt: 1,
                state: Connection::Connected {
                    model: "Modelo Falso".into(),
                    audio: true,
                },
            },
        ]
    );

    // Espera aquecer + warm terminarem (ocorrem logo após Connected).
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().warms < 1 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(corpo_criacoes.load(Ordering::SeqCst), 1);
    assert_eq!(aquecer_calls.load(Ordering::SeqCst), 1);
    assert_eq!(est.lock().unwrap().warms, 1);

    // Segundo Connect solta IA antiga e reutiliza o Corpo.
    coletor.limpar();
    trab.enviar(Command::Connect {
        attempt: 2,
        download: false,
    });
    let evs2 = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 2,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    assert_eq!(evs2.len(), 2);
    assert_eq!(corpo_criacoes.load(Ordering::SeqCst), 1);
    assert_eq!(est.lock().unwrap().drops, 1);
    assert!(trab.encerrar(Duration::from_secs(2)));
    assert_eq!(est.lock().unwrap().drops, 2);
}

#[test]
fn comando_connect_missing_e_download() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let achado = Arc::new(AtomicBool::new(false));
    let achado_l = Arc::clone(&achado);

    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    conn.falta_texto = "Falta o CLI.".into();
    conn.can_download = true;
    let baixar_calls = Arc::clone(&conn.baixar_calls);
    conn.on_localizar = Box::new(move |_| {
        achado_l
            .load(Ordering::SeqCst)
            .then(|| PathBuf::from("ja-existe.exe"))
    });
    conn.on_baixar = Box::new(|avisar, _| {
        avisar("Baixando 50%");
        Ok(PathBuf::from("baixado.exe"))
    });

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    // 1) Sem localizar e download=false -> Missing
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| !e.is_empty());
    assert_eq!(
        evs,
        vec![Event::Connection {
            attempt: 1,
            state: Connection::Missing {
                text: "Falta o CLI.".into(),
                can_download: true,
            },
        }]
    );
    assert_eq!(baixar_calls.load(Ordering::SeqCst), 0);

    // 2) Sem localizar e download=true -> baixa e conecta
    coletor.limpar();
    trab.enviar(Command::Connect {
        attempt: 2,
        download: true,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 2,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    assert_eq!(
        evs,
        vec![
            Event::Connection {
                attempt: 2,
                state: Connection::Progress {
                    text: "Baixando 50%".into(),
                },
            },
            Event::Connection {
                attempt: 2,
                state: Connection::Connected {
                    model: "Modelo Falso".into(),
                    audio: true,
                },
            },
        ]
    );
    assert_eq!(baixar_calls.load(Ordering::SeqCst), 1);

    // 3) Com localizar=Some e download=true -> NÃO baixa de novo
    achado.store(true, Ordering::SeqCst);
    coletor.limpar();
    trab.enviar(Command::Connect {
        attempt: 3,
        download: true,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 3,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    assert_eq!(baixar_calls.load(Ordering::SeqCst), 1);
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn comando_connect_falha_corpo_solta_ia() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let conn = ConexaoFalsa::pronta(Arc::clone(&est));

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(|| Err(DiagError::new("NOCLIP-E99", "corpo", "erro interno"))),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 7,
        download: false,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| !e.is_empty());
    assert_eq!(
        evs,
        vec![Event::Connection {
            attempt: 7,
            state: Connection::Failed {
                text: "Não foi possível iniciar o controle do PC.".into(),
            },
        }]
    );
    assert_eq!(est.lock().unwrap().drops, 1);
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn comando_connect_cancelado_nao_emite_eventos() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let entrou = Arc::new(AtomicBool::new(false));
    let entrou_c = Arc::clone(&entrou);

    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    conn.on_conectar = Box::new(move |_, _, _, c| {
        entrou_c.store(true, Ordering::SeqCst);
        while !c.cancelado() {
            c.esperar(Duration::from_millis(5));
        }
        Err(ModelError::Cancelled)
    });

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    while !entrou.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }
    trab.enviar(Command::Disconnect);
    assert!(trab.encerrar(Duration::from_secs(2)));
    assert!(coletor.eventos().is_empty());
}

#[test]
fn comando_run_sem_conexao_e_disconnect() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let conn = ConexaoFalsa::pronta(Arc::clone(&est));

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    // Run sem conexão
    trab.enviar(Command::Run {
        task: 1,
        text: "abrir".into(),
        mode: Mode::Fazer,
        audio: Some(Wav::de_bytes(vec![1, 2, 3])),
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| !e.is_empty());
    assert_eq!(
        evs,
        vec![Event::Done {
            task: 1,
            kind: DoneKind::Error,
            text: "Conecte a IA para eu trabalhar.".into(),
        }]
    );

    // Conecta e depois Disconnect: solta IA sem evento Connection
    coletor.limpar();
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 1,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    coletor.limpar();
    trab.enviar(Command::Disconnect);
    trab.enviar(Command::Run {
        task: 2,
        text: "depois".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 2, .. }))
    });
    assert_eq!(
        evs,
        vec![Event::Done {
            task: 2,
            kind: DoneKind::Error,
            text: "Conecte a IA para eu trabalhar.".into(),
        }]
    );
    assert_eq!(est.lock().unwrap().drops, 1);
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn comando_run_modos_fazer_manual_mostrar_e_erro_sem_codigo() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let destaques = Arc::new(Mutex::new(Vec::new()));
    let nova_tarefa_calls = Arc::new(AtomicUsize::new(0));
    {
        let mut st = est.lock().unwrap();
        st.respostas.push_back(resp_done("Fazer ok"));
        st.respostas.push_back(resp_click(500, 500, "Clicar"));
        st.respostas.push_back(resp_done("Manual ok"));
        st.respostas.push_back(resp_highlight("Veja aqui"));
    }

    let ds = Arc::clone(&destaques);
    let nt = Arc::clone(&nova_tarefa_calls);
    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(move || {
            Ok(criar_corpo_falso(
                Arc::clone(&ds),
                Arc::new(AtomicUsize::new(0)),
                Arc::clone(&nt),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });

    // Fazer
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 10,
        text: "fazer algo".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Done { task: 10, .. }))
    });
    assert_eq!(
        evs.last(),
        Some(&Event::Done {
            task: 10,
            kind: DoneKind::Done,
            text: "Fazer ok".into(),
        })
    );

    // Manual: pede confirmação antes de clicar
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 11,
        text: "manual algo".into(),
        mode: Mode::Manual,
        audio: None,
    });
    let evs_conf = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Confirm { task: 11, .. }))
    });
    let card_id = evs_conf
        .iter()
        .find_map(|ev| match ev {
            Event::Confirm { task: 11, id, .. } => Some(*id),
            _ => None,
        })
        .unwrap();
    trab.enviar(Command::Answer {
        id: card_id,
        ok: true,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Done { task: 11, .. }))
    });
    assert_eq!(
        evs.last(),
        Some(&Event::Done {
            task: 11,
            kind: DoneKind::Done,
            text: "Manual ok".into(),
        })
    );

    // Mostrar: chama point_out
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 12,
        text: "onde fica".into(),
        mode: Mode::Mostrar,
        audio: None,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Done { task: 12, .. }))
    });
    assert_eq!(
        evs.last(),
        Some(&Event::Done {
            task: 12,
            kind: DoneKind::Done,
            text: "Veja aqui".into(),
        })
    );
    assert_eq!(destaques.lock().unwrap().as_slice(), &["Veja aqui"]);
    assert_eq!(nova_tarefa_calls.load(Ordering::SeqCst), 3);
    assert!(trab.encerrar(Duration::from_secs(2)));

    // Erro de DiagError: só a message, sem código [NOCLIP-E02/capture]
    let coletor2 = Coletor::novo();
    let est2 = Arc::new(Mutex::new(EstadoModelo::novo()));
    let mut trab2 = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor2.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(est2)),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                true,
            ))
        }),
    })
    .unwrap();
    trab2.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor2.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });
    trab2.enviar(Command::Run {
        task: 1,
        text: "capturar".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs = coletor2.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });
    assert_eq!(
        evs.last(),
        Some(&Event::Done {
            task: 1,
            kind: DoneKind::Error,
            text: "Falha na captura.".into(),
        })
    );
    assert!(trab2.encerrar(Duration::from_secs(2)));
}

#[test]
fn comando_quit_drena_run_na_fila_e_ignora_posteriores() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let na_tarefa = Arc::new(AtomicBool::new(false));
    let na_tarefa_c = Arc::clone(&na_tarefa);
    est.lock()
        .unwrap()
        .respostas
        .push_back(Box::new(move |_, c| {
            na_tarefa_c.store(true, Ordering::SeqCst);
            while !c.cancelado() {
                c.esperar(Duration::from_millis(2));
            }
            Err(ModelError::Cancelled)
        }));

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });
    coletor.limpar();

    trab.enviar(Command::Run {
        task: 1,
        text: "t1".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    while !na_tarefa.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }
    trab.enviar(Command::Run {
        task: 2,
        text: "t2".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    trab.enviar(Command::Quit);
    // Comandos depois de Quit não fazem nada
    trab.enviar(Command::Run {
        task: 3,
        text: "t3".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    trab.acordar();

    assert!(trab.encerrar(Duration::from_secs(2)));
    let dones: Vec<u64> = coletor
        .eventos()
        .into_iter()
        .filter_map(|ev| match ev {
            Event::Done {
                task,
                kind: DoneKind::Error,
                ..
            } => Some(task),
            _ => None,
        })
        .collect();
    assert_eq!(dones, vec![1, 2]);
}

#[test]
fn comandos_imediatos_e_medidas() {
    let coletor = Coletor::novo();
    let metrics = Arc::new(Medidas::new());
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let entrou_ask = Arc::new(AtomicBool::new(false));
    let entrou_c = Arc::clone(&entrou_ask);
    let liberar = Arc::new((Mutex::new(false), Condvar::new()));
    let liberar_c = Arc::clone(&liberar);

    {
        let mut st = est.lock().unwrap();
        st.respostas.push_back(Box::new(move |fid, c| {
            entrou_c.store(true, Ordering::SeqCst);
            let (m, cv) = &*liberar_c;
            let mut g = m.lock().unwrap();
            while !*g && !c.cancelado() {
                let (ng, _) = cv.wait_timeout(g, Duration::from_millis(5)).unwrap();
                g = ng;
            }
            Ok(format!(
                r#"{{"frame_id":"{fid}","action":"wait","ms":10,"reason":"Esperando"}}"#
            ))
        }));
        st.respostas.push_back(resp_done("Corrigido!"));
    }

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::clone(&metrics),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    // Sem tarefa em andamento: não fazem nada e não alteram medidas
    trab.enviar(Command::Cancel);
    trab.enviar(Command::Pause);
    trab.enviar(Command::Resume);
    trab.enviar(Command::Steer {
        text: "ignorar".into(),
        audio: None,
    });
    trab.enviar(Command::Answer { id: 1, ok: true });
    assert!(metrics.resumo().contadores.is_empty());

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });

    trab.enviar(Command::Run {
        task: 1,
        text: "original".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    while !entrou_ask.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }

    trab.enviar(Command::Pause);
    trab.enviar(Command::Resume);
    trab.enviar(Command::Steer {
        text: "muda rumo".into(),
        audio: None,
    });
    {
        let (m, cv) = &*liberar;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }

    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });
    assert_eq!(
        evs.last(),
        Some(&Event::Done {
            task: 1,
            kind: DoneKind::Done,
            text: "Corrigido!".into(),
        })
    );

    let cont = |nome: &str| {
        metrics
            .resumo()
            .contadores
            .into_iter()
            .find(|(k, _)| *k == nome)
            .map(|(_, v)| v)
            .unwrap_or(0)
    };
    assert_eq!(cont("tasks_started"), 1);
    assert_eq!(cont("steers"), 1);
    assert_eq!(cont("tasks_cancelled"), 0);
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn ia_morreu_durante_tarefa_emite_disconnected_antes_do_done() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    {
        let mut st = est.lock().unwrap();
        st.morrer_apos_ask = true;
        st.respostas.push_back(resp_done("Terminou bem mas caiu"));
    }

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 42,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 42,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    coletor.limpar();

    trab.enviar(Command::Run {
        task: 1,
        text: "fazer".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });

    let pos_disc = evs
        .iter()
        .position(|ev| {
            *ev == Event::Connection {
                attempt: 42,
                state: Connection::Disconnected,
            }
        })
        .expect("faltou Disconnected");
    let pos_done = evs
        .iter()
        .position(|ev| {
            *ev == Event::Done {
                task: 1,
                kind: DoneKind::Done,
                text: "Terminou bem mas caiu".into(),
            }
        })
        .expect("faltou Done");
    assert!(pos_disc < pos_done);
    assert_eq!(est.lock().unwrap().drops, 1);

    // Próximo Run vê desconectado
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 2,
        text: "outra".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs2 = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 2, .. }))
    });
    assert_eq!(
        evs2,
        vec![Event::Done {
            task: 2,
            kind: DoneKind::Error,
            text: "Conecte a IA para eu trabalhar.".into(),
        }]
    );
    assert!(trab.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 2 e 3. Corridas de Cancel

#[test]
fn cancel_logo_depois_de_run_200_vezes() {
    let coletor = Coletor::novo();
    let metrics = Arc::new(Medidas::new());
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    let est_c = Arc::clone(&est);
    conn.on_conectar = Box::new(move |_, _, _, _| {
        let mut m = ModeloFalso::novo(Arc::clone(&est_c));
        m.label = "Rapido".into();
        Ok(Box::new(m))
    });

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::clone(&metrics),
        emit: coletor.emissor(),
        conexao: Box::new(conn),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });
    coletor.limpar();

    for i in 1..=200u64 {
        if i % 3 == 0 {
            est.lock().unwrap().respostas.push_back(Box::new(|fid, c| {
                let _ = c.esperar(Duration::from_millis(2));
                if c.cancelado() {
                    return Err(ModelError::Cancelled);
                }
                Ok(format!(
                    r#"{{"frame_id":"{fid}","action":"done","reason":"ok"}}"#
                ))
            }));
        }
        trab.enviar(Command::Run {
            task: i,
            text: "tarefa".into(),
            mode: Mode::Fazer,
            audio: None,
        });
        if i % 4 == 1 {
            thread::yield_now();
        }
        trab.enviar(Command::Cancel);
    }

    // Tarefa 201 nunca pode nascer cancelada
    est.lock().unwrap().respostas.clear();
    trab.enviar(Command::Run {
        task: 201,
        text: "ultima".into(),
        mode: Mode::Fazer,
        audio: None,
    });

    let evs = coletor.esperar(Duration::from_secs(10), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Done { task: 201, .. }))
    });
    let dones: Vec<(u64, DoneKind)> = evs
        .iter()
        .filter_map(|ev| match ev {
            Event::Done { task, kind, .. } => Some((*task, *kind)),
            _ => None,
        })
        .collect();
    assert_eq!(dones.len(), 201);
    for (idx, (task, _)) in dones.iter().enumerate() {
        assert_eq!(*task, (idx + 1) as u64);
    }
    assert_eq!(dones[200], (201, DoneKind::Done));
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn run_cancel_run_colados_200_vezes() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });

    for i in 0..200u64 {
        coletor.limpar();
        let t1 = i * 2 + 1;
        let t2 = i * 2 + 2;
        trab.enviar(Command::Run {
            task: t1,
            text: "primeira".into(),
            mode: Mode::Fazer,
            audio: None,
        });
        trab.enviar(Command::Cancel);
        trab.enviar(Command::Run {
            task: t2,
            text: "segunda".into(),
            mode: Mode::Fazer,
            audio: None,
        });
        let evs = coletor.esperar(Duration::from_secs(5), |e| {
            e.iter()
                .any(|ev| matches!(ev, Event::Done { task, .. } if *task == t2))
        });
        let done2 = evs
            .iter()
            .find_map(|ev| match ev {
                Event::Done { task, kind, .. } if *task == t2 => Some(*kind),
                _ => None,
            })
            .unwrap();
        assert_eq!(done2, DoneKind::Done, "falhou na iteracao {i}");
    }
    assert!(trab.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 4. Não bloqueia e encerrar

#[test]
fn enviar_nao_bloqueia_e_encerrar_respeita_prazo() {
    // Parte A: IA travada na resposta (ignora cancelamento até liberarmos)
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let entrou = Arc::new(AtomicBool::new(false));
    let entrou_c = Arc::clone(&entrou);
    let soltar = Arc::new((Mutex::new(false), Condvar::new()));
    let soltar_c = Arc::clone(&soltar);

    est.lock()
        .unwrap()
        .respostas
        .push_back(Box::new(move |fid, _| {
            entrou_c.store(true, Ordering::SeqCst);
            let (m, cv) = &*soltar_c;
            let mut g = m.lock().unwrap();
            while !*g {
                g = cv.wait(g).unwrap();
            }
            Ok(format!(
                r#"{{"frame_id":"{fid}","action":"done","reason":"solto"}}"#
            ))
        }));

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });

    trab.enviar(Command::Run {
        task: 1,
        text: "presa".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    while !entrou.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }

    let mut pior = Duration::ZERO;
    for _ in 0..100 {
        let t0 = Instant::now();
        trab.enviar(Command::Pause);
        let dt = t0.elapsed();
        if dt > pior {
            pior = dt;
        }
    }
    assert!(
        pior <= Duration::from_millis(5),
        "pior enviar com IA presa levou {pior:?}"
    );

    // encerrar(50 ms) com IA travada devolve false sem travar
    let t0 = Instant::now();
    let ok = trab.encerrar(Duration::from_millis(50));
    let dt = t0.elapsed();
    assert!(!ok);
    assert!(
        dt < Duration::from_millis(300),
        "encerrar travou por {dt:?}"
    );

    // Libera a thread travada para não ficar pendente no processo de teste
    {
        let (m, cv) = &*soltar;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }

    // Parte B: conexão presa + encerrar destravada devolve true
    let coletor2 = Coletor::novo();
    let est2 = Arc::new(Mutex::new(EstadoModelo::novo()));
    let entrou_conn = Arc::new(AtomicBool::new(false));
    let entrou_conn_c = Arc::clone(&entrou_conn);
    let mut conn2 = ConexaoFalsa::pronta(est2);
    conn2.on_conectar = Box::new(move |_, _, _, c| {
        entrou_conn_c.store(true, Ordering::SeqCst);
        while !c.cancelado() {
            c.esperar(Duration::from_millis(2));
        }
        Err(ModelError::Cancelled)
    });

    let mut trab2 = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor2.emissor(),
        conexao: Box::new(conn2),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab2.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    while !entrou_conn.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }

    let mut pior_conn = Duration::ZERO;
    for _ in 0..100 {
        let t0 = Instant::now();
        trab2.enviar(Command::Resume);
        let dt = t0.elapsed();
        if dt > pior_conn {
            pior_conn = dt;
        }
    }
    assert!(
        pior_conn <= Duration::from_millis(5),
        "pior enviar com conexão presa levou {pior_conn:?}"
    );
    assert!(trab2.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 5. Answer de cartão anterior

#[test]
fn answer_de_cartao_anterior_nao_responde_cartao_novo() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    {
        let mut st = est.lock().unwrap();
        st.respostas.push_back(resp_click(500, 500, "Clique 1"));
        st.respostas.push_back(resp_click(500, 500, "Clique 2"));
        st.respostas.push_back(resp_done("Fim 2"));
    }

    let mut trab = Trabalhador::iniciar(Pecas {
        config: config_teste(),
        metrics: Arc::new(Medidas::new()),
        emit: coletor.emissor(),
        conexao: Box::new(ConexaoFalsa::pronta(Arc::clone(&est))),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    })
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });

    // Tarefa 1 abre cartão id1
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 1,
        text: "t1".into(),
        mode: Mode::Manual,
        audio: None,
    });
    let evs1 = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Confirm { task: 1, .. }))
    });
    let id1 = evs1
        .iter()
        .find_map(|ev| match ev {
            Event::Confirm { task: 1, id, .. } => Some(*id),
            _ => None,
        })
        .unwrap();
    trab.enviar(Command::Cancel);
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });

    // Tarefa 2 abre cartão id2 != id1
    coletor.limpar();
    trab.enviar(Command::Run {
        task: 2,
        text: "t2".into(),
        mode: Mode::Manual,
        audio: None,
    });
    let evs2 = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter()
            .any(|ev| matches!(ev, Event::Confirm { task: 2, .. }))
    });
    let id2 = evs2
        .iter()
        .find_map(|ev| match ev {
            Event::Confirm { task: 2, id, .. } => Some(*id),
            _ => None,
        })
        .unwrap();
    assert_ne!(id1, id2);

    // Responder com id1 não destrava a tarefa 2
    trab.enviar(Command::Answer { id: id1, ok: true });
    thread::sleep(Duration::from_millis(60));
    assert!(
        !coletor
            .eventos()
            .iter()
            .any(|ev| matches!(ev, Event::Done { task: 2, .. })),
        "Answer com id da tarefa anterior respondeu cartão novo"
    );

    // Responder com id2 conclui a tarefa 2
    trab.enviar(Command::Answer { id: id2, ok: true });
    let evs_fim = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 2, .. }))
    });
    assert_eq!(
        evs_fim.last(),
        Some(&Event::Done {
            task: 2,
            kind: DoneKind::Done,
            text: "Fim 2".into(),
        })
    );
    assert!(trab.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 6. Memória e "continua"

#[test]
fn memoria_continua_persiste_no_ocioso_e_some_no_disconnect() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let conn = ConexaoFalsa::pronta(Arc::clone(&est));

    let mut trab = Trabalhador::iniciar_com_prazo(
        Pecas {
            config: config_teste(),
            metrics: Arc::new(Medidas::new()),
            emit: coletor.emissor(),
            conexao: Box::new(conn),
            corpo: Box::new(|| {
                Ok(criar_corpo_falso(
                    Arc::new(Mutex::new(Vec::new())),
                    Arc::new(AtomicUsize::new(0)),
                    Arc::new(AtomicUsize::new(0)),
                    false,
                ))
            }),
        },
        Duration::from_millis(40),
    )
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 1,
                    state: Connection::Connected { .. }
                }
            )
        })
    });

    // Tarefa 1
    trab.enviar(Command::Run {
        task: 1,
        text: "abrir planilha secreta".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });

    // Tarefa 2 ("continua") vê a conversa
    trab.enviar(Command::Run {
        task: 2,
        text: "continua".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 2, .. }))
    });
    {
        let prompts = &est.lock().unwrap().prompts;
        assert!(prompts[1].contains("abrir planilha secreta"));
    }

    // Espera fechar por ociosidade (Drop contado)
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().drops < 1 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(est.lock().unwrap().drops, 1);

    // Tarefa 3 ("continua") depois do ocioso AINDA vê a conversa
    trab.enviar(Command::Run {
        task: 3,
        text: "continua".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 3, .. }))
    });
    {
        let prompts = &est.lock().unwrap().prompts;
        assert!(prompts[2].contains("abrir planilha secreta"));
    }

    // Disconnect + Connect: memória é apagada
    trab.enviar(Command::Disconnect);
    trab.enviar(Command::Connect {
        attempt: 2,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 2,
                    state: Connection::Connected { .. }
                }
            )
        })
    });

    // Tarefa 4 ("continua") NÃO vê a conversa anterior
    trab.enviar(Command::Run {
        task: 4,
        text: "continua".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 4, .. }))
    });
    {
        let prompts = &est.lock().unwrap().prompts;
        assert!(!prompts[3].contains("abrir planilha secreta"));
    }
    assert!(trab.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 7. Fechar parada e reabrir

#[test]
fn fechar_parada_solta_model_reabre_no_run_e_no_acordar() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let falhar_conectar = Arc::new(AtomicBool::new(false));
    let fc = Arc::clone(&falhar_conectar);

    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    let loc_calls = Arc::clone(&conn.localizar_calls);
    let bai_calls = Arc::clone(&conn.baixar_calls);
    let con_calls = Arc::clone(&conn.conectar_calls);
    let pode_entrar_hist = Arc::clone(&conn.pode_entrar_hist);
    let est_c = Arc::clone(&est);
    conn.on_conectar = Box::new(move |_, _, _, _| {
        if fc.load(Ordering::SeqCst) {
            return Err(ModelError::Login("Precisa fazer login.".into()));
        }
        Ok(Box::new(ModeloFalso::novo(Arc::clone(&est_c))))
    });

    let mut trab = Trabalhador::iniciar_com_prazo(
        Pecas {
            config: config_teste(),
            metrics: Arc::new(Medidas::new()),
            emit: coletor.emissor(),
            conexao: Box::new(conn),
            corpo: Box::new(|| {
                Ok(criar_corpo_falso(
                    Arc::new(Mutex::new(Vec::new())),
                    Arc::new(AtomicUsize::new(0)),
                    Arc::new(AtomicUsize::new(0)),
                    false,
                ))
            }),
        },
        Duration::from_millis(50),
    )
    .unwrap();

    // Connect inicial: localizar=1, conectar=1 (pode_entrar=true)
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    attempt: 1,
                    state: Connection::Connected { .. }
                }
            )
        })
    });
    coletor.limpar();

    // Vários acordar seguidos com IA aberta não abrem de novo
    trab.acordar();
    trab.acordar();
    trab.acordar();
    thread::sleep(Duration::from_millis(20));
    assert_eq!(con_calls.load(Ordering::SeqCst), 1);

    // Deixa vencer o prazo ocioso -> Model é dropado sem evento!
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().drops < 1 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(est.lock().unwrap().drops, 1);
    assert!(coletor.eventos().is_empty());

    // 1) acordar com falha fica calado e não desconecta
    falhar_conectar.store(true, Ordering::SeqCst);
    trab.acordar();
    let fim = Instant::now() + Duration::from_secs(2);
    while con_calls.load(Ordering::SeqCst) < 2 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    thread::sleep(Duration::from_millis(15));
    assert!(coletor.eventos().is_empty());

    // 2) acordar com sucesso reabre sem baixar e com pode_entrar=false
    falhar_conectar.store(false, Ordering::SeqCst);
    trab.acordar();
    trab.acordar(); // duplicado não enfileira outro
    let fim = Instant::now() + Duration::from_secs(2);
    while con_calls.load(Ordering::SeqCst) < 3 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(coletor.eventos().is_empty());

    // Deixa fechar parada de novo (drops == 2)
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().drops < 2 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(est.lock().unwrap().drops, 2);

    // 3) Run reabre emitindo Activity("Reabrindo a IA…", Globo, Pensando)
    trab.enviar(Command::Run {
        task: 1,
        text: "oi".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });
    assert_eq!(
        evs[0],
        Event::Activity {
            task: 1,
            text: "Reabrindo a IA…".into(),
            icon: Some(Icon::Globo),
            phase: Phase::Pensando,
        }
    );
    assert!(matches!(
        evs.last(),
        Some(Event::Done {
            task: 1,
            kind: DoneKind::Done,
            ..
        })
    ));

    // Deixa fechar parada de novo (drops == 3)
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().drops < 3 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(est.lock().unwrap().drops, 3);

    // 4) Run que não consegue reabrir -> Disconnected e depois Done de erro com o texto
    coletor.limpar();
    falhar_conectar.store(true, Ordering::SeqCst);
    trab.enviar(Command::Run {
        task: 2,
        text: "falha".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    let evs_falha = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 2, .. }))
    });
    assert_eq!(
        evs_falha,
        vec![
            Event::Activity {
                task: 2,
                text: "Reabrindo a IA…".into(),
                icon: Some(Icon::Globo),
                phase: Phase::Pensando,
            },
            Event::Connection {
                attempt: 1,
                state: Connection::Disconnected,
            },
            Event::Done {
                task: 2,
                kind: DoneKind::Error,
                text: "Precisa fazer login.".into(),
            },
        ]
    );

    assert_eq!(bai_calls.load(Ordering::SeqCst), 0);
    assert_eq!(loc_calls.load(Ordering::SeqCst), 5);
    assert_eq!(con_calls.load(Ordering::SeqCst), 5);
    assert_eq!(
        *pode_entrar_hist.lock().unwrap(),
        vec![true, false, false, false, false]
    );
    assert!(trab.encerrar(Duration::from_secs(2)));
}

#[test]
fn cancel_interrompe_reabertura_no_run() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let primeira = Arc::new(AtomicBool::new(true));
    let primeira_c = Arc::clone(&primeira);
    let reabrindo = Arc::new(AtomicBool::new(false));
    let reabrindo_c = Arc::clone(&reabrindo);

    let mut conn = ConexaoFalsa::pronta(Arc::clone(&est));
    let est_c = Arc::clone(&est);
    conn.on_conectar = Box::new(move |_, pode_entrar, _, c| {
        if primeira_c.swap(false, Ordering::SeqCst) {
            assert!(pode_entrar);
            return Ok(Box::new(ModeloFalso::novo(Arc::clone(&est_c))));
        }
        assert!(!pode_entrar);
        reabrindo_c.store(true, Ordering::SeqCst);
        while !c.cancelado() {
            c.esperar(Duration::from_millis(2));
        }
        Err(ModelError::Cancelled)
    });

    let mut trab = Trabalhador::iniciar_com_prazo(
        Pecas {
            config: config_teste(),
            metrics: Arc::new(Medidas::new()),
            emit: coletor.emissor(),
            conexao: Box::new(conn),
            corpo: Box::new(|| {
                Ok(criar_corpo_falso(
                    Arc::new(Mutex::new(Vec::new())),
                    Arc::new(AtomicUsize::new(0)),
                    Arc::new(AtomicUsize::new(0)),
                    false,
                ))
            }),
        },
        Duration::from_millis(30),
    )
    .unwrap();

    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| {
            matches!(
                ev,
                Event::Connection {
                    state: Connection::Connected { .. },
                    ..
                }
            )
        })
    });
    let fim = Instant::now() + Duration::from_secs(2);
    while est.lock().unwrap().drops < 1 && Instant::now() < fim {
        thread::sleep(Duration::from_millis(5));
    }
    coletor.limpar();

    trab.enviar(Command::Run {
        task: 1,
        text: "cancelar reabertura".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    while !reabrindo.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }
    trab.enviar(Command::Cancel);

    let evs = coletor.esperar(Duration::from_secs(2), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
    });
    assert_eq!(
        evs,
        vec![
            Event::Activity {
                task: 1,
                text: "Reabrindo a IA…".into(),
                icon: Some(Icon::Globo),
                phase: Phase::Pensando,
            },
            Event::Done {
                task: 1,
                kind: DoneKind::Error,
                text: "Cancelado pelo usuário.".into(),
            },
        ]
    );
    assert!(trab.encerrar(Duration::from_secs(2)));
}

// --------------------------------------------------------------------------- 8. 50 ciclos sem sobrar threads

fn contar_threads_processo() -> usize {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };

    let pid = std::process::id();
    // SAFETY: API Win32 padrão de snapshot de threads; handle é fechado ao final.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0).unwrap();
        let mut entry = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut total = 0usize;
        if Thread32First(snap, &mut entry).is_ok() {
            loop {
                if entry.th32OwnerProcessID == pid {
                    total += 1;
                }
                if Thread32Next(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        total
    }
}

#[test]
fn cinquenta_ciclos_sem_sobrar_threads() {
    let rodar_um_ciclo = || {
        let coletor = Coletor::novo();
        let est = Arc::new(Mutex::new(EstadoModelo::novo()));
        let mut trab = Trabalhador::iniciar(Pecas {
            config: config_teste(),
            metrics: Arc::new(Medidas::new()),
            emit: coletor.emissor(),
            conexao: Box::new(ConexaoFalsa::pronta(est)),
            corpo: Box::new(|| {
                Ok(criar_corpo_falso(
                    Arc::new(Mutex::new(Vec::new())),
                    Arc::new(AtomicUsize::new(0)),
                    Arc::new(AtomicUsize::new(0)),
                    false,
                ))
            }),
        })
        .unwrap();

        trab.enviar(Command::Connect {
            attempt: 1,
            download: false,
        });
        coletor.esperar(Duration::from_secs(2), |e| {
            e.iter().any(|ev| {
                matches!(
                    ev,
                    Event::Connection {
                        state: Connection::Connected { .. },
                        ..
                    }
                )
            })
        });
        trab.enviar(Command::Run {
            task: 1,
            text: "ciclo".into(),
            mode: Mode::Fazer,
            audio: None,
        });
        coletor.esperar(Duration::from_secs(2), |e| {
            e.iter().any(|ev| matches!(ev, Event::Done { task: 1, .. }))
        });
        assert!(trab.encerrar(Duration::from_secs(2)));
    };

    // Aquecimento para estabilizar threads do runtime de testes
    rodar_um_ciclo();
    let antes = contar_threads_processo();
    for _ in 0..50 {
        rodar_um_ciclo();
    }
    let depois = contar_threads_processo();
    assert!(
        depois <= antes,
        "sobraram threads: antes={antes}, depois={depois}"
    );
}

// --------------------------------------------------------------------------- 9. ia.rs (ConexaoReal)

fn pasta_temp(nome: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("noclip_ia_{nome}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn exemplo_falso(nome: &str) -> PathBuf {
    let exe_teste = std::env::current_exe().unwrap();
    let candidato = exe_teste
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("{nome}.exe"));
    if candidato.is_file() {
        return candidato;
    }
    let out = std::process::Command::new("cargo")
        .args([
            "build",
            "-p",
            "noclip-win",
            "--example",
            nome,
            "--locked",
            "--message-format=json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "falha ao compilar exemplo {nome}");
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .find_map(|v| v["executable"].as_str().map(PathBuf::from))
        .unwrap()
}

fn gemini_falso_exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| exemplo_falso("gemini_falso")).as_path()
}

fn claude_falso_exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| exemplo_falso("claude_falso")).as_path()
}

fn codex_falso_exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| exemplo_falso("codex_falso")).as_path()
}

fn config_gemini() -> Arc<Config> {
    let mut cfg = Config::default();
    cfg.agent_provider = "gemini".into();
    Arc::new(cfg)
}

#[test]
fn conexao_real_falta_e_baixar_com_pastas_vazias() {
    let dir = pasta_temp("falta");
    let trab = dir.join("trabalho");
    std::fs::create_dir_all(&trab).unwrap();

    // Gemini: can_download = true, texto vazio
    let cfg_g = config_gemini();
    let mut cg = ConexaoReal::nova(cfg_g, dir.clone(), trab.clone());
    assert_eq!(cg.falta(), (String::new(), true));
    let cancelado = Cancelamento::novo();
    cancelado.cancelar();
    assert_eq!(cg.localizar(&cancelado), None);

    // Claude: can_download = false
    let mut c_cfg = Config::default();
    c_cfg.agent_provider = "claude".into();
    let mut cc = ConexaoReal::nova(Arc::new(c_cfg), dir.clone(), trab.clone());
    assert_eq!(cc.falta(), ("O Claude não está neste PC.".into(), false));
    assert!(cc.baixar(&mut |_| {}, &Cancelamento::novo()).is_err());

    // Codex: can_download = false
    let mut x_cfg = Config::default();
    x_cfg.agent_provider = "codex".into();
    let mut cx = ConexaoReal::nova(Arc::new(x_cfg), dir.clone(), trab);
    assert_eq!(cx.falta(), ("O Codex não está neste PC.".into(), false));
    assert!(cx.baixar(&mut |_| {}, &Cancelamento::novo()).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn conexao_real_conectar_com_falsos() {
    let dir = pasta_temp("falsos");
    let cancel = Cancelamento::novo();

    // Gemini falso: pode_entrar=true conecta normalmente
    let trab_g = dir.join("g");
    std::fs::create_dir_all(&trab_g).unwrap();
    let mut cg = ConexaoReal::nova(config_gemini(), dir.clone(), trab_g);
    let m_g = cg
        .conectar(gemini_falso_exe(), true, &mut |_| {}, &cancel)
        .unwrap();
    assert!(m_g.alive());
    drop(m_g);

    // Gemini falso: pode_entrar=false usa reconnect (recusa quando pede login)
    let trab_g_login = dir.join("login");
    std::fs::create_dir_all(&trab_g_login).unwrap();
    let mut cg_login = ConexaoReal::nova(config_gemini(), dir.clone(), trab_g_login);
    let mut avisos = Vec::new();
    let err = cg_login
        .conectar(
            gemini_falso_exe(),
            false,
            &mut |s| avisos.push(s.to_owned()),
            &cancel,
        )
        .err()
        .expect("reconnect deveria falhar quando precisa de login");
    assert!(matches!(err, ModelError::Gone(_)));
    assert!(avisos.is_empty());

    // Claude falso
    let trab_c = dir.join("c");
    std::fs::create_dir_all(&trab_c).unwrap();
    let mut cfg_c = Config::default();
    cfg_c.agent_provider = "claude".into();
    let mut cc = ConexaoReal::nova(Arc::new(cfg_c), dir.clone(), trab_c);
    let m_c = cc
        .conectar(claude_falso_exe(), true, &mut |_| {}, &cancel)
        .unwrap();
    assert!(m_c.alive());
    drop(m_c);

    // Codex falso
    let trab_x = dir.join("x");
    std::fs::create_dir_all(&trab_x).unwrap();
    let mut cfg_x = Config::default();
    cfg_x.agent_provider = "codex".into();
    let mut cx = ConexaoReal::nova(Arc::new(cfg_x), dir.clone(), trab_x);
    let m_x = cx
        .conectar(codex_falso_exe(), true, &mut |_| {}, &cancel)
        .unwrap();
    assert!(m_x.alive());
    drop(m_x);

    let _ = std::fs::remove_dir_all(&dir);
}

// --------------------------------------------------------------------------- somados na revisão

fn pecas(emit: Box<dyn Fn(Event) + Send>, conn: ConexaoFalsa, metrics: &Arc<Medidas>) -> Pecas {
    Pecas {
        config: config_teste(),
        metrics: Arc::clone(metrics),
        emit,
        conexao: Box::new(conn),
        corpo: Box::new(|| {
            Ok(criar_corpo_falso(
                Arc::new(Mutex::new(Vec::new())),
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicUsize::new(0)),
                false,
            ))
        }),
    }
}

#[test]
fn comando_que_chega_junto_com_o_done_nao_acha_tarefa() {
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    let metrics = Arc::new(Medidas::new());
    let (avisou, no_done) = std::sync::mpsc::channel();
    let (liberar, liberado) = std::sync::mpsc::channel::<()>();
    let emit = Box::new(move |ev: Event| {
        if matches!(ev, Event::Done { .. }) {
            avisou.send(()).unwrap();
            liberado.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    });
    let mut trab = Trabalhador::iniciar(pecas(emit, ConexaoFalsa::pronta(est), &metrics)).unwrap();
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    trab.enviar(Command::Run {
        task: 1,
        text: "abrir".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    no_done.recv_timeout(Duration::from_secs(5)).unwrap();

    trab.enviar(Command::Steer {
        text: "tarde demais".into(),
        audio: None,
    });
    trab.enviar(Command::Cancel);
    liberar.send(()).unwrap();

    assert!(trab.encerrar(Duration::from_secs(5)));
    let contou = |nome| metrics.resumo().contadores.iter().any(|(n, _)| *n == nome);
    assert!(contou("tasks_started"));
    assert!(!contou("steers"));
    assert!(!contou("tasks_cancelled"));
}

#[test]
fn erro_de_uma_tentativa_cancelada_nao_aparece() {
    let coletor = Coletor::novo();
    let entrou = Arc::new(AtomicBool::new(false));
    let na_conexao = Arc::clone(&entrou);
    let mut conn = ConexaoFalsa::pronta(Arc::new(Mutex::new(EstadoModelo::novo())));
    conn.on_conectar = Box::new(move |_, _, avisar, c| {
        na_conexao.store(true, Ordering::SeqCst);
        c.esperar(Duration::from_secs(5));
        avisar("Quase lá…");
        Err(ModelError::Gone("caiu".into()))
    });
    let mut trab =
        Trabalhador::iniciar(pecas(coletor.emissor(), conn, &Arc::new(Medidas::new()))).unwrap();
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    while !entrou.load(Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(2));
    }
    trab.enviar(Command::Disconnect);

    assert!(trab.encerrar(Duration::from_secs(5)));
    assert!(coletor.eventos().is_empty());
}

#[test]
fn prazo_parado_conta_do_fim_da_tarefa() {
    let coletor = Coletor::novo();
    let est = Arc::new(Mutex::new(EstadoModelo::novo()));
    est.lock().unwrap().respostas.push_back(Box::new(|fid, _| {
        thread::sleep(Duration::from_millis(1200));
        Ok(format!(
            r#"{{"frame_id":"{fid}","action":"done","reason":"Feito."}}"#
        ))
    }));
    let conn = ConexaoFalsa::pronta(Arc::clone(&est));
    let mut trab = Trabalhador::iniciar_com_prazo(
        pecas(coletor.emissor(), conn, &Arc::new(Medidas::new())),
        Duration::from_secs(1),
    )
    .unwrap();
    trab.enviar(Command::Connect {
        attempt: 1,
        download: false,
    });
    trab.enviar(Command::Run {
        task: 1,
        text: "abrir".into(),
        mode: Mode::Fazer,
        audio: None,
    });
    coletor.esperar(Duration::from_secs(10), |e| {
        e.iter().any(|ev| matches!(ev, Event::Done { .. }))
    });

    thread::sleep(Duration::from_millis(200));
    assert_eq!(est.lock().unwrap().drops, 0);
    assert!(trab.encerrar(Duration::from_secs(5)));
}

#[test]
fn conectar_indica_instalacao_ou_login() {
    for (ausente, state) in [
        (true, Connection::PrecisaInstalar),
        (false, Connection::PrecisaEntrar),
    ] {
        let coletor = Coletor::novo();
        let mut conn = ConexaoFalsa::pronta(Arc::new(Mutex::new(EstadoModelo::novo())));
        conn.can_download = false;
        conn.on_localizar = Box::new(move |_| (!ausente).then(|| PathBuf::from("falso.exe")));
        conn.on_conectar = Box::new(|_, _, _, _| Err(ModelError::Login("Entre.".into())));
        let mut trab =
            Trabalhador::iniciar(pecas(coletor.emissor(), conn, &Arc::new(Medidas::new())))
                .unwrap();
        trab.enviar(Command::Connect {
            attempt: 1,
            download: false,
        });
        let esperado = Event::Connection { attempt: 1, state };
        coletor.esperar(Duration::from_secs(2), |e| e.contains(&esperado));
        assert!(trab.encerrar(Duration::from_secs(2)));
    }
}
