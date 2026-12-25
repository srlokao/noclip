//! Gravador de voz em memória (16 kHz, mono, 16 bits PCM -> WAV) sobre `winmm`.
//!
//! O aparelho de áudio pertence a uma única thread dedicada, que só existe durante
//! a gravação e dorme no evento do Windows. Todo o áudio fica apenas na memória e
//! é zerado após ser copiado ou ao encerrar.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::{forget, size_of};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::contrato::DiagError;
use noclip_core::voz::{
    BYTES_PER_SECOND, CHANNELS, MIN_BYTES, SAMPLE_RATE, SAMPLE_WIDTH, Wav, build_wav, rms_level,
    zerar_bytes,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE,
    waveInAddBuffer, waveInClose, waveInGetNumDevs, waveInOpen, waveInPrepareHeader, waveInReset,
    waveInStart, waveInStop, waveInUnprepareHeader,
};
use windows::Win32::Media::{MMSYSERR_NODRIVER, MMSYSERR_NOERROR};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::core::PSTR;

/// Quantidade padrão de buffers em anel entregues ao `winmm` (8 × 50 ms = 400 ms).
pub const NUM_PEDACOS: usize = 8;
/// Tamanho de cada pedaço em bytes (50 ms a 32.000 bytes/s).
pub const TAMANHO_PEDACO: usize = BYTES_PER_SECOND * 50 / 1000;
/// Prazo máximo sem receber nenhum pedaço antes de considerar o aparelho retirado.
pub const PRAZO_SEM_PEDACO: Duration = Duration::from_secs(1);
/// O primeiro pedaço pode demorar mais: fone Bluetooth troca de modo antes de mandar som.
const PRAZO_PRIMEIRO_PEDACO: Duration = Duration::from_secs(3);
/// Tempo máximo que `stop` ou `cancel` espera caso o aparelho trave ao fechar.
const PRAZO_FECHAR: Duration = Duration::from_secs(1);

/// Estado atual do gravador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Situacao {
    Parado,
    Abrindo,
    Gravando,
    /// Parou sozinho (limite, prazo ou aparelho retirado); o áudio aguarda `stop()`.
    Terminou,
    Falhou(DiagError),
}

/// Resultado da espera pelo evento do aparelho.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Espera {
    Sinalizado,
    PrazoEsgotado,
}

/// Contrato mínimo de um aparelho de captura de voz.
/// A implementação real usa `winmm`; testes e o comparador usam um aparelho falso.
/// Nasce, trabalha e morre na thread da gravação.
pub trait AparelhoVoz {
    /// Abre o aparelho e prepara `num_pedacos` buffers de `tam_pedaco` bytes cada.
    fn abrir(&mut self, num_pedacos: usize, tam_pedaco: usize) -> Result<(), u32>;

    /// Função que acorda `esperar` imediatamente (chamada por `stop` e `cancel`).
    fn despertador(&self) -> Arc<dyn Fn() + Send + Sync>;

    /// Entrega o buffer `indice` ao aparelho (`waveInAddBuffer`).
    fn entregar_pedaco(&mut self, indice: usize) -> Result<(), u32>;

    /// Inicia a captura (`waveInStart`).
    fn comecar(&mut self) -> Result<(), u32>;

    /// Dorme até chegar um pedaço, o despertador tocar ou `prazo` vencer.
    fn esperar(&mut self, prazo: Duration) -> Espera;

    /// Se o buffer `indice` está pronto (`WHDR_DONE`), devolve os bytes gravados nele.
    fn pedaco_pronto(&mut self, indice: usize) -> Option<&[u8]>;

    /// Zera todo o buffer `indice` e limpa o sinal de pronto.
    fn zerar_pedaco(&mut self, indice: usize);

    /// Interrompe a captura devolvendo o pedaço em andamento como pronto (`waveInStop` + `waveInReset`).
    fn parar(&mut self);

    /// Desprepara os cabeçalhos e fecha o aparelho (`waveInUnprepareHeader` + `waveInClose`).
    fn fechar(&mut self);
}

