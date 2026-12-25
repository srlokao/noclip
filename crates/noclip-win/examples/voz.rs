// Sem console: a pessoa abre este programa com dois cliques.
#![windows_subsystem = "windows"]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::voz::{BYTES_PER_SECOND, Wav, build_wav, rms_level, to_acp_block};
use noclip_win::voz::{AparelhoVoz, Espera, NUM_PEDACOS, Situacao, VoiceRecorder};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetStockObject, HBRUSH, WHITE_BRUSH};
use windows::Win32::Media::Audio::{PlaySoundW, SND_FLAGS, SND_MEMORY, SND_SYNC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY, GetMessageW, HMENU, MSG, PostQuitMessage,
    RegisterClassW, SW_SHOW, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_COMMAND, WM_DESTROY, WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE, WS_VSCROLL,
};
use windows::core::PCWSTR;

// ===========================================================================
// Modo --casos (comparação de paridade com audio.py via JSON em stdin/stdout)
// ===========================================================================

#[derive(Deserialize)]
struct EntradaCasos {
    #[serde(default)]
    puros: Vec<CasoPuro>,
    #[serde(default)]
    roteiros: Vec<CasoRoteiro>,
}

#[derive(Deserialize)]
struct CasoPuro {
    pcm_hex: String,
}

#[derive(Deserialize)]
struct CasoRoteiro {
    max_seconds: f64,
    pedacos_hex: Vec<String>,
    #[serde(default)]
    parcial_hex: Option<String>,
    acao: String,
    #[serde(default)]
    max_seconds_2: Option<f64>,
    #[serde(default)]
    pedacos_hex_2: Vec<String>,
    #[serde(default)]
    parcial_hex_2: Option<String>,
}

#[derive(Serialize)]
struct SaidaCasos {
    puros: Vec<ResultadoPuro>,
    roteiros: Vec<Option<String>>,
}

#[derive(Serialize)]
struct ResultadoPuro {
    wav_hex: String,
    rms: f64,
    acp: serde_json::Value,
}

fn decodificar_hex(s: &str) -> Result<Vec<u8>, String> {
    if !s.len().is_multiple_of(2) {
        return Err("hex com tamanho ímpar".to_owned());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for par in bytes.as_chunks::<2>().0 {
        let hi = hex_nibble(par[0]).ok_or_else(|| "hex inválido".to_owned())?;
        let lo = hex_nibble(par[1]).ok_or_else(|| "hex inválido".to_owned())?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn codificar_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 0x0F) as usize] as char);
    }
    out
}

struct SlotCaso {
    dados: Vec<u8>,
    gravados: usize,
    pronto: bool,
}

struct EstadoCaso {
    slots: Vec<SlotCaso>,
    fila: VecDeque<usize>,
    sinalizado: bool,
    entregas: usize,
    fechou: bool,
    parcial_ao_parar: Option<Vec<u8>>,
}

#[derive(Clone)]
struct ControleCaso {
    inner: Arc<(Mutex<EstadoCaso>, Condvar)>,
}

impl ControleCaso {
    fn novo(parcial: Option<Vec<u8>>) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(EstadoCaso {
                    slots: Vec::new(),
                    fila: VecDeque::new(),
                    sinalizado: false,
                    entregas: 0,
                    fechou: false,
                    parcial_ao_parar: parcial,
                }),
                Condvar::new(),
            )),
        }
    }

    fn fechou(&self) -> bool {
        self.inner.0.lock().map(|g| g.fechou).unwrap_or(true)
    }

    fn aguardar_entregas_ou_fechar(&self, minimo: usize) -> bool {
        let (lock, cvar) = &*self.inner;
        let Ok(mut g) = lock.lock() else {
            return false;
        };
        let limite = Instant::now() + Duration::from_secs(2);
        while g.entregas < minimo && !g.fechou {
            let rest = limite.saturating_duration_since(Instant::now());
            if rest.is_zero() {
                return false;
            }
            let Ok((ng, res)) = cvar.wait_timeout(g, rest) else {
                return false;
            };
            g = ng;
            if res.timed_out() {
                break;
            }
        }
        !g.fechou && g.entregas >= minimo
    }

    fn entregar_som(&self, bytes: &[u8]) -> bool {
        let (lock, cvar) = &*self.inner;
        let Ok(mut g) = lock.lock() else {
            return false;
        };
        if g.fechou {
            return false;
        }
        let Some(idx) = g.fila.pop_front() else {
            return false;
        };
        let n = bytes.len().min(g.slots[idx].dados.len());
        g.slots[idx].dados[..n].copy_from_slice(&bytes[..n]);
        g.slots[idx].gravados = n;
        g.slots[idx].pronto = true;
        g.sinalizado = true;
        cvar.notify_all();
        true
    }
}

