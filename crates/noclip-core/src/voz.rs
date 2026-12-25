//! Áudio PCM/WAV em memória: montagem do cabeçalho WAV, nível de volume e bloco ACP.
//! Sem Windows e sem `unsafe`.

use std::fmt;
use std::hint::black_box;

use serde_json::{Value, json};

pub const SAMPLE_RATE: u32 = 16_000;
pub const CHANNELS: u16 = 1;
pub const SAMPLE_WIDTH: u16 = 2;
pub const BYTES_PER_SECOND: usize =
    (SAMPLE_RATE as usize) * (CHANNELS as usize) * (SAMPLE_WIDTH as usize);
pub const MIN_SECONDS: f64 = 0.15;
pub const MIN_BYTES: usize = 4_800;
pub const MAX_VOICE_SECONDS: u64 = 15;

const WAV_HEADER_LEN: usize = 44;

/// Zera um trecho de bytes de forma que a otimização não remova a limpeza.
pub fn zerar_bytes(buf: &mut [u8]) {
    buf.fill(0);
    black_box(buf);
}

/// Gravação em formato WAV mantida apenas na memória.
/// Não implementa `Clone`, não expõe o áudio no `Debug` e zera os bytes ao ser descartada.
#[derive(PartialEq, Eq)]
pub struct Wav {
    bytes: Vec<u8>,
}

impl Wav {
    /// Os bytes de um WAV já pronto.
    pub fn de_bytes(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }

    pub fn como_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl fmt::Debug for Wav {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wav")
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl Drop for Wav {
    fn drop(&mut self) {
        zerar_bytes(&mut self.bytes);
    }
}

/// Empacota PCM 16 kHz, mono, 16 bits assinado em um WAV idêntico byte a byte ao `wave` do Python.
pub fn build_wav(pcm: &[u8]) -> Wav {
    let data_len = pcm.len().min((u32::MAX - 36) as usize);
    let data_len_u32 = data_len as u32;
    let riff_len_u32 = 36u32 + data_len_u32;
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(SAMPLE_WIDTH);
    let block_align = CHANNELS * SAMPLE_WIDTH;
    let bits_per_sample = SAMPLE_WIDTH * 8;

    let mut bytes = Vec::with_capacity(WAV_HEADER_LEN + data_len);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&riff_len_u32.to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&CHANNELS.to_le_bytes());
    bytes.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    bytes.extend_from_slice(&byte_rate.to_le_bytes());
    bytes.extend_from_slice(&block_align.to_le_bytes());
    bytes.extend_from_slice(&bits_per_sample.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len_u32.to_le_bytes());
    bytes.extend_from_slice(&pcm[..data_len]);

    Wav { bytes }
}

/// Volume de um trecho PCM de 16 bits, de 0 a 1: -50 dB é silêncio, -10 dB é o máximo.
pub fn rms_level(pcm: &[u8]) -> f64 {
    let n = pcm.len() / 2;
    if n == 0 {
        return 0.0;
    }
    let mut soma: u128 = 0;
    for par in pcm.as_chunks::<2>().0 {
        let amostra = i64::from(i16::from_le_bytes(*par));
        soma += (amostra * amostra) as u128;
    }
    let rms = ((soma as f64) / (n as f64)).sqrt();
    if rms < 1.0 {
        return 0.0;
    }
    ((20.0 * (rms / 32768.0).log10() + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// Codifica o WAV em um bloco de áudio ACP.
pub fn to_acp_block(wav: &Wav) -> Value {
    json!({
        "type": "audio",
        "mimeType": "audio/wav",
        "data": crate::quadro::base64(wav.como_bytes()),
    })
}
