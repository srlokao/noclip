#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use noclip_core::contrato::{Area, Frame};
use noclip_win::imagem::Imagens;
use windows::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};

fn solid_frame(w: u32, h: u32, rgb: [u8; 3]) -> Frame {
    let mut bgrx = vec![0u8; (w as usize) * (h as usize) * 4];
    for px in bgrx.as_chunks_mut::<4>().0 {
        px[0] = rgb[2];
        px[1] = rgb[1];
        px[2] = rgb[0];
        px[3] = 255;
    }
    Frame {
        width: w,
        height: h,
        bgrx,
    }
}

fn fill_rect(frame: &mut Frame, x0: u32, y0: u32, x1: u32, y1: u32, rgb: [u8; 3]) {
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            let i = (y as usize * frame.width as usize + x as usize) * 4;
            frame.bgrx[i] = rgb[2];
            frame.bgrx[i + 1] = rgb[1];
            frame.bgrx[i + 2] = rgb[0];
            frame.bgrx[i + 3] = 255;
        }
    }
}

/// Lê largura e altura direto do chunk IHDR de um PNG válido.
fn png_dimensoes(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || &png[0..8] != b"\x89PNG\r\n\x1a\n" || &png[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    Some((w, h))
}

/// Lê o fator de subamostragem do componente Y no marcador SOF0 (`FF C0`) do JPEG.
/// `0x22` indica 4:2:0 (2×2 em Y, 1×1 em Cb/Cr).
fn jpeg_y_sampling(jpeg: &[u8]) -> Option<u8> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 4 < jpeg.len() {
        if jpeg[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = jpeg[i + 1];
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        let len = u16::from_be_bytes([jpeg[i + 2], jpeg[i + 3]]) as usize;
        if marker == 0xC0 && i + 12 < jpeg.len() {
            // SOF0: len(2) + prec(1) + h(2) + w(2) + ncomp(1) + comp1_id(1) + comp1_sampling(1)
            return Some(jpeg[i + 11]);
        }
        if len < 2 {
            break;
        }
        i += 2 + len;
    }
    None
}

fn contadores() -> (u32, u32, usize) {
    // SAFETY: consulta contadores do próprio processo.
    unsafe {
        let proc = GetCurrentProcess();
        let gdi = GetGuiResources(proc, GR_GDIOBJECTS);
        let mut handles = 0u32;
        let _ = GetProcessHandleCount(proc, &mut handles);
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX {
            cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        let _ = K32GetProcessMemoryInfo(
            proc,
            &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            pmc.cb,
        );
        (gdi, handles, pmc.PrivateUsage)
    }
}

#[test]
fn test_crop_zoom_preserves_native_resolution() {
    let mut full = solid_frame(2000, 1200, [255, 255, 255]);
    fill_rect(&mut full, 1000, 600, 1100, 660, [0x1E, 0x51, 0xE8]);

    let imagens = Imagens::novo().unwrap();
    let (png, rect) = imagens
        .crop_zoom(
            &full,
            Area {
                x1: 450,
                y1: 450,
                x2: 550,
                y2: 550,
            },
        )
        .unwrap();
    let (w, h) = png_dimensoes(&png).expect("PNG inválido");
    assert_eq!(w, (rect.right - rect.left) as u32);
    assert_eq!(h, (rect.bottom - rect.top) as u32);
    assert!(w >= 190);
}

#[test]
fn preview_reduz_sem_aumentar_e_jpeg_usa_420() {
    let imagens = Imagens::novo().unwrap();

    let grande = solid_frame(1600, 900, [40, 120, 200]);
    let red = imagens.preview(&grande, (1280, 900)).unwrap();
    assert_eq!((red.width, red.height), (1280, 720));

    let pequeno = solid_frame(640, 360, [40, 120, 200]);
    let mantido = imagens.preview(&pequeno, (1280, 900)).unwrap();
    assert_eq!((mantido.width, mantido.height), (640, 360));

    let jpg = imagens.encode_jpeg(&red, 82).unwrap();
    assert!(jpg.starts_with(&[0xFF, 0xD8]));
    assert!(jpg.ends_with(&[0xFF, 0xD9]));
    assert_eq!(
        jpeg_y_sampling(&jpg),
        Some(0x22),
        "JPEG WIC não saiu em subamostragem 4:2:0"
    );
}

#[test]
fn trezentas_codificacoes_sem_vazar_recursos() {
    let imagens = Imagens::novo().unwrap();
    let frame = solid_frame(640, 360, [100, 140, 180]);
    for _ in 0..5 {
        let _ = imagens.encode_jpeg(&frame, 82).unwrap();
    }
    let (gdi0, h0, mem0) = contadores();
    for i in 0..300 {
        if i % 3 == 0 {
            let _ = imagens.encode_png(&frame).unwrap();
        } else {
            let _ = imagens.encode_jpeg(&frame, 82).unwrap();
        }
    }
    let (gdi1, h1, mem1) = contadores();
    assert!(
        gdi1 <= gdi0 + 2,
        "vazamento de objetos GDI: antes={gdi0}, depois={gdi1}"
    );
    assert!(
        h1 <= h0 + 8,
        "vazamento de identificadores: antes={h0}, depois={h1}"
    );
    assert!(
        mem1 <= mem0 + 16 * 1024 * 1024,
        "aumento de memória privada: antes={mem0}, depois={mem1}"
    );
}