struct AparelhoCaso {
    ctrl: ControleCaso,
    copia_local: Vec<Vec<u8>>,
}

impl AparelhoVoz for AparelhoCaso {
    fn abrir(&mut self, num_pedacos: usize, tam_pedaco: usize) -> Result<(), u32> {
        let Ok(mut g) = self.ctrl.inner.0.lock() else {
            return Err(1);
        };
        g.slots = (0..num_pedacos)
            .map(|_| SlotCaso {
                dados: vec![0u8; tam_pedaco],
                gravados: 0,
                pronto: false,
            })
            .collect();
        self.copia_local = (0..num_pedacos).map(|_| vec![0u8; tam_pedaco]).collect();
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
        let Ok(mut g) = lock.lock() else {
            return Err(1);
        };
        g.entregas += 1;
        g.slots[indice].gravados = 0;
        g.slots[indice].pronto = false;
        g.fila.push_back(indice);
        cvar.notify_all();
        Ok(())
    }

    fn comecar(&mut self) -> Result<(), u32> {
        Ok(())
    }

    fn esperar(&mut self, prazo: Duration) -> Espera {
        let (lock, cvar) = &*self.ctrl.inner;
        let Ok(mut g) = lock.lock() else {
            return Espera::PrazoEsgotado;
        };
        if g.sinalizado {
            g.sinalizado = false;
            return Espera::Sinalizado;
        }
        let Ok((mut g, res)) = cvar.wait_timeout(g, prazo) else {
            return Espera::PrazoEsgotado;
        };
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
        let g = self.ctrl.inner.0.lock().ok()?;
        let slot = g.slots.get(indice)?;
        if !slot.pronto {
            return None;
        }
        let n = slot.gravados.min(slot.dados.len());
        self.copia_local[indice][..n].copy_from_slice(&slot.dados[..n]);
        Some(&self.copia_local[indice][..n])
    }

    fn zerar_pedaco(&mut self, indice: usize) {
        if let Ok(mut g) = self.ctrl.inner.0.lock()
            && let Some(slot) = g.slots.get_mut(indice)
        {
            slot.dados.fill(0);
            slot.gravados = 0;
            slot.pronto = false;
        }
        if let Some(local) = self.copia_local.get_mut(indice) {
            local.fill(0);
        }
    }

    fn parar(&mut self) {
        if let Ok(mut g) = self.ctrl.inner.0.lock()
            && let Some(parcial) = g.parcial_ao_parar.take()
            && let Some(idx) = g.fila.pop_front()
        {
            let n = parcial.len().min(g.slots[idx].dados.len());
            g.slots[idx].dados[..n].copy_from_slice(&parcial[..n]);
            g.slots[idx].gravados = n;
            g.slots[idx].pronto = true;
        }
    }

    fn fechar(&mut self) {
        let (lock, cvar) = &*self.ctrl.inner;
        if let Ok(mut g) = lock.lock() {
            g.fechou = true;
            cvar.notify_all();
        }
    }
}