type FabricaAparelho = Arc<dyn Fn() -> Box<dyn AparelhoVoz> + Send + Sync>;

struct SlotWinmm {
    hdr: Box<WAVEHDR>,
    dados: Box<[u8]>,
    preparado: bool,
}

struct EventoHandle(usize);

impl EventoHandle {
    fn sinalizar(&self) {
        if self.0 != 0 {
            let h = HANDLE(self.0 as *mut c_void);
            // SAFETY: o `VoiceRecorder` limpa o despertador sob mutex antes de `fechar()`
            // chamar `CloseHandle`, garantindo que o handle continua válido durante `SetEvent`.
            let _ = unsafe { SetEvent(h) };
        }
    }
}

/// Implementação real sobre `winmm.dll` com `CALLBACK_EVENT` e `WAVE_MAPPER`.
pub struct WinmmAparelho {
    hwi: Option<HWAVEIN>,
    evento: Option<HANDLE>,
    slots: Vec<SlotWinmm>,
    parado: bool,
}

impl WinmmAparelho {
    pub fn new() -> Self {
        Self {
            hwi: None,
            evento: None,
            slots: Vec::new(),
            parado: false,
        }
    }
}

impl Default for WinmmAparelho {
    fn default() -> Self {
        Self::new()
    }
}

impl AparelhoVoz for WinmmAparelho {
    fn abrir(&mut self, num_pedacos: usize, tam_pedaco: usize) -> Result<(), u32> {
        // SAFETY: `waveInGetNumDevs` apenas consulta a quantidade de dispositivos de entrada.
        if unsafe { waveInGetNumDevs() } == 0 {
            return Err(MMSYSERR_NODRIVER);
        }

        // SAFETY: cria evento anônimo de reset automático sem atributos especiais.
        let evento = unsafe { CreateEventW(None, false, false, None) }.map_err(|_| 1u32)?;

        let wfx = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: CHANNELS,
            nSamplesPerSec: SAMPLE_RATE,
            nAvgBytesPerSec: BYTES_PER_SECOND as u32,
            nBlockAlign: CHANNELS * SAMPLE_WIDTH,
            wBitsPerSample: SAMPLE_WIDTH * 8,
            cbSize: 0,
        };

        let mut hwi = HWAVEIN::default();
        // SAFETY: `wfx` permanece válido durante a chamada, `evento` é um HANDLE válido
        // para `CALLBACK_EVENT` e `hwi` recebe o identificador do dispositivo aberto.
        let res = unsafe {
            waveInOpen(
                Some(&mut hwi),
                WAVE_MAPPER,
                &wfx,
                Some(evento.0 as usize),
                Some(0),
                CALLBACK_EVENT,
            )
        };
        if res != MMSYSERR_NOERROR || hwi.0.is_null() {
            // SAFETY: fecha o evento criado acima porque a abertura falhou.
            let _ = unsafe { CloseHandle(evento) };
            return Err(if res != MMSYSERR_NOERROR { res } else { 1 });
        }

        self.hwi = Some(hwi);
        self.evento = Some(evento);
        self.parado = false;
        self.slots.clear();
        self.slots.reserve_exact(num_pedacos);

        let hdr_size = size_of::<WAVEHDR>() as u32;
        for idx in 0..num_pedacos {
            let mut dados = vec![0u8; tam_pedaco].into_boxed_slice();
            let mut hdr = Box::new(WAVEHDR {
                lpData: PSTR(dados.as_mut_ptr()),
                dwBufferLength: tam_pedaco as u32,
                dwUser: idx,
                ..Default::default()
            });
            // SAFETY: `hdr` e `dados` estão alocados em `Box` com endereço fixo na heap
            // e só serão liberados após `waveInReset` + `waveInUnprepareHeader` + `waveInClose`.
            let prep = unsafe { waveInPrepareHeader(hwi, &mut *hdr, hdr_size) };
            if prep != MMSYSERR_NOERROR {
                zerar_bytes(&mut dados);
                self.fechar();
                return Err(prep);
            }
            self.slots.push(SlotWinmm {
                hdr,
                dados,
                preparado: true,
            });
        }

