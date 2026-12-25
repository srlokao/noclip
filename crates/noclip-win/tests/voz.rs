#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use noclip_core::voz::{BYTES_PER_SECOND, MIN_BYTES, rms_level};
use noclip_win::voz::{AparelhoVoz, Espera, NUM_PEDACOS, Situacao, TAMANHO_PEDACO, VoiceRecorder};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, GetProcessHandleCount,
};

fn dentro_do_prazo(rodada: impl Fn() -> Result<(), String>) {
    let mut erros = Vec::new();
    for _ in 0..3 {
        match rodada() {
            Ok(()) => return,
            Err(erro) => {
                eprintln!("[prazo] {erro}");
                erros.push(erro);
            }
        }
    }
    panic!("fora do prazo nas três rodadas: {erros:?}");
}

fn contar_handles_atual() -> u32 {
    let mut n = 0u32;
    // SAFETY: consulta a contagem de handles do próprio processo.
    let _ = unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut n) };
    n
}

fn contar_threads_atual() -> usize {
    // SAFETY: snapshot somente leitura das threads do sistema.
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }) else {
        return 0;
    };
    // SAFETY: obtém PID do próprio processo.
    let meu_pid = unsafe { GetCurrentProcessId() };
    let mut entry = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut count = 0usize;
    // SAFETY: `snap` é válido e `entry.dwSize` foi inicializado.
    if unsafe { Thread32First(snap, &mut entry) }.is_ok() {
        loop {
            if entry.th32OwnerProcessID == meu_pid {
                count += 1;
            }
            // SAFETY: iteração sobre o mesmo snapshot válido.
            if unsafe { Thread32Next(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    // SAFETY: fecha o handle do snapshot.
    let _ = unsafe { CloseHandle(snap) };
    count
}

fn esperar_situacao(
    rec: &VoiceRecorder,
    alvo: impl Fn(&Situacao) -> bool,
    prazo: Duration,
) -> bool {
    let limite = Instant::now() + prazo;
    while Instant::now() < limite {
        if alvo(&rec.situacao()) {
            return true;
        }
        thread::sleep(Duration::from_millis(2));
    }
    alvo(&rec.situacao())
}

fn som_constante(amostra: i16, bytes: usize) -> Vec<u8> {
    let par = amostra.to_le_bytes();
    let mut out = Vec::with_capacity(bytes);
    for i in 0..bytes {
        out.push(par[i % 2]);
    }
    out
}

// ===========================================================================
// Aparelho falso configurável (nunca abre o microfone real)
// ===========================================================================

struct SlotFalso {
    dados: Vec<u8>,
    gravados: usize,
    pronto: bool,
}

struct EstadoFalso {
    slots: Vec<SlotFalso>,
    sinalizado: bool,
    aberto: bool,
    comecou: bool,
    parou: bool,
    fechou: bool,
    parou_antes_de_fechar: bool,
    entregou_apos_parar: bool,
    entregas: usize,
    esperas: usize,
    zeragens: usize,
    sujo_ao_reentregar: bool,
    sujo_ao_fechar: bool,
    threads: Vec<ThreadId>,
    pedaco_parcial_ao_parar: Option<Vec<u8>>,
    fila_entregue: VecDeque<usize>,
    falhar_entrega_na: Option<usize>,
    travar_fechar: bool,
    liberar_fechar: bool,
}

impl EstadoFalso {
    fn novo() -> Self {
        Self {
            slots: Vec::new(),
            sinalizado: false,
            aberto: false,
            comecou: false,
            parou: false,
            fechou: false,
            parou_antes_de_fechar: false,
            entregou_apos_parar: false,
            entregas: 0,
            esperas: 0,
            zeragens: 0,
            sujo_ao_reentregar: false,
            sujo_ao_fechar: false,
            threads: Vec::new(),
            pedaco_parcial_ao_parar: None,
            fila_entregue: VecDeque::new(),
            falhar_entrega_na: None,
            travar_fechar: false,
            liberar_fechar: false,
        }
    }

    fn registrar_thread(&mut self) {
        self.threads.push(thread::current().id());
    }
}

#[derive(Clone)]
struct ControleFalso {
    inner: Arc<(Mutex<EstadoFalso>, Condvar)>,
}

impl ControleFalso {
    fn novo() -> Self {
        Self {
            inner: Arc::new((Mutex::new(EstadoFalso::novo()), Condvar::new())),
        }
    }

    fn entregar_som(&self, bytes: &[u8]) {
        let (lock, cvar) = &*self.inner;
        let mut g = lock.lock().unwrap();
        let idx = g
            .fila_entregue
            .pop_front()
            .expect("nenhum buffer disponível na fila do aparelho falso");
        let n = bytes.len().min(g.slots[idx].dados.len());
        g.slots[idx].dados[..n].copy_from_slice(&bytes[..n]);
        g.slots[idx].gravados = n;
        g.slots[idx].pronto = true;
        g.sinalizado = true;
        cvar.notify_all();
    }

    fn marcar_prontos_juntos(&self, lotes: &[(usize, &[u8])]) {
        let (lock, cvar) = &*self.inner;
        let mut g = lock.lock().unwrap();
        for &(idx, bytes) in lotes {
            g.fila_entregue.retain(|&x| x != idx);
            let n = bytes.len().min(g.slots[idx].dados.len());
            g.slots[idx].dados[..n].copy_from_slice(&bytes[..n]);
            g.slots[idx].gravados = n;
            g.slots[idx].pronto = true;
        }
        g.sinalizado = true;
        cvar.notify_all();
    }

    fn aguardar_entregas(&self, minimo: usize, prazo: Duration) -> bool {
        let (lock, cvar) = &*self.inner;
        let limite = Instant::now() + prazo;
        let mut g = lock.lock().unwrap();
        while g.entregas < minimo {
            let rest = limite.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return false;
            }
            let (ng, res) = cvar.wait_timeout(g, rest).unwrap();
            g = ng;
            if res.timed_out() {
                return g.entregas >= minimo;
            }
        }
        true
    }

    fn aguardar_fechar(&self, prazo: Duration) -> bool {
        let (lock, cvar) = &*self.inner;
        let limite = Instant::now() + prazo;
        let mut g = lock.lock().unwrap();
        while !g.fechou {
            let rest = limite.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return false;
            }
            let (ng, res) = cvar.wait_timeout(g, rest).unwrap();
            g = ng;
            if res.timed_out() {
                return g.fechou;
            }
        }
        true
    }

    fn liberar_fechar(&self) {
        let (lock, cvar) = &*self.inner;
        let mut g = lock.lock().unwrap();
        g.liberar_fechar = true;
        cvar.notify_all();
    }
}

#[derive(Clone, Default)]
struct ConfigFalso {
    atraso_abrir: Duration,
    erro_abrir: Option<u32>,
    falhar_entrega_na: Option<usize>,
    pedaco_parcial_ao_parar: Option<Vec<u8>>,
    travar_fechar: bool,
}

struct AparelhoFalso {
    ctrl: ControleFalso,
    cfg: ConfigFalso,
    copia_local: Vec<Vec<u8>>,
}

impl AparelhoFalso {
    fn novo(ctrl: ControleFalso, cfg: ConfigFalso) -> Self {
        {
            let mut g = ctrl.inner.0.lock().unwrap();
            g.falhar_entrega_na = cfg.falhar_entrega_na;
            g.pedaco_parcial_ao_parar = cfg.pedaco_parcial_ao_parar.clone();
            g.travar_fechar = cfg.travar_fechar;
        }
        Self {
            ctrl,
            cfg,
            copia_local: Vec::new(),
        }
    }
}

impl AparelhoVoz for AparelhoFalso {
    fn abrir(&mut self, num_pedacos: usize, tam_pedaco: usize) -> Result<(), u32> {
        {
            let mut g = self.ctrl.inner.0.lock().unwrap();
            g.registrar_thread();
        }
        if !self.cfg.atraso_abrir.is_zero() {
            thread::sleep(self.cfg.atraso_abrir);
        }
        if let Some(code) = self.cfg.erro_abrir {
            return Err(code);
        }
        let mut g = self.ctrl.inner.0.lock().unwrap();
        g.slots = (0..num_pedacos)
            .map(|_| SlotFalso {
                dados: vec![0u8; tam_pedaco],
                gravados: 0,
                pronto: false,
            })
            .collect();
        self.copia_local = (0..num_pedacos).map(|_| vec![0u8; tam_pedaco]).collect();
        g.aberto = true;
        Ok(())
    }

    fn despertador(&self) -> Arc<dyn Fn() + Send + Sync> {
        let inner = Arc::clone(&self.ctrl.inner);
        Arc::new(move || {
            let (lock, cvar) = &*inner;
            if let Ok(mut g) = lock.lock() {
                g.sinalizado = true;
                cvar.notify_all();
            }
        })
    }

    fn entregar_pedaco(&mut self, indice: usize) -> Result<(), u32> {
        let (lock, cvar) = &*self.ctrl.inner;
        let mut g = lock.lock().unwrap();
        g.registrar_thread();
        if g.parou {
            g.entregou_apos_parar = true;
        }
        if g.slots[indice].dados.iter().any(|&b| b != 0) {
            g.sujo_ao_reentregar = true;
        }
        g.entregas += 1;
        let n = g.entregas;
        if g.falhar_entrega_na == Some(n) {
            return Err(6);
        }
        g.slots[indice].gravados = 0;
        g.slots[indice].pronto = false;
        g.fila_entregue.push_back(indice);
        cvar.notify_all();
        Ok(())
    }

    fn comecar(&mut self) -> Result<(), u32> {
        let mut g = self.ctrl.inner.0.lock().unwrap();
        g.registrar_thread();
        g.comecou = true;
        Ok(())
    }

    fn esperar(&mut self, prazo: Duration) -> Espera {
        let (lock, cvar) = &*self.ctrl.inner;
        let mut g = lock.lock().unwrap();
        g.registrar_thread();
        g.esperas += 1;
        if g.sinalizado {
            g.sinalizado = false;
            return Espera::Sinalizado;
        }
        let (mut g, res) = cvar.wait_timeout(g, prazo).unwrap();
        if g.sinalizado {
            g.sinalizado = false;
            Espera::Sinalizado
        } else if res.timed_out() {
            Espera::PrazoEsgotado
        } else {
            Espera::Sinalizado
        }
    }

    fn pedaco_pronto(&mut self, indice: usize) -> Option<&[u8]> {
        let mut g = self.ctrl.inner.0.lock().unwrap();
        g.registrar_thread();
        let slot = g.slots.get(indice)?;
        if !slot.pronto {
            return None;
        }
        let n = slot.gravados.min(slot.dados.len());
        self.copia_local[indice][..n].copy_from_slice(&slot.dados[..n]);
        Some(&self.copia_local[indice][..n])
    }

    fn zerar_pedaco(&mut self, indice: usize) {
        let mut g = self.ctrl.inner.0.lock().unwrap();
        g.registrar_thread();
        g.zeragens += 1;
        if let Some(slot) = g.slots.get_mut(indice) {
            slot.dados.fill(0);
            slot.gravados = 0;
            slot.pronto = false;
        }
        if let Some(local) = self.copia_local.get_mut(indice) {
            local.fill(0);
        }
    }

    fn parar(&mut self) {
        let mut g = self.ctrl.inner.0.lock().unwrap();
        g.registrar_thread();
        g.parou = true;
        if let Some(parcial) = g.pedaco_parcial_ao_parar.take()
            && let Some(idx) = g.fila_entregue.pop_front()
        {
            let n = parcial.len().min(g.slots[idx].dados.len());
            g.slots[idx].dados[..n].copy_from_slice(&parcial[..n]);
            g.slots[idx].gravados = n;
            g.slots[idx].pronto = true;
        }
    }

    fn fechar(&mut self) {
        let (lock, cvar) = &*self.ctrl.inner;
        let travar = {
            let mut g = lock.lock().unwrap();
            g.registrar_thread();
            g.parou_antes_de_fechar = g.parou;
            if g.slots
                .iter()
                .any(|s| !s.pronto && s.dados.iter().any(|&b| b != 0))
            {
                g.sujo_ao_fechar = true;
            }
            g.travar_fechar
        };
        if travar {
            let mut g = lock.lock().unwrap();
            while !g.liberar_fechar {
                g = cvar.wait(g).unwrap();
            }
        }
        let mut g = lock.lock().unwrap();
        g.fechou = true;
        cvar.notify_all();
    }
}

fn gravador_com_controle(cfg: ConfigFalso) -> (VoiceRecorder, ControleFalso) {
    let ctrl = ControleFalso::novo();
    let ctrl_f = ctrl.clone();
    let rec = VoiceRecorder::com_fabrica(move || {
        Box::new(AparelhoFalso::novo(ctrl_f.clone(), cfg.clone()))
    });
    (rec, ctrl)
}

// ===========================================================================
// Decisão 1: uma thread só, dorme no evento, só existe durante a gravação
// ===========================================================================

#[test]
fn decisao_1_thread_unica_e_dorme_no_evento() {
    let caller_id = thread::current().id();
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    assert_eq!(rec.situacao(), Situacao::Parado);
    assert_eq!(rec.level(), 0.0);

    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    // Fica ocioso por 120 ms: deve dormir no evento, sem laço de espera curta.
    thread::sleep(Duration::from_millis(120));
    let esperas_ocioso = ctrl.inner.0.lock().unwrap().esperas;
    assert!(
        esperas_ocioso <= 3,
        "não deve girar em laço curto: esperas={esperas_ocioso}"
    );

    let pedaco = som_constante(4000, TAMANHO_PEDACO);
    for i in 0..4 {
        ctrl.entregar_som(&pedaco);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }
    assert!(
        (rec.level() - rms_level(&pedaco)).abs() < 1e-12,
        "level deveria refletir o último pedaço"
    );

    let wav = rec.stop().expect("deveria devolver WAV");
    assert_eq!(wav.len(), 44 + 4 * TAMANHO_PEDACO);
    assert_eq!(rec.situacao(), Situacao::Parado);
    assert_eq!(rec.level(), 0.0);

    let g = ctrl.inner.0.lock().unwrap();
    assert!(!g.threads.is_empty());
    let worker_id = g.threads[0];
    assert_ne!(
        worker_id, caller_id,
        "aparelho deve rodar em thread própria"
    );
    assert!(
        g.threads.iter().all(|&id| id == worker_id),
        "todas as chamadas ao aparelho devem ocorrer na mesma thread"
    );
    assert!(g.parou_antes_de_fechar);
    assert!(!g.entregou_apos_parar);
}

// ===========================================================================
// Decisão 2 e 10: start volta na hora, Abrindo/Falhou/NOCLIP-E12, start cancela anterior
// ===========================================================================

#[test]
fn decisao_2_start_volta_na_hora_e_reporta_falha_noclip_e12() {
    dentro_do_prazo(|| {
        let cfg = ConfigFalso {
            atraso_abrir: Duration::from_millis(150),
            ..Default::default()
        };
        let (mut rec, _ctrl) = gravador_com_controle(cfg);
        let t0 = Instant::now();
        rec.start(Duration::from_secs(5));
        let dt = t0.elapsed();
        let sit = rec.situacao();
        rec.cancel();
        if dt >= Duration::from_millis(50) {
            return Err(format!("start levou {} ms", dt.as_millis()));
        }
        assert_eq!(sit, Situacao::Abrindo);
        Ok(())
    });

    // Falha ao abrir -> Situacao::Falhou com NOCLIP-E12, etapa voz, texto padrão e código
    let cfg_err = ConfigFalso {
        erro_abrir: Some(4),
        ..Default::default()
    };
    let (mut rec, _ctrl) = gravador_com_controle(cfg_err);
    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| matches!(s, Situacao::Falhou(_)),
        Duration::from_secs(2)
    ));
    let Situacao::Falhou(err) = rec.situacao() else {
        panic!("esperava Falhou");
    };
    assert_eq!(err.code, "NOCLIP-E12");
    assert_eq!(err.stage, "voz");
    assert!(err.message.contains("Não foi possível abrir o microfone."));
    assert!(err.message.contains('4'));
    assert_eq!(rec.level(), 0.0);
    assert!(rec.stop().is_none());
    assert_eq!(rec.situacao(), Situacao::Parado);
}

