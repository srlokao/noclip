#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::voz::{
    BYTES_PER_SECOND, CHANNELS, MAX_VOICE_SECONDS, MIN_BYTES, MIN_SECONDS, SAMPLE_RATE,
    SAMPLE_WIDTH, Wav, build_wav, rms_level, to_acp_block, zerar_bytes,
};

#[test]
fn constantes_conferem() {
    assert_eq!(SAMPLE_RATE, 16_000);
    assert_eq!(CHANNELS, 1);
    assert_eq!(SAMPLE_WIDTH, 2);
    assert_eq!(BYTES_PER_SECOND, 32_000);
    assert!((MIN_SECONDS - 0.15).abs() < 1e-12);
    assert_eq!(MIN_BYTES, 4_800);
    assert_eq!(MAX_VOICE_SECONDS, 15);
}

#[test]
fn build_wav_cabecalho_e_dados_vazio_par_impar() {
    let vazio = build_wav(&[]);
    assert_eq!(vazio.len(), 44);
    assert_eq!(&vazio.como_bytes()[0..4], b"RIFF");
    assert_eq!(&vazio.como_bytes()[4..8], &36u32.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[8..12], b"WAVE");
    assert_eq!(&vazio.como_bytes()[12..16], b"fmt ");
    assert_eq!(&vazio.como_bytes()[16..20], &16u32.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[20..22], &1u16.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[22..24], &1u16.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[24..28], &16_000u32.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[28..32], &32_000u32.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[32..34], &2u16.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[34..36], &16u16.to_le_bytes());
    assert_eq!(&vazio.como_bytes()[36..40], b"data");
    assert_eq!(&vazio.como_bytes()[40..44], &0u32.to_le_bytes());

    let impar = build_wav(&[1, 2, 3]);
    assert_eq!(impar.len(), 47);
    assert_eq!(&impar.como_bytes()[4..8], &39u32.to_le_bytes());
    assert_eq!(&impar.como_bytes()[40..44], &3u32.to_le_bytes());
    assert_eq!(&impar.como_bytes()[44..], &[1, 2, 3]);

    let par = build_wav(&[0x34, 0x12, 0xFF, 0x7F]);
    assert_eq!(par.len(), 48);
    assert_eq!(&par.como_bytes()[44..], &[0x34, 0x12, 0xFF, 0x7F]);
}

#[test]
fn wav_debug_mostra_apenas_tamanho() {
    let segredo = vec![0xABu8; 64];
    let wav = build_wav(&segredo);
    let texto = format!("{wav:?}");
    assert!(
        texto.contains("108"),
        "Debug deveria citar tamanho: {texto}"
    );
    assert!(
        !texto.contains("171") && !texto.contains("ab") && !texto.contains("AB"),
        "Debug não pode vazar bytes do áudio: {texto}"
    );
}

#[test]
fn zerar_bytes_limpa_todo_o_buffer() {
    let mut buf = vec![0x5Au8; 128];
    zerar_bytes(&mut buf);
    assert!(buf.iter().all(|&b| b == 0));
}

#[test]
fn rms_level_casos_limites() {
    assert_eq!(rms_level(&[]), 0.0);
    assert_eq!(rms_level(&[0xFF]), 0.0);
    assert_eq!(rms_level(&[0u8; 320]), 0.0);

    // Máximo negativo (-32768) não estoura inteiro e satura em 1.0
    let mut max_neg = Vec::with_capacity(64);
    for _ in 0..32 {
        max_neg.extend_from_slice(&i16::MIN.to_le_bytes());
    }
    assert_eq!(rms_level(&max_neg), 1.0);

    // Byte sobrando no fim é ignorado
    let mut com_sobra = Vec::new();
    com_sobra.extend_from_slice(&1000i16.to_le_bytes());
    let sem_sobra = com_sobra.clone();
    com_sobra.push(0x7F);
    assert!((rms_level(&com_sobra) - rms_level(&sem_sobra)).abs() < 1e-12);
}

#[test]
fn to_acp_block_formato_esperado() {
    let wav: Wav = build_wav(&[1, 2, 3, 4]);
    let bloco = to_acp_block(&wav);
    assert_eq!(bloco["type"], "audio");
    assert_eq!(bloco["mimeType"], "audio/wav");
    assert_eq!(bloco["data"], noclip_core::quadro::base64(wav.como_bytes()));
}