        Ok(())
    }

    fn despertador(&self) -> Arc<dyn Fn() + Send + Sync> {
        let raw = self.evento.map_or(0, |h| h.0 as usize);
        let handle = EventoHandle(raw);
        Arc::new(move || handle.sinalizar())
    }

    fn entregar_pedaco(&mut self, indice: usize) -> Result<(), u32> {
        let Some(hwi) = self.hwi else {
            return Err(1);
        };
        let Some(slot) = self.slots.get_mut(indice) else {
            return Err(1);
        };
        slot.hdr.dwBytesRecorded = 0;
        slot.hdr.dwFlags &= !WHDR_DONE;
        // SAFETY: `slot.hdr` foi preparado com `waveInPrepareHeader` e seu endereço na heap é fixo.
        let res = unsafe { waveInAddBuffer(hwi, &mut *slot.hdr, size_of::<WAVEHDR>() as u32) };
        if res == MMSYSERR_NOERROR {
            Ok(())
        } else {
            Err(res)
        }
    }

    fn comecar(&mut self) -> Result<(), u32> {
        let Some(hwi) = self.hwi else {
            return Err(1);
        };
        // SAFETY: `hwi` é um dispositivo aberto por `waveInOpen`.
        let res = unsafe { waveInStart(hwi) };
        if res == MMSYSERR_NOERROR {
            Ok(())
        } else {
            Err(res)
        }
    }

    fn esperar(&mut self, prazo: Duration) -> Espera {
        let Some(evento) = self.evento else {
            return Espera::PrazoEsgotado;
        };
        let ms = prazo.as_millis().min(u32::MAX as u128) as u32;
        // SAFETY: `evento` é um HANDLE de evento válido criado em `abrir`.
        let r = unsafe { WaitForSingleObject(evento, ms) };
        if r == WAIT_OBJECT_0 {
            Espera::Sinalizado
        } else {
            Espera::PrazoEsgotado
        }
    }

    fn pedaco_pronto(&mut self, indice: usize) -> Option<&[u8]> {
        let slot = self.slots.get(indice)?;
        // SAFETY: `hdr` está vivo e alinhado. A leitura é volátil porque quem escreve é o Windows.
        let (flags, gravados) = unsafe {
            (
                (&raw const slot.hdr.dwFlags).read_volatile(),
                (&raw const slot.hdr.dwBytesRecorded).read_volatile(),
            )
        };
        if (flags & WHDR_DONE) == 0 {
            return None;
        }
        let gravados = (gravados as usize).min(slot.dados.len());
        Some(&slot.dados[..gravados])
    }

    fn zerar_pedaco(&mut self, indice: usize) {
        if let Some(slot) = self.slots.get_mut(indice) {
            zerar_bytes(&mut slot.dados);
            slot.hdr.dwBytesRecorded = 0;
            slot.hdr.dwFlags &= !WHDR_DONE;
        }
    }

    fn parar(&mut self) {
        if self.parado {
            return;
        }
        if let Some(hwi) = self.hwi {
            self.parado = true;
            // SAFETY: `hwi` é um dispositivo aberto válido; `waveInStop` + `waveInReset`
            // devolve todos os buffers pendentes marcados com `WHDR_DONE`.
            let _ = unsafe { waveInStop(hwi) };
            // SAFETY: idem acima.
            let _ = unsafe { waveInReset(hwi) };
        }
    }

    fn fechar(&mut self) {
        self.parar();
        if let Some(hwi) = self.hwi.take() {
            let hdr_size = size_of::<WAVEHDR>() as u32;
            let slots = std::mem::take(&mut self.slots);
            let mut prontos_para_soltar = Vec::with_capacity(slots.len());

            for mut slot in slots {
                if slot.preparado {
                    // SAFETY: `waveInReset` já foi chamado; desprepara o cabeçalho antes de soltar.
                    let res = unsafe { waveInUnprepareHeader(hwi, &mut *slot.hdr, hdr_size) };
                    if res == MMSYSERR_NOERROR {
                        slot.preparado = false;
                        prontos_para_soltar.push(slot);
                    } else {
                        // Se `Unprepare` falhou, o Windows ainda pode escrever neste buffer:
                        // deixamos vazar em vez de causar escrita em memória liberada.
                        forget(slot);
                    }
                } else {
                    prontos_para_soltar.push(slot);
                }
            }

            // SAFETY: fecha o dispositivo após tentar despreparar todos os cabeçalhos.
            let close_res = unsafe { waveInClose(hwi) };
            if close_res == MMSYSERR_NOERROR {
                for mut slot in prontos_para_soltar {
                    zerar_bytes(&mut slot.dados);
                }
                if let Some(evento) = self.evento.take() {
                    // SAFETY: `waveInClose` teve sucesso, então o Windows não sinalizará mais o evento.
                    let _ = unsafe { CloseHandle(evento) };
                }
            } else {
                // Se `Close` falhou, deixamos cabeçalhos, buffers e evento vazarem com segurança.
                for slot in prontos_para_soltar {
                    forget(slot);
                }
                let _ = self.evento.take();
            }
        } else if let Some(evento) = self.evento.take() {
            // SAFETY: dispositivo nunca foi aberto; fecha o evento normalmente.
            let _ = unsafe { CloseHandle(evento) };
        }
    }
}