#[test]
fn decisao_2_start_durante_gravacao_cancela_anterior() {
    let c1 = ControleFalso::novo();
    let c2 = ControleFalso::novo();
    let fila_ctrls = Arc::new(Mutex::new(VecDeque::from([c1.clone(), c2.clone()])));

    let mut rec = VoiceRecorder::com_fabrica(move || {
        let ctrl = fila_ctrls.lock().unwrap().pop_front().unwrap();
        Box::new(AparelhoFalso::novo(ctrl, ConfigFalso::default()))
    });

    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));
    let antigo = som_constante(1000, TAMANHO_PEDACO);
    for i in 0..4 {
        c1.entregar_som(&antigo);
        assert!(c1.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }

    // Novo start cancela a gravação anterior e limpa o áudio antigo.
    rec.start(Duration::from_secs(5));
    assert!(c1.aguardar_fechar(Duration::from_secs(2)));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let novo = som_constante(7000, TAMANHO_PEDACO);
    for i in 0..3 {
        c2.entregar_som(&novo);
        assert!(c2.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }

    let wav = rec.stop().expect("segunda gravação deveria render WAV");
    assert_eq!(wav.len(), 44 + 3 * TAMANHO_PEDACO);
    assert_eq!(&wav.como_bytes()[44..44 + TAMANHO_PEDACO], novo.as_slice());
}

// ===========================================================================
// Decisão 3: pedaço parcial no stop, mínimo 0,15 s, stop/cancel durante abertura < 50 ms,
// e aparelho travado ao fechar <= 1 s
// ===========================================================================

#[test]
fn decisao_3_stop_pega_pedaco_parcial_e_respeita_minimo() {
    // 2 pedaços cheios (3200 bytes) + 1600 bytes parciais ao parar = 4800 bytes == MIN_BYTES
    let parcial = som_constante(2500, 1600);
    let cfg = ConfigFalso {
        pedaco_parcial_ao_parar: Some(parcial.clone()),
        ..Default::default()
    };
    let (mut rec, ctrl) = gravador_com_controle(cfg);
    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));
    let p1 = som_constante(1111, TAMANHO_PEDACO);
    let p2 = som_constante(2222, TAMANHO_PEDACO);
    ctrl.entregar_som(&p1);
    assert!(ctrl.aguardar_entregas(NUM_PEDACOS + 1, Duration::from_secs(1)));
    ctrl.entregar_som(&p2);
    assert!(ctrl.aguardar_entregas(NUM_PEDACOS + 2, Duration::from_secs(1)));

    let wav = rec.stop().expect("4800 bytes atingem o mínimo de 0,15 s");
    assert_eq!(wav.len(), 44 + MIN_BYTES);
    assert_eq!(&wav.como_bytes()[44..44 + 1600], p1.as_slice());
    assert_eq!(&wav.como_bytes()[44 + 1600..44 + 3200], p2.as_slice());
    assert_eq!(&wav.como_bytes()[44 + 3200..44 + 4800], parcial.as_slice());

    // Abaixo de 0,15 s (4798 bytes) -> None
    let cfg_curto = ConfigFalso {
        pedaco_parcial_ao_parar: Some(som_constante(2500, 1598)),
        ..Default::default()
    };
    let (mut rec2, ctrl2) = gravador_com_controle(cfg_curto);
    rec2.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec2,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));
    ctrl2.entregar_som(&p1);
    assert!(ctrl2.aguardar_entregas(NUM_PEDACOS + 1, Duration::from_secs(1)));
    ctrl2.entregar_som(&p2);
    assert!(ctrl2.aguardar_entregas(NUM_PEDACOS + 2, Duration::from_secs(1)));
    assert!(rec2.stop().is_none(), "menos de 0,15 s deve retornar None");
}