fn alimentar_pedacos(rec: &VoiceRecorder, ctrl: &ControleCaso, pedacos: &[Vec<u8>]) {
    let limite = Instant::now() + Duration::from_secs(2);
    while rec.situacao() == Situacao::Abrindo && Instant::now() < limite {
        thread::sleep(Duration::from_millis(1));
    }
    if !ctrl.aguardar_entregas_ou_fechar(NUM_PEDACOS) {
        return;
    }
    for (i, pedaco) in pedacos.iter().enumerate() {
        if ctrl.fechou() {
            break;
        }
        if !ctrl.entregar_som(pedaco) {
            break;
        }
        if !ctrl.aguardar_entregas_ou_fechar(NUM_PEDACOS + i + 1) {
            break;
        }
    }
}

fn executar_roteiro(caso: CasoRoteiro) -> Result<Option<String>, String> {
    let pedacos: Vec<Vec<u8>> = caso
        .pedacos_hex
        .iter()
        .map(|h| decodificar_hex(h))
        .collect::<Result<_, _>>()?;
    let parcial = caso
        .parcial_hex
        .as_deref()
        .map(decodificar_hex)
        .transpose()?;

    let c1 = ControleCaso::novo(parcial);
    let mut fila_ctrls = VecDeque::from([c1.clone()]);

    let c2 = if caso.acao == "cancel_e_regravar" {
        let p2 = caso
            .parcial_hex_2
            .as_deref()
            .map(decodificar_hex)
            .transpose()?;
        let ctrl2 = ControleCaso::novo(p2);
        fila_ctrls.push_back(ctrl2.clone());
        Some(ctrl2)
    } else {
        None
    };

    let fila_shared = Arc::new(Mutex::new(fila_ctrls));
    let mut rec = VoiceRecorder::com_fabrica(move || {
        let ctrl = fila_shared
            .lock()
            .ok()
            .and_then(|mut q| q.pop_front())
            .unwrap_or_else(|| ControleCaso::novo(None));
        Box::new(AparelhoCaso {
            ctrl,
            copia_local: Vec::new(),
        })
    });

    rec.start(Duration::from_secs_f64(caso.max_seconds.max(0.0)));
    alimentar_pedacos(&rec, &c1, &pedacos);

    let wav = match caso.acao.as_str() {
        "stop" => rec.stop(),
        "cancel" => {
            rec.cancel();
            rec.stop()
        }
        "cancel_e_regravar" => {
            rec.cancel();
            let pedacos2: Vec<Vec<u8>> = caso
                .pedacos_hex_2
                .iter()
                .map(|h| decodificar_hex(h))
                .collect::<Result<_, _>>()?;
            let max2 = caso.max_seconds_2.unwrap_or(caso.max_seconds).max(0.0);
            rec.start(Duration::from_secs_f64(max2));
            if let Some(ctrl2) = c2.as_ref() {
                alimentar_pedacos(&rec, ctrl2, &pedacos2);
            }
            rec.stop()
        }
        outro => return Err(format!("ação desconhecida: {outro}")),
    };

    Ok(wav.map(|w| codificar_hex(w.como_bytes())))
}

fn modo_casos() -> Result<(), String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("falha ao ler stdin: {e}"))?;
    let entrada: EntradaCasos =
        serde_json::from_str(&buf).map_err(|e| format!("JSON inválido: {e}"))?;

    let mut puros = Vec::with_capacity(entrada.puros.len());
    for caso in entrada.puros {
        let pcm = decodificar_hex(&caso.pcm_hex)?;
        let wav = build_wav(&pcm);
        let rms = rms_level(&pcm);
        let acp = to_acp_block(&wav);
        puros.push(ResultadoPuro {
            wav_hex: codificar_hex(wav.como_bytes()),
            rms,
            acp,
        });
    }

    let mut roteiros = Vec::with_capacity(entrada.roteiros.len());
    for caso in entrada.roteiros {
        roteiros.push(executar_roteiro(caso)?);
    }

    let out = SaidaCasos { puros, roteiros };
    let stdout = io::stdout();
    let mut lock = stdout.lock();
    serde_json::to_writer(&mut lock, &out).map_err(|e| format!("falha ao escrever JSON: {e}"))?;
    let _ = lock.flush();
    Ok(())
}

// ===========================================================================
// Modo ao vivo (janela usada apenas pela pessoa; nada acontece até clicar)
// ===========================================================================