impl Drop for WinmmAparelho {
    fn drop(&mut self) {
        self.fechar();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Comando {
    Parar { guardar: bool },
}

struct EstadoCompartilhado {
    situacao: Situacao,
    comando: Option<Comando>,
    despertador: Option<Arc<dyn Fn() + Send + Sync>>,
    audio: Option<Wav>,
    concluido: bool,
}

struct Sessao {
    estado: Arc<(Mutex<EstadoCompartilhado>, Condvar)>,
    nivel_bits: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

fn erro_microfone(codigo: Option<u32>) -> DiagError {
    let msg = match codigo {
        Some(c) => format!("Não foi possível abrir o microfone. (código {c})"),
        None => "Não foi possível abrir o microfone.".to_owned(),
    };
    DiagError::new("NOCLIP-E12", "voz", msg)
}

/// Gravador de voz em memória.
pub struct VoiceRecorder {
    fabrica: FabricaAparelho,
    sessao: Option<Sessao>,
}

impl VoiceRecorder {
    /// Cria um gravador usando o microfone padrão do Windows (`winmm`).
    /// Não abre o microfone até `start()` ser chamado.
    pub fn new() -> Self {
        Self::com_fabrica(|| Box::new(WinmmAparelho::new()))
    }

    /// Cria um gravador com um aparelho injetado (para testes sem microfone).
    pub fn com_fabrica<F>(fabrica: F) -> Self
    where
        F: Fn() -> Box<dyn AparelhoVoz> + Send + Sync + 'static,
    {
        Self {
            fabrica: Arc::new(fabrica),
            sessao: None,
        }
    }

    /// Inicia a gravação em segundo plano e retorna imediatamente.
    /// Se já houver uma gravação anterior, ela é cancelada antes.
    pub fn start(&mut self, max: Duration) {
        if self.sessao.is_some() {
            self.cancel();
        }

        let estado = Arc::new((
            Mutex::new(EstadoCompartilhado {
                situacao: Situacao::Abrindo,
                comando: None,
                despertador: None,
                audio: None,
                concluido: false,
            }),
            Condvar::new(),
        ));
        let nivel_bits = Arc::new(AtomicU64::new(0.0f64.to_bits()));

        let max_bytes = calcular_max_bytes(max);
        if max.is_zero() || max_bytes == 0 {
            if let Ok(mut g) = estado.0.lock() {
                g.situacao = Situacao::Falhou(erro_microfone(None));
                g.concluido = true;
            }
            self.sessao = Some(Sessao {
                estado,
                nivel_bits,
                thread: None,
            });
            return;
        }

        let fabrica = Arc::clone(&self.fabrica);
        let estado_th = Arc::clone(&estado);
        let nivel_th = Arc::clone(&nivel_bits);
        let handle = thread::Builder::new()
            .name("NoclipVoz".to_owned())
            .spawn(move || {
                rodar_gravacao(fabrica, max, max_bytes, estado_th, nivel_th);
            });

        match handle {
            Ok(th) => {
                self.sessao = Some(Sessao {
                    estado,
                    nivel_bits,
                    thread: Some(th),
                });
            }
            Err(_) => {
                if let Ok(mut g) = estado.0.lock() {
                    g.situacao = Situacao::Falhou(erro_microfone(None));
                    g.concluido = true;
                }
                self.sessao = Some(Sessao {
                    estado,
                    nivel_bits,
                    thread: None,
                });
            }
        }
    }

    /// Encerra a gravação e devolve o WAV se houver pelo menos 0,15 s de áudio.
    pub fn stop(&mut self) -> Option<Wav> {
        self.encerrar(true)
    }

    /// Cancela a gravação e descarta todo o áudio da memória.
    pub fn cancel(&mut self) {
        let _ = self.encerrar(false);
    }

    /// Volume atual (0 a 1) enquanto está gravando; 0 fora de `Gravando`.
    pub fn level(&self) -> f64 {
        let Some(sessao) = self.sessao.as_ref() else {
            return 0.0;
        };
        if !matches!(self.situacao(), Situacao::Gravando) {
            return 0.0;
        }
        f64::from_bits(sessao.nivel_bits.load(Ordering::Acquire))
    }

    /// Situação atual do gravador.
    pub fn situacao(&self) -> Situacao {
        let Some(sessao) = self.sessao.as_ref() else {
            return Situacao::Parado;
        };
        match sessao.estado.0.lock() {
            Ok(g) => g.situacao.clone(),
            Err(_) => Situacao::Parado,
        }
    }

    fn encerrar(&mut self, guardar: bool) -> Option<Wav> {
        let mut sessao = self.sessao.take()?;
        let (lock, cvar) = &*sessao.estado;

        {
            let Ok(mut g) = lock.lock() else {
                return None;
            };
            if g.concluido {
                let wav = if guardar { g.audio.take() } else { None };
                drop(g.audio.take());
                g.situacao = Situacao::Parado;
                sessao.nivel_bits.store(0.0f64.to_bits(), Ordering::Release);
                if let Some(th) = sessao.thread.take() {
                    drop(g);
                    let _ = th.join();
                }
                return wav;
            }
            if matches!(g.situacao, Situacao::Abrindo) {
                // Aparelho ainda abrindo: volta imediatamente; a thread fecha tudo ao terminar.
                g.comando = Some(Comando::Parar { guardar: false });
                g.situacao = Situacao::Parado;
                sessao.nivel_bits.store(0.0f64.to_bits(), Ordering::Release);
                return None;
            }
            g.comando = Some(Comando::Parar { guardar });
            if let Some(despertar) = g.despertador.as_ref() {
                despertar();
            }
        }

        let prazo = Instant::now() + PRAZO_FECHAR;
        let (concluiu, wav) = {
            let Ok(mut g) = lock.lock() else {
                return None;
            };
            while !g.concluido {
                let restante = prazo.saturating_duration_since(Instant::now());
                if restante.is_zero() {
                    break;
                }
                let Ok((novo_g, res)) = cvar.wait_timeout(g, restante) else {
                    return None;
                };
                g = novo_g;
                if res.timed_out() {
                    break;
                }
            }
            let concluiu = g.concluido;
            let wav = if concluiu && guardar {
                g.audio.take()
            } else {
                None
            };
            drop(g.audio.take());
            g.situacao = Situacao::Parado;
            (concluiu, wav)
        };

        sessao.nivel_bits.store(0.0f64.to_bits(), Ordering::Release);

        // Só faz `join` se a thread já sinalizou conclusão; se o aparelho travou ao fechar,
        // `stop` precisa retornar dentro de 1 s.
        if concluiu && let Some(th) = sessao.thread.take() {
            let _ = th.join();
        }
        wav
    }
}

impl Default for VoiceRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn calcular_max_bytes(max: Duration) -> usize {
    let bytes = max.as_secs_f64() * (BYTES_PER_SECOND as f64);
    if !bytes.is_finite() || bytes <= 0.0 {
        0
    } else if bytes >= (usize::MAX as f64) {
        usize::MAX
    } else {
        bytes as usize
    }
}

fn rodar_gravacao(
    fabrica: FabricaAparelho,
    max: Duration,
    max_bytes: usize,
    estado: Arc<(Mutex<EstadoCompartilhado>, Condvar)>,
    nivel_bits: Arc<AtomicU64>,
) {
    let (lock, cvar) = &*estado;
    let mut pcm: Vec<u8> = Vec::new();
    if pcm.try_reserve_exact(max_bytes).is_err() {
        finalizar_falha(lock, cvar, &nivel_bits, erro_microfone(None));
        return;
    }

    let mut aparelho = fabrica();
    if let Err(codigo) = aparelho.abrir(NUM_PEDACOS, TAMANHO_PEDACO) {
        zerar_bytes(&mut pcm);
        finalizar_falha(lock, cvar, &nivel_bits, erro_microfone(Some(codigo)));
        return;
    }

    // Se `stop` ou `cancel` foi chamado enquanto o aparelho ainda abria, fecha sem gravar nada.
    {
        let Ok(mut g) = lock.lock() else {
            aparelho.fechar();
            zerar_bytes(&mut pcm);
            return;
        };
        if g.comando.is_some() {
            g.concluido = true;
            cvar.notify_all();
            drop(g);
            aparelho.fechar();
            zerar_bytes(&mut pcm);
            return;
        }
    }

    let mut fila: VecDeque<usize> = VecDeque::with_capacity(NUM_PEDACOS);
    for idx in 0..NUM_PEDACOS {
        if let Err(codigo) = aparelho.entregar_pedaco(idx) {
            aparelho.fechar();
            zerar_bytes(&mut pcm);
            finalizar_falha(lock, cvar, &nivel_bits, erro_microfone(Some(codigo)));
            return;
        }
        fila.push_back(idx);
    }

    if let Err(codigo) = aparelho.comecar() {
        aparelho.fechar();
        zerar_bytes(&mut pcm);
        finalizar_falha(lock, cvar, &nivel_bits, erro_microfone(Some(codigo)));
        return;
    }

    // Publica despertador e passa para `Gravando`, checando se já não chegou comando.
    let despertador = aparelho.despertador();
    let comando_inicial = {
        let Ok(mut g) = lock.lock() else {
            aparelho.fechar();
            zerar_bytes(&mut pcm);
            return;
        };
        if let Some(cmd) = g.comando {
            Some(cmd)
        } else {
            g.despertador = Some(despertador);
            g.situacao = Situacao::Gravando;
            None
        }
    };

    let inicio = Instant::now();
    let prazo_final = inicio + max;
    let mut ultimo_pedaco = inicio;
    let mut limite_atingido = false;
    let mut comando_recebido = comando_inicial;

    if comando_recebido.is_none() {
        // Um comando que chegue antes de `esperar` já deixa o evento sinalizado.
        loop {
            let agora = Instant::now();
            if agora >= prazo_final {
                break;
            }
            let sem_pedaco = agora.saturating_duration_since(ultimo_pedaco);
            let prazo_mudo = if pcm.is_empty() {
                PRAZO_PRIMEIRO_PEDACO
            } else {
                PRAZO_SEM_PEDACO
            };
            if sem_pedaco >= prazo_mudo {
                break;
            }

            let ate_fim = prazo_final.saturating_duration_since(agora);
            let ate_mudo = prazo_mudo.saturating_sub(sem_pedaco);
            let _ = aparelho.esperar(ate_fim.min(ate_mudo));

            if let Ok(g) = lock.lock()
                && let Some(cmd) = g.comando
            {
                comando_recebido = Some(cmd);
                break;
            }

            let (recebeu_bytes, atingiu, falhou_entrega) = drenar_em_ordem(
                &mut *aparelho,
                &mut fila,
                &mut pcm,
                max_bytes,
                &nivel_bits,
                true,
            );
            if recebeu_bytes {
                ultimo_pedaco = Instant::now();
            }
            if atingiu {
                limite_atingido = true;
                break;
            }
            if falhou_entrega {
                break;
            }
        }
    }

    // Limpa o despertador sob mutex ANTES de fechar o aparelho e seu evento do Windows.
    {
        if let Ok(mut g) = lock.lock() {
            g.despertador = None;
            if comando_recebido.is_none() {
                comando_recebido = g.comando;
            }
        }
    }

    nivel_bits.store(0.0f64.to_bits(), Ordering::Release);

    let cancelar = matches!(comando_recebido, Some(Comando::Parar { guardar: false }));

    // Para o aparelho para recuperar também o pedaço que ainda estava em gravação.
    aparelho.parar();
    if !cancelar && !limite_atingido {
        let _ = drenar_em_ordem(
            &mut *aparelho,
            &mut fila,
            &mut pcm,
            max_bytes,
            &nivel_bits,
            false,
        );
    }

    // Fecha o microfone imediatamente (sem esperar `stop()`).
    aparelho.fechar();

    let wav = if !cancelar && pcm.len() >= MIN_BYTES {
        Some(build_wav(&pcm))
    } else {
        None
    };
    zerar_bytes(&mut pcm);
    nivel_bits.store(0.0f64.to_bits(), Ordering::Release);

    if let Ok(mut g) = lock.lock() {
        let cancelado_agora = matches!(g.comando, Some(Comando::Parar { guardar: false }));
        if cancelado_agora {
            drop(wav);
            g.audio = None;
            g.situacao = Situacao::Parado;
        } else {
            g.audio = wav;
            if g.comando.is_none() {
                g.situacao = Situacao::Terminou;
            }
        }
        g.concluido = true;
        cvar.notify_all();
    }
}

fn finalizar_falha(
    lock: &Mutex<EstadoCompartilhado>,
    cvar: &Condvar,
    nivel_bits: &AtomicU64,
    err: DiagError,
) {
    nivel_bits.store(0.0f64.to_bits(), Ordering::Release);
    if let Ok(mut g) = lock.lock() {
        g.despertador = None;
        if g.comando.is_none() {
            g.situacao = Situacao::Falhou(err);
        }
        g.concluido = true;
        cvar.notify_all();
    }
}

/// Drena buffers prontos estritamente na ordem FIFO em que foram entregues ao aparelho.
/// Retorna `(recebeu_bytes, limite_atingido, falhou_entrega)`.
fn drenar_em_ordem(
    aparelho: &mut dyn AparelhoVoz,
    fila: &mut VecDeque<usize>,
    pcm: &mut Vec<u8>,
    max_bytes: usize,
    nivel_bits: &AtomicU64,
    reentregar: bool,
) -> (bool, bool, bool) {
    let mut recebeu_bytes = false;
    let mut limite_atingido = false;
    let mut falhou_entrega = false;

    while let Some(&indice) = fila.front() {
        let Some(dados) = aparelho.pedaco_pronto(indice) else {
            break;
        };
        fila.pop_front();

        if !dados.is_empty() {
            recebeu_bytes = true;
            nivel_bits.store(rms_level(dados).to_bits(), Ordering::Release);
            let restante = max_bytes.saturating_sub(pcm.len());
            if restante > 0 {
                let copiar = dados.len().min(restante);
                pcm.extend_from_slice(&dados[..copiar]);
            }
            if pcm.len() >= max_bytes {
                limite_atingido = true;
            }
        }

        aparelho.zerar_pedaco(indice);

        if reentregar && !limite_atingido {
            if aparelho.entregar_pedaco(indice).is_err() {
                falhou_entrega = true;
                break;
            }
            fila.push_back(indice);
        }
    }

    (recebeu_bytes, limite_atingido, falhou_entrega)
}