#[test]
fn decisao_3_stop_cancel_e_drop_durante_abertura_voltam_em_menos_de_50ms() {
    for modo in ["stop", "cancel", "drop"] {
        dentro_do_prazo(|| {
            let cfg = ConfigFalso {
                atraso_abrir: Duration::from_millis(200),
                ..Default::default()
            };
            let (mut rec, ctrl) = gravador_com_controle(cfg);
            rec.start(Duration::from_secs(5));
            assert_eq!(rec.situacao(), Situacao::Abrindo);

            let t0 = Instant::now();
            match modo {
                "stop" => assert!(rec.stop().is_none()),
                "cancel" => rec.cancel(),
                "drop" => drop(rec),
                _ => unreachable!(),
            }
            let dt = t0.elapsed();
            if dt >= Duration::from_millis(50) {
                return Err(format!(
                    "{modo} durante abertura levou {} ms",
                    dt.as_millis()
                ));
            }
            // Quando a abertura lenta termina, a thread fecha o aparelho sem começar a gravar.
            assert!(
                ctrl.aguardar_fechar(Duration::from_secs(2)),
                "thread deveria fechar aparelho após abertura lenta"
            );
            let g = ctrl.inner.0.lock().unwrap();
            assert!(
                !g.comecou,
                "não deve chamar comecar() se abortou na abertura"
            );
            Ok(())
        });
    }
}