const ID_GRAVAR: usize = 201;
const ID_OUVIR: usize = 202;
const ID_STATUS: usize = 203;
const ID_VOLUME: usize = 204;

struct EstadoVivo {
    hwnd_status: AtomicIsize,
    hwnd_volume: AtomicIsize,
    gravando: AtomicBool,
    tocando: AtomicBool,
    fechando: AtomicBool,
    gravador: Mutex<VoiceRecorder>,
    ultimo_wav: Mutex<Option<Wav>>,
    linhas: Mutex<Vec<String>>,
}

static VIVO: std::sync::OnceLock<Arc<EstadoVivo>> = std::sync::OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn hwnd_de(v: isize) -> HWND {
    HWND(v as *mut c_void)
}

fn definir_texto(hwnd: HWND, texto: &str) {
    if !hwnd.0.is_null() {
        let w = to_wide(texto);
        // SAFETY: `hwnd` é controle criado nesta janela e `w` é UTF-16 terminado em NUL.
        let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(w.as_ptr())) };
    }
}

fn registrar_status(st: &EstadoVivo, linha: impl Into<String>) {
    let texto = {
        let Ok(mut linhas) = st.linhas.lock() else {
            return;
        };
        linhas.push(linha.into());
        linhas.join("\r\n")
    };
    definir_texto(hwnd_de(st.hwnd_status.load(Ordering::Acquire)), &texto);
}

fn barra_volume(nivel: f64) -> String {
    let cheios = ((nivel.clamp(0.0, 1.0) * 24.0).round() as usize).min(24);
    let mut barra = String::with_capacity(48);
    barra.push_str("Volume: [");
    for i in 0..24 {
        barra.push(if i < cheios { '#' } else { '-' });
    }
    barra.push_str(&format!(
        "] {:>3}%",
        (nivel.clamp(0.0, 1.0) * 100.0).round() as u32
    ));
    barra
}

fn gravar_tres_segundos(st: Arc<EstadoVivo>) {
    // Interrompe qualquer reprodução anterior antes de gravar.
    // SAFETY: `PlaySoundW(null, None, 0)` interrompe reprodução ativa com segurança.
    let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };

    let inicio_abertura = Instant::now();
    {
        let Ok(mut rec) = st.gravador.lock() else {
            st.gravando.store(false, Ordering::Release);
            return;
        };
        rec.start(Duration::from_secs(3));
    }
    registrar_status(&st, "Abrindo microfone...");

    let mut tempo_abertura_ms: Option<u128> = None;
    let mut pico = 0.0f64;

    loop {
        if st.fechando.load(Ordering::Acquire) {
            if let Ok(mut rec) = st.gravador.lock() {
                rec.cancel();
            }
            break;
        }
        let (sit, nivel) = {
            let Ok(rec) = st.gravador.lock() else {
                break;
            };
            (rec.situacao(), rec.level())
        };
        match sit {
            Situacao::Abrindo => {
                definir_texto(
                    hwnd_de(st.hwnd_volume.load(Ordering::Acquire)),
                    "Volume: abrindo microfone...",
                );
            }
            Situacao::Gravando => {
                if tempo_abertura_ms.is_none() {
                    let ms = inicio_abertura.elapsed().as_millis();
                    tempo_abertura_ms = Some(ms);
                    registrar_status(
                        &st,
                        format!("Gravando por 3 segundos (abriu em {ms} ms)..."),
                    );
                }
                if nivel > pico {
                    pico = nivel;
                }
                definir_texto(
                    hwnd_de(st.hwnd_volume.load(Ordering::Acquire)),
                    &barra_volume(nivel),
                );
            }
            Situacao::Falhou(err) => {
                registrar_status(&st, format!("Erro: {}", err.message));
                if let Ok(mut rec) = st.gravador.lock() {
                    rec.cancel();
                }
                definir_texto(
                    hwnd_de(st.hwnd_volume.load(Ordering::Acquire)),
                    &barra_volume(0.0),
                );
                break;
            }
            Situacao::Terminou | Situacao::Parado => {
                let wav = st.gravador.lock().ok().and_then(|mut r| r.stop());
                definir_texto(
                    hwnd_de(st.hwnd_volume.load(Ordering::Acquire)),
                    &barra_volume(0.0),
                );
                match wav {
                    Some(w) => {
                        let duracao = w.len().saturating_sub(44) as f64 / BYTES_PER_SECOND as f64;
                        let abriu_ms = tempo_abertura_ms.unwrap_or(0);
                        registrar_status(
                            &st,
                            format!(
                                "Pronto: duração {duracao:.2} s | pico {:.0}% | abriu em {abriu_ms} ms.",
                                pico * 100.0
                            ),
                        );
                        if let Ok(mut slot) = st.ultimo_wav.lock() {
                            *slot = Some(w);
                        }
                    }
                    None => {
                        registrar_status(&st, "Áudio curto demais ou gravação vazia.");
                    }
                }
                break;
            }
        }
        thread::sleep(Duration::from_millis(40));
    }

    st.gravando.store(false, Ordering::Release);
}