#[test]
fn decisao_3_aparelho_travado_ao_fechar_stop_espera_no_maximo_1s() {
    dentro_do_prazo(|| {
        let cfg = ConfigFalso {
            travar_fechar: true,
            ..Default::default()
        };
        let (mut rec, ctrl) = gravador_com_controle(cfg);
        rec.start(Duration::from_secs(5));
        assert!(esperar_situacao(
            &rec,
            |s| *s == Situacao::Gravando,
            Duration::from_secs(2)
        ));

        let t0 = Instant::now();
        let res = rec.stop();
        let dt = t0.elapsed();
        ctrl.liberar_fechar();
        assert!(ctrl.aguardar_fechar(Duration::from_secs(2)));
        assert!(res.is_none());

        if dt < Duration::from_millis(900) || dt > Duration::from_millis(1350) {
            return Err(format!(
                "stop com aparelho travado levou {} ms (esperado ~1000 ms)",
                dt.as_millis()
            ));
        }
        Ok(())
    });
}

// ===========================================================================
// Decisão 4: ordem FIFO dos pedaços (6, 7 e 0 prontos juntos -> 6, 7, 0)
// ===========================================================================

#[test]
fn decisao_4_ordem_fifo_dos_pedacos_nao_embaralha_6_7_0() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    // Consome os 6 primeiros pedaços (índices 0..=5), que voltam para o fim da fila:
    // fila fica [6, 7, 0, 1, 2, 3, 4, 5].
    for i in 0..6u8 {
        let bloco = vec![i + 1; TAMANHO_PEDACO];
        ctrl.entregar_som(&bloco);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + (i as usize) + 1, Duration::from_secs(1)));
    }

    // Marca 6, 7 e 0 prontos ao mesmo tempo e acorda a thread uma única vez.
    let b6 = vec![0x66u8; TAMANHO_PEDACO];
    let b7 = vec![0x77u8; TAMANHO_PEDACO];
    let b0 = vec![0xA0u8; TAMANHO_PEDACO];
    ctrl.marcar_prontos_juntos(&[(6, &b6), (7, &b7), (0, &b0)]);
    assert!(ctrl.aguardar_entregas(NUM_PEDACOS + 9, Duration::from_secs(1)));

    let wav = rec.stop().expect("deveria devolver WAV");
    let pcm = &wav.como_bytes()[44..];
    assert_eq!(pcm.len(), 9 * TAMANHO_PEDACO);
    assert_eq!(&pcm[6 * TAMANHO_PEDACO..7 * TAMANHO_PEDACO], b6.as_slice());
    assert_eq!(&pcm[7 * TAMANHO_PEDACO..8 * TAMANHO_PEDACO], b7.as_slice());
    assert_eq!(&pcm[8 * TAMANHO_PEDACO..9 * TAMANHO_PEDACO], b0.as_slice());
}

// ===========================================================================
// Decisão 5: limite exato em max * 32000 bytes e fecha microfone na hora
// ===========================================================================

#[test]
fn decisao_5_limite_exato_e_fecha_microfone_sem_esperar_stop() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    // 0,25 s = 8.000 bytes exatos (5 pedaços de 1600, mas vamos passar 4×1600 + 1000 + 1600 = 9000)
    let max = Duration::from_millis(250);
    let max_bytes = (max.as_secs_f64() * BYTES_PER_SECOND as f64) as usize;
    assert_eq!(max_bytes, 8_000);

    rec.start(max);
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let mut esperado = Vec::new();
    for i in 0..4u8 {
        let p = vec![0x10 + i; TAMANHO_PEDACO];
        esperado.extend_from_slice(&p);
        ctrl.entregar_som(&p);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + (i as usize) + 1, Duration::from_secs(1)));
    }
    let p_parcial = vec![0x55u8; 1000];
    esperado.extend_from_slice(&p_parcial);
    ctrl.entregar_som(&p_parcial);
    assert!(ctrl.aguardar_entregas(NUM_PEDACOS + 5, Duration::from_secs(1)));

    // Último pedaço ultrapassa os 8.000 bytes em 1.000 bytes: deve cortar exatamente em 8.000.
    let p_excesso: Vec<u8> = (0..TAMANHO_PEDACO).map(|k| (k % 251) as u8).collect();
    esperado.extend_from_slice(&p_excesso[..600]);
    assert_eq!(esperado.len(), max_bytes);
    ctrl.entregar_som(&p_excesso);

    // Sem chamar `stop()`, o microfone já deve fechar e a situação virar `Terminou`.
    assert!(
        ctrl.aguardar_fechar(Duration::from_secs(2)),
        "microfone deve fechar na hora ao atingir o limite"
    );
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Terminou,
        Duration::from_secs(2)
    ));
    assert_eq!(rec.level(), 0.0);

    let wav = rec.stop().expect("áudio deve esperar o stop()");
    assert_eq!(wav.len(), 44 + max_bytes);
    assert_eq!(&wav.como_bytes()[44..], esperado.as_slice());
    assert_eq!(rec.situacao(), Situacao::Parado);
}