fn ouvir_ultima_gravacao(st: Arc<EstadoVivo>) {
    if st.gravando.load(Ordering::Acquire) {
        registrar_status(&st, "Aguarde a gravação terminar antes de ouvir.");
        st.tocando.store(false, Ordering::Release);
        return;
    }
    // Tira o áudio da trava enquanto toca: quem fecha a janela também precisa dela.
    let Some(wav) = st.ultimo_wav.lock().ok().and_then(|mut s| s.take()) else {
        registrar_status(&st, "Ainda não há gravação na memória.");
        st.tocando.store(false, Ordering::Release);
        return;
    };
    registrar_status(&st, "Reproduzindo gravação da memória...");
    let ptr = wav.como_bytes().as_ptr().cast::<u16>();
    // SAFETY: `wav` fica vivo e imóvel durante toda a chamada `SND_SYNC`
    // com `SND_MEMORY`, e `PlaySoundW` só lê o buffer WAV na memória.
    let ok = unsafe { PlaySoundW(PCWSTR(ptr), None, SND_MEMORY | SND_SYNC) }.as_bool();
    if !st.fechando.load(Ordering::Acquire)
        && let Ok(mut slot) = st.ultimo_wav.lock()
    {
        slot.get_or_insert(wav);
    }
    if ok {
        registrar_status(&st, "Reprodução concluída.");
    } else {
        registrar_status(&st, "Não foi possível reproduzir o áudio.");
    }
    st.tocando.store(false, Ordering::Release);
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam.0 & 0xFFFF;
            if let Some(st) = VIVO.get() {
                if id == ID_GRAVAR && !st.gravando.swap(true, Ordering::AcqRel) {
                    let st_c = Arc::clone(st);
                    let _ = thread::Builder::new()
                        .name("NoclipVozVivo".to_owned())
                        .spawn(move || gravar_tres_segundos(st_c));
                } else if id == ID_OUVIR && !st.tocando.swap(true, Ordering::AcqRel) {
                    let st_c = Arc::clone(st);
                    let _ = thread::Builder::new()
                        .name("NoclipVozOuvir".to_owned())
                        .spawn(move || ouvir_ultima_gravacao(st_c));
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(st) = VIVO.get() {
                st.fechando.store(true, Ordering::Release);
                // SAFETY: interrompe eventual reprodução de áudio antes de zerar o buffer.
                let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0)) };
                if let Ok(mut rec) = st.gravador.lock() {
                    rec.cancel();
                }
                if let Ok(mut slot) = st.ultimo_wav.lock() {
                    // `Drop` de `Wav` zera toda a memória do áudio.
                    *slot = None;
                }
            }
            // SAFETY: encerra o laço de mensagens da janela.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            // SAFETY: delega demais mensagens ao procedimento padrão do Windows.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn modo_ao_vivo() -> Result<(), String> {
    // SAFETY: `GetModuleHandleW(None)` retorna o módulo do executável atual.
    let hinst = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let cls_main = to_wide("NoclipVozAoVivoMain");
    // SAFETY: pincel branco padrão do sistema.
    let brush = HBRUSH(unsafe { GetStockObject(WHITE_BRUSH) }.0);

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst.into(),
        hbrBackground: brush,
        lpszClassName: PCWSTR(cls_main.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `WNDCLASSW` válido com nome terminado em NUL.
    let _ = unsafe { RegisterClassW(&wc) };

    let st = Arc::new(EstadoVivo {
        hwnd_status: AtomicIsize::new(0),
        hwnd_volume: AtomicIsize::new(0),
        gravando: AtomicBool::new(false),
        tocando: AtomicBool::new(false),
        fechando: AtomicBool::new(false),
        gravador: Mutex::new(VoiceRecorder::new()),
        ultimo_wav: Mutex::new(None),
        linhas: Mutex::new(Vec::new()),
    });
    let _ = VIVO.set(Arc::clone(&st));

    let titulo = to_wide("Noclip — Teste ao vivo de voz");
    // SAFETY: cria a janela principal do exemplo.
    let hwnd_main = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_main.as_ptr()),
            PCWSTR(titulo.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            540,
            360,
            None,
            None,
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW main: {e}"))?;

    let cls_btn = to_wide("BUTTON");
    let cls_edit = to_wide("EDIT");
    let txt_gravar = to_wide("Gravar 3 segundos");
    let txt_ouvir = to_wide("Ouvir");

    // SAFETY: cria botão filho de `hwnd_main`.
    let _ = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_btn.as_ptr()),
            PCWSTR(txt_gravar.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            12,
            12,
            160,
            30,
            Some(hwnd_main),
            Some(HMENU(ID_GRAVAR as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    };
    // SAFETY: cria botão filho de `hwnd_main`.
    let _ = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_btn.as_ptr()),
            PCWSTR(txt_ouvir.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_PUSHBUTTON as u32),
            184,
            12,
            110,
            30,
            Some(hwnd_main),
            Some(HMENU(ID_OUVIR as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    };

    // SAFETY: campo somente leitura para o medidor de volume ao vivo.
    let h_volume = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_edit.as_ptr()),
            PCWSTR::null(),
            WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_READONLY as u32),
            12,
            54,
            492,
            26,
            Some(hwnd_main),
            Some(HMENU(ID_VOLUME as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW volume: {e}"))?;
    st.hwnd_volume.store(h_volume.0 as isize, Ordering::Release);
    definir_texto(h_volume, &barra_volume(0.0));

    // SAFETY: painel de status somente leitura igual ao `examples/entrada.rs`.
    let h_status = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(cls_edit.as_ptr()),
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32),
            12,
            92,
            492,
            210,
            Some(hwnd_main),
            Some(HMENU(ID_STATUS as *mut c_void)),
            Some(hinst.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW status: {e}"))?;
    st.hwnd_status.store(h_status.0 as isize, Ordering::Release);
    registrar_status(
        &st,
        "Clique em 'Gravar 3 segundos' para testar o microfone. Nada é salvo em disco.",
    );

    // SAFETY: exibe a janela principal.
    let _ = unsafe { ShowWindow(hwnd_main, SW_SHOW) };
    let mut msg = MSG::default();
    loop {
        // SAFETY: laço de mensagens padrão da thread da UI.
        let r = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if r.0 <= 0 {
            break;
        }
        // SAFETY: `msg` preenchido por `GetMessageW`.
        let _ = unsafe { TranslateMessage(&msg) };
        // SAFETY: `msg` preenchido por `GetMessageW`.
        let _ = unsafe { DispatchMessageW(&msg) };
    }
    // SAFETY: garante destruição caso saia do laço com janela aberta.
    let _ = unsafe { DestroyWindow(hwnd_main) };
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let res = if args.iter().any(|a| a == "--casos") {
        modo_casos()
    } else {
        modo_ao_vivo()
    };
    if let Err(e) = res {
        eprintln!("Erro: {e}");
        std::process::exit(1);
    }
}