// ===========================================================================
// Decisão 6: aparelho retirado no meio (falha em AddBuffer e 1 s sem pedaço)
// ===========================================================================

#[test]
fn decisao_6_falha_em_entregar_pedaco_fecha_e_guarda_o_gravado() {
    // 8 entregas iniciais + 3 reentregas ok; a 12ª entrega (4º pedaço) falha!
    let cfg = ConfigFalso {
        falhar_entrega_na: Some(NUM_PEDACOS + 4),
        ..Default::default()
    };
    let (mut rec, ctrl) = gravador_com_controle(cfg);
    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let p = som_constante(3000, TAMANHO_PEDACO);
    for i in 0..3 {
        ctrl.entregar_som(&p);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }
    // 4º pedaço é lido e ao tentar reentregar falha -> fecha e passa para Terminou.
    ctrl.entregar_som(&p);
    assert!(ctrl.aguardar_fechar(Duration::from_secs(2)));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Terminou,
        Duration::from_secs(2)
    ));

    let wav = rec.stop().expect("deve devolver os 4 pedaços já gravados");
    assert_eq!(wav.len(), 44 + 4 * TAMANHO_PEDACO);
}

#[test]
fn decisao_6_um_segundo_sem_pedaco_fecha_e_guarda_o_gravado() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    rec.start(Duration::from_secs(10));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let p = som_constante(2000, TAMANHO_PEDACO);
    for i in 0..4 {
        ctrl.entregar_som(&p);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }

    // Não envia mais nada: após ~1 s sem pedaço, fecha e passa para Terminou.
    let t0 = Instant::now();
    assert!(
        ctrl.aguardar_fechar(Duration::from_secs(3)),
        "deveria fechar após 1 s sem pedaço"
    );
    let dt = t0.elapsed();
    assert!(
        dt >= Duration::from_millis(850),
        "fechou cedo demais: {} ms",
        dt.as_millis()
    );
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Terminou,
        Duration::from_secs(1)
    ));

    let wav = rec.stop().expect("deve entregar o que já gravou");
    assert_eq!(wav.len(), 44 + 4 * TAMANHO_PEDACO);
}

#[test]
fn decisao_6_primeiro_pedaco_pode_demorar_mais_de_1s() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    rec.start(Duration::from_secs(10));
    thread::sleep(Duration::from_millis(1300));
    assert_eq!(rec.situacao(), Situacao::Gravando);
    let p = som_constante(2000, TAMANHO_PEDACO);
    for i in 0..3 {
        ctrl.entregar_som(&p);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }
    let wav = rec.stop().expect("a fala deveria valer");
    assert_eq!(wav.len(), 44 + 3 * TAMANHO_PEDACO);
}

// ===========================================================================
// Decisão 7 e 8: limpeza dos pedaços depois de copiar e em cancel/Terminou
// ===========================================================================

#[test]
fn decisao_7_pedacos_sao_zerados_logo_apos_copia() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    rec.start(Duration::from_secs(5));
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let p = vec![0xABu8; TAMANHO_PEDACO];
    for i in 0..5 {
        ctrl.entregar_som(&p);
        assert!(ctrl.aguardar_entregas(NUM_PEDACOS + i + 1, Duration::from_secs(1)));
    }

    let wav = rec.stop().expect("WAV esperado");
    assert_eq!(wav.len(), 44 + 5 * TAMANHO_PEDACO);

    let g = ctrl.inner.0.lock().unwrap();
    assert!(g.zeragens >= 5, "cada pedaço copiado precisa ser zerado");
    assert!(
        !g.sujo_ao_reentregar,
        "buffer não pode ser reentregue sem ser zerado antes"
    );
    assert!(
        !g.sujo_ao_fechar,
        "nenhum buffer pode sobrar com bytes não zerados ao fechar"
    );
}

#[test]
fn cancel_em_terminou_descarta_audio_e_volta_para_parado() {
    let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
    rec.start(Duration::from_millis(200)); // 6400 bytes = 4 pedaços
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Gravando,
        Duration::from_secs(2)
    ));

    let p = vec![0x7Eu8; TAMANHO_PEDACO];
    for _ in 0..4 {
        ctrl.entregar_som(&p);
        thread::sleep(Duration::from_millis(2));
    }
    assert!(esperar_situacao(
        &rec,
        |s| *s == Situacao::Terminou,
        Duration::from_secs(2)
    ));

    rec.cancel();
    assert_eq!(rec.situacao(), Situacao::Parado);
    assert!(rec.stop().is_none());
}

// ===========================================================================
// 200 gravações seguidas (stop, cancel e Drop no meio) sem vazar thread nem handle
// ===========================================================================

#[test]
fn duzentas_gravacoes_sem_vazar_threads_nem_handles() {
    // Aquecimento
    for _ in 0..5 {
        let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
        rec.start(Duration::from_secs(2));
        assert!(esperar_situacao(
            &rec,
            |s| *s == Situacao::Gravando,
            Duration::from_secs(2)
        ));
        ctrl.entregar_som(&[1u8; TAMANHO_PEDACO]);
        let _ = rec.stop();
    }

    thread::sleep(Duration::from_millis(30));
    let handles_antes = contar_handles_atual();
    let threads_antes = contar_threads_atual();

    let pedaco = som_constante(1500, TAMANHO_PEDACO);
    for i in 0..200u32 {
        let (mut rec, ctrl) = gravador_com_controle(ConfigFalso::default());
        rec.start(Duration::from_secs(2));
        assert!(esperar_situacao(
            &rec,
            |s| *s == Situacao::Gravando,
            Duration::from_secs(2)
        ));
        match i % 3 {
            0 => {
                // stop com áudio suficiente
                for k in 0..3 {
                    ctrl.entregar_som(&pedaco);
                    assert!(ctrl.aguardar_entregas(NUM_PEDACOS + k + 1, Duration::from_secs(1)));
                }
                let wav = rec.stop().expect("stop deveria retornar WAV");
                assert_eq!(wav.len(), 44 + 3 * TAMANHO_PEDACO);
            }
            1 => {
                // cancel no meio
                ctrl.entregar_som(&pedaco);
                rec.cancel();
                assert_eq!(rec.situacao(), Situacao::Parado);
            }
            _ => {
                // Drop no meio da gravação
                ctrl.entregar_som(&pedaco);
                drop(rec);
                assert!(ctrl.aguardar_fechar(Duration::from_secs(2)));
            }
        }
    }

    thread::sleep(Duration::from_millis(50));
    let handles_depois = contar_handles_atual();
    let threads_depois = contar_threads_atual();

    eprintln!(
        "[medicao] 200 gravacoes: handles {handles_antes}->{handles_depois}, threads {threads_antes}->{threads_depois}"
    );
    assert!(
        handles_depois <= handles_antes + 8,
        "vazamento de handles: antes={handles_antes} depois={handles_depois}"
    );
    assert!(
        threads_depois <= threads_antes + 2,
        "vazamento de threads: antes={threads_antes} depois={threads_depois}"
    );
}
