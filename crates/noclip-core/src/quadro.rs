//! Contas puras sobre `Frame`: miniaturas, detecção de mudança, `settle`, recorte, máscara,
//! números nos controles (SoM) e base64. Sem `unsafe` e sem dependência de Windows.

use std::time::Duration;

use crate::contrato::{Area, Frame, Rect, UIElement};

pub const THUMB_WIDTH: u32 = 320;
pub const THUMB_HEIGHT: u32 = 180;
pub const BLOCK_SIZE: usize = 10;
pub const BLOCK_COLS: usize = (THUMB_WIDTH as usize) / BLOCK_SIZE;
pub const BLOCK_ROWS: usize = (THUMB_HEIGHT as usize) / BLOCK_SIZE;
pub const BLOCK_COUNT: usize = BLOCK_COLS * BLOCK_ROWS;

/// Diferença mínima por pixel na miniatura para contar como mudança (igual a `_PIXEL_DELTA` do Python).
const PIXEL_DELTA_MIN: u8 = 13;
const STABLE_SHARE: f64 = 0.92;
const ANIMATED_STREAK: u32 = 5;
const UNCHANGED_GRACE_MS: f64 = 250.0;

/// Cor de preenchimento da máscara da cápsula em RGB `(44, 46, 54)`.
pub const MASK_COLOR_RGB: [u8; 3] = [44, 46, 54];

/// Raio padrão do `same_patch` em pixels.
pub const SAME_PATCH_RADIUS: i32 = 24;

/// Precisão em ponto fixo do `Resample.c` do Pillow (`32 - 8 - 2 = 22`).
const PRECISION_BITS: u32 = 22;

/// Máscaras de transparência 6×8 dos algarismos `'0'..='9'` da fonte padrão do Pillow
/// (`ImageFont.load_default()`, tamanho 10, linhas `y = 2..10`).
pub const DIGIT_MASKS: [[[u8; 6]; 8]; 10] = [
    // '0'
    [
        [15, 176, 196, 176, 15, 0],
        [138, 114, 0, 115, 136, 0],
        [212, 26, 0, 27, 211, 0],
        [235, 2, 0, 2, 234, 0],
        [235, 2, 0, 2, 234, 0],
        [212, 26, 0, 27, 211, 0],
        [138, 114, 0, 115, 137, 0],
        [15, 176, 196, 176, 15, 0],
    ],
    // '1'
    [
        [0, 16, 160, 241, 0, 0],
        [0, 195, 109, 240, 0, 0],
        [0, 24, 0, 240, 0, 0],
        [0, 0, 0, 240, 0, 0],
        [0, 0, 0, 240, 0, 0],
        [0, 0, 0, 240, 0, 0],
        [0, 0, 0, 240, 0, 0],
        [0, 0, 0, 240, 0, 0],
    ],
    // '2'
    [
        [0, 98, 195, 208, 70, 0],
        [21, 193, 2, 40, 215, 0],
        [40, 85, 0, 11, 234, 0],
        [0, 0, 0, 95, 157, 0],
        [0, 0, 35, 212, 21, 0],
        [0, 12, 204, 55, 0, 0],
        [1, 173, 89, 0, 0, 0],
        [97, 244, 192, 192, 180, 0],
    ],
    // '3'
    [
        [10, 169, 192, 205, 75, 0],
        [118, 116, 0, 25, 224, 0],
        [17, 6, 0, 68, 219, 0],
        [0, 0, 163, 245, 67, 0],
        [0, 0, 0, 79, 162, 0],
        [147, 4, 0, 3, 237, 0],
        [162, 84, 0, 61, 198, 0],
        [30, 191, 193, 187, 40, 0],
    ],
    // '4'
    [
        [0, 0, 0, 74, 247, 0],
        [0, 0, 13, 198, 242, 0],
        [0, 0, 149, 86, 240, 0],
        [0, 60, 175, 0, 240, 0],
        [7, 200, 26, 0, 240, 0],
        [90, 213, 192, 192, 252, 162],
        [0, 0, 0, 0, 240, 0],
        [0, 0, 0, 0, 240, 0],
    ],
    // '5'
    [
        [69, 222, 192, 192, 132, 0],
        [93, 104, 0, 0, 0, 0],
        [118, 79, 0, 0, 0, 0],
        [143, 154, 196, 178, 35, 0],
        [142, 107, 0, 82, 190, 0],
        [32, 3, 0, 3, 235, 0],
        [168, 79, 0, 58, 190, 0],
        [37, 196, 192, 184, 35, 0],
    ],
    // '6'
    [
        [2, 146, 199, 194, 34, 0],
        [106, 133, 0, 81, 174, 0],
        [197, 36, 0, 6, 118, 0],
        [235, 114, 192, 175, 32, 0],
        [241, 83, 0, 83, 189, 0],
        [218, 3, 0, 3, 235, 0],
        [152, 65, 0, 65, 188, 0],
        [22, 179, 191, 187, 35, 0],
    ],
    // '7'
    [
        [168, 192, 192, 198, 236, 0],
        [0, 0, 0, 100, 130, 0],
        [0, 0, 1, 207, 22, 0],
        [0, 0, 78, 154, 0, 0],
        [0, 0, 193, 39, 0, 0],
        [0, 55, 177, 0, 0, 0],
        [0, 173, 62, 0, 0, 0],
        [36, 199, 0, 0, 0, 0],
    ],
    // '8'
    [
        [67, 198, 191, 195, 57, 0],
        [224, 33, 0, 35, 214, 0],
        [205, 52, 0, 54, 225, 0],
        [53, 248, 211, 248, 76, 0],
        [193, 83, 0, 85, 158, 0],
        [238, 2, 0, 3, 236, 0],
        [199, 61, 0, 60, 204, 0],
        [47, 193, 193, 192, 48, 0],
    ],
    // '9'
    [
        [33, 185, 192, 180, 23, 0],
        [187, 67, 0, 67, 151, 0],
        [235, 3, 0, 3, 217, 0],
        [189, 81, 0, 84, 240, 0],
        [33, 175, 191, 115, 234, 0],
        [122, 6, 0, 37, 196, 0],
        [174, 80, 0, 133, 107, 0],
        [36, 196, 199, 147, 2, 0],
    ],
];

struct BoxSpan {
    start: usize,
    len: usize,
    weight: i32,
}

/// Pré-calcula intervalos e pesos do filtro `BOX` exatamente como `precompute_coeffs` +
/// `normalize_coeffs_8bpc` em `Resample.c` do Pillow. Como o filtro `BOX` vale `1.0` num
/// subintervalo contíguo e `0.0` fora dele, todos os pesos ativos de uma saída são iguais.
fn precompute_box_coeffs(in_size: usize, out_size: usize) -> Vec<BoxSpan> {
    let scale = in_size as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = 0.5 * filterscale;
    let ss = 1.0 / filterscale;
    let factor = (1u64 << PRECISION_BITS) as f64;

    let mut spans = Vec::with_capacity(out_size);
    for xx in 0..out_size {
        let center = (xx as f64 + 0.5) * scale;
        let xmin = ((center - support + 0.5) as isize).max(0) as usize;
        let xmax_raw = ((center + support + 0.5) as isize).min(in_size as isize) as usize;
        let count = xmax_raw.saturating_sub(xmin);

        let mut first = None;
        let mut active = 0usize;
        for x in 0..count {
            let v = ((x + xmin) as f64 - center + 0.5) * ss;
            if v > -0.5 && v <= 0.5 {
                if first.is_none() {
                    first = Some(xmin + x);
                }
                active += 1;
            }
        }

        let weight = if active > 0 {
            let norm = 1.0 / active as f64;
            (0.5 + norm * factor) as i32
        } else {
            0
        };
        spans.push(BoxSpan {
            start: first.unwrap_or(xmin),
            len: active,
            weight,
        });
    }
    spans
}

#[inline]
fn clip8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[inline]
fn rgb_to_luma(r: u8, g: u8, b: u8) -> u8 {
    // Exatamente `L24(rgb) >> 16` em `Convert.c` do Pillow.
    ((r as u32 * 19595 + g as u32 * 38470 + b as u32 * 7471 + 0x8000) >> 16) as u8
}

/// Repete `img.resize((out_w, out_h), Image.Resampling.BOX).convert("L")` do Pillow, byte a byte.
fn resize_box_luma(frame: &Frame, out_w: usize, out_h: usize) -> Vec<u8> {
    let in_w = frame.width as usize;
    let in_h = frame.height as usize;
    if in_w == 0 || in_h == 0 || out_w == 0 || out_h == 0 {
        return vec![0u8; out_w * out_h];
    }
    let expected = in_w.saturating_mul(in_h).saturating_mul(4);
    if frame.bgrx.len() < expected {
        return vec![0u8; out_w * out_h];
    }

    let round_bias: i32 = 1 << (PRECISION_BITS - 1);
    let dy = in_h as isize - out_h as isize;
    let dx = in_w as isize - out_w as isize;
    // Mesma heurística de ordem de passadas do `Resample.c` do Pillow.
    let horizontal_first = !(dy > 0 && dy > dx * 2);

    if horizontal_first {
        // 1) Horizontal: BGRX (in_w × in_h) -> RGB (out_w × in_h)
        let horiz: Vec<u8> = if in_w == out_w {
            let mut buf = vec![0u8; out_w * in_h * 3];
            for (src, dst) in frame
                .bgrx
                .as_chunks::<4>()
                .0
                .iter()
                .zip(buf.as_chunks_mut::<3>().0.iter_mut())
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
            }
            buf
        } else {
            let cx = precompute_box_coeffs(in_w, out_w);
            let mut buf = vec![0u8; out_w * in_h * 3];
            for y in 0..in_h {
                let src_row = &frame.bgrx[y * in_w * 4..(y + 1) * in_w * 4];
                let dst_row = &mut buf[y * out_w * 3..(y + 1) * out_w * 3];
                for (span, dst) in cx.iter().zip(dst_row.as_chunks_mut::<3>().0.iter_mut()) {
                    let mut sr = 0i32;
                    let mut sg = 0i32;
                    let mut sb = 0i32;
                    let slice = &src_row[span.start * 4..(span.start + span.len) * 4];
                    for px in slice.as_chunks::<4>().0 {
                        sb += px[0] as i32;
                        sg += px[1] as i32;
                        sr += px[2] as i32;
                    }
                    dst[0] = clip8((round_bias + sr * span.weight) >> PRECISION_BITS);
                    dst[1] = clip8((round_bias + sg * span.weight) >> PRECISION_BITS);
                    dst[2] = clip8((round_bias + sb * span.weight) >> PRECISION_BITS);
                }
            }
            buf
        };

        // 2) Vertical + conversão para cinza L (varredura sequencial linha a linha para cache L1)
        let mut out = vec![0u8; out_w * out_h];
        if in_h == out_h {
            for (src, dst) in horiz.as_chunks::<3>().0.iter().zip(out.iter_mut()) {
                *dst = rgb_to_luma(src[0], src[1], src[2]);
            }
            return out;
        }
        let cy = precompute_box_coeffs(in_h, out_h);
        let row_stride = out_w * 3;
        let mut acc = vec![0i32; row_stride];
        for (yy, span) in cy.iter().enumerate() {
            acc.fill(0);
            for sy in span.start..(span.start + span.len) {
                let srow = &horiz[sy * row_stride..(sy + 1) * row_stride];
                for (a, &v) in acc.iter_mut().zip(srow.iter()) {
                    *a += v as i32;
                }
            }
            let w = span.weight;
            let dst_row = &mut out[yy * out_w..(yy + 1) * out_w];
            for (rgb, pixel) in acc.as_chunks::<3>().0.iter().zip(dst_row.iter_mut()) {
                let r = clip8((round_bias + rgb[0] * w) >> PRECISION_BITS);
                let g = clip8((round_bias + rgb[1] * w) >> PRECISION_BITS);
                let b = clip8((round_bias + rgb[2] * w) >> PRECISION_BITS);
                *pixel = rgb_to_luma(r, g, b);
            }
        }
        out
    } else {
        // 1) Vertical: BGRX (in_w × in_h) -> RGB (in_w × out_h)
        let cy = precompute_box_coeffs(in_h, out_h);
        let mut vert = vec![0u8; in_w * out_h * 3];
        let src_stride = in_w * 4;
        let mut acc = vec![0i32; in_w * 3];
        for (yy, span) in cy.iter().enumerate() {
            acc.fill(0);
            for sy in span.start..(span.start + span.len) {
                let srow = &frame.bgrx[sy * src_stride..(sy + 1) * src_stride];
                for (a, px) in acc
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .zip(srow.as_chunks::<4>().0.iter())
                {
                    a[0] += px[2] as i32;
                    a[1] += px[1] as i32;
                    a[2] += px[0] as i32;
                }
            }
            let w = span.weight;
            let dst_row = &mut vert[yy * in_w * 3..(yy + 1) * in_w * 3];
            for (a, d) in acc.iter().zip(dst_row.iter_mut()) {
                *d = clip8((round_bias + *a * w) >> PRECISION_BITS);
            }
        }

        // 2) Horizontal + conversão para cinza L
        let mut out = vec![0u8; out_w * out_h];
        if in_w == out_w {
            for (src, dst) in vert.as_chunks::<3>().0.iter().zip(out.iter_mut()) {
                *dst = rgb_to_luma(src[0], src[1], src[2]);
            }
            return out;
        }
        let cx = precompute_box_coeffs(in_w, out_w);
        for yy in 0..out_h {
            let src_row = &vert[yy * in_w * 3..(yy + 1) * in_w * 3];
            let dst_row = &mut out[yy * out_w..(yy + 1) * out_w];
            for (span, pixel) in cx.iter().zip(dst_row.iter_mut()) {
                let mut sr = 0i32;
                let mut sg = 0i32;
                let mut sb = 0i32;
                let slice = &src_row[span.start * 3..(span.start + span.len) * 3];
                for px in slice.as_chunks::<3>().0 {
                    sr += px[0] as i32;
                    sg += px[1] as i32;
                    sb += px[2] as i32;
                }
                *pixel = rgb_to_luma(
                    clip8((round_bias + sr * span.weight) >> PRECISION_BITS),
                    clip8((round_bias + sg * span.weight) >> PRECISION_BITS),
                    clip8((round_bias + sb * span.weight) >> PRECISION_BITS),
                );
            }
        }
        out
    }
}

/// Miniatura 320×180 em tons de cinza (`L`), idêntica byte a byte a `_thumbnail` do Python.
pub fn thumbnail(frame: &Frame) -> Vec<u8> {
    resize_box_luma(frame, THUMB_WIDTH as usize, THUMB_HEIGHT as usize)
}

/// Marca quais dos 32×18 blocos 10×10 tiveram diferença >= 13 entre duas miniaturas 320×180.
pub fn changed_blocks(a: &[u8], b: &[u8]) -> Vec<bool> {
    let tw = THUMB_WIDTH as usize;
    let th = THUMB_HEIGHT as usize;
    if a.len() < tw * th || b.len() < tw * th {
        return Vec::new();
    }
    let mut out = vec![false; BLOCK_COUNT];
    for by in 0..BLOCK_ROWS {
        for bx in 0..BLOCK_COLS {
            let mut hit = false;
            'block: for dy in 0..BLOCK_SIZE {
                let row = (by * BLOCK_SIZE + dy) * tw + bx * BLOCK_SIZE;
                for dx in 0..BLOCK_SIZE {
                    let i = row + dx;
                    if a[i].abs_diff(b[i]) >= PIXEL_DELTA_MIN {
                        hit = true;
                        break 'block;
                    }
                }
            }
            out[by * BLOCK_COLS + bx] = hit;
        }
    }
    out
}

/// `true` quando dois quadros têm o mesmo tamanho e pelo menos 92% dos blocos iguais.
pub fn frames_similar(old: &Frame, new: &Frame) -> bool {
    if old.width != new.width || old.height != new.height {
        return false;
    }
    let t1 = thumbnail(old);
    let t2 = thumbnail(new);
    let blocks = changed_blocks(&t1, &t2);
    if blocks.is_empty() {
        return true;
    }
    let changed = blocks.iter().filter(|&&b| b).count();
    (changed as f64) <= (blocks.len() as f64) * (1.0 - STABLE_SHARE)
}

/// Compara só a vizinhança `(x ± radius, y ± radius)` do ponto. Cursor de texto piscando conta como igual.
pub fn same_patch(old: &Frame, new: &Frame, px: (i32, i32), radius: i32) -> bool {
    if old.width != new.width || old.height != new.height {
        return false;
    }
    let w = old.width as i32;
    let h = old.height as i32;
    let (x, y) = px;
    if x < 0 || y < 0 || x >= w || y >= h || radius < 0 {
        return false;
    }
    let x0 = (x - radius).max(0) as usize;
    let y0 = (y - radius).max(0) as usize;
    let x1 = (x + radius + 1).min(w) as usize;
    let y1 = (y + radius + 1).min(h) as usize;
    if x1 <= x0 || y1 <= y0 {
        return false;
    }

    let stride = old.width as usize;
    let mut hist = [0u64; 256];
    for py in y0..y1 {
        let row = py * stride;
        for px_x in x0..x1 {
            let idx = (row + px_x) * 4;
            let db = old.bgrx[idx].abs_diff(new.bgrx[idx]);
            let dg = old.bgrx[idx + 1].abs_diff(new.bgrx[idx + 1]);
            let dr = old.bgrx[idx + 2].abs_diff(new.bgrx[idx + 2]);
            let d = db.max(dg).max(dr);
            hist[d as usize] += 1;
        }
    }

    let pixels = (x1 - x0) as u64 * (y1 - y0) as u64;
    let strong: u64 = hist[25..].iter().sum();
    let sum_val: u64 = hist.iter().enumerate().map(|(v, &c)| v as u64 * c).sum();
    let mean = sum_val as f64 / pixels as f64;
    (strong as f64) <= (pixels as f64) * 0.04 && mean <= 10.0
}

/// Os 256 bytes quantizados (`v / 16`) da miniatura 16×16 em cinza. App e título ficam com quem chama.
pub fn state_fingerprint(frame: &Frame) -> [u8; 256] {
    let small = resize_box_luma(frame, 16, 16);
    let mut out = [0u8; 256];
    for (dst, &v) in out.iter_mut().zip(small.iter()) {
        *dst = v / 16;
    }
    out
}

/// Tamanho da imagem reduzida para a IA (sem aumentar, arredondamento meio-para-o-par do Python).
pub fn preview_size(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (width, height);
    }
    let scale = (max_w as f64 / width as f64).min(max_h as f64 / height as f64);
    if scale >= 1.0 {
        return (width, height);
    }
    let nw = (width as f64 * scale).round_ties_even().max(1.0) as u32;
    let nh = (height as f64 * scale).round_ties_even().max(1.0) as u32;
    (nw, nh)
}

/// Converte uma `Area` normalizada `0..=1000` em retângulo de pixels na imagem nativa.
pub fn crop_box(width: u32, height: u32, area: Area) -> Option<Rect> {
    if width < 2 || height < 2 {
        return None;
    }
    if !(area.x1 < area.x2 && area.x2 <= 1000 && area.y1 < area.y2 && area.y2 <= 1000) {
        return None;
    }
    let w = width as i64;
    let h = height as i64;
    let px0 = ((area.x1 as f64 * width as f64) / 1000.0)
        .round_ties_even()
        .clamp(0.0, (w - 1) as f64) as i32;
    let py0 = ((area.y1 as f64 * height as f64) / 1000.0)
        .round_ties_even()
        .clamp(0.0, (h - 1) as f64) as i32;
    let px1 = ((area.x2 as f64 * width as f64) / 1000.0)
        .round_ties_even()
        .clamp((px0 as i64 + 1) as f64, w as f64) as i32;
    let py1 = ((area.y2 as f64 * height as f64) / 1000.0)
        .round_ties_even()
        .clamp((py0 as i64 + 1) as f64, h as f64) as i32;
    Some(Rect {
        left: px0,
        top: py0,
        right: px1,
        bottom: py1,
    })
}

/// Pinta de `(44, 46, 54)` a parte do retângulo da cápsula que cai na foto.
pub fn mask(frame: &mut Frame, capture_rect: Rect, capsule: Rect) {
    let x0 = capture_rect.left.max(capsule.left) - capture_rect.left;
    let y0 = capture_rect.top.max(capsule.top) - capture_rect.top;
    let x1 = capture_rect.right.min(capsule.right) - capture_rect.left;
    let y1 = capture_rect.bottom.min(capsule.bottom) - capture_rect.top;

    let w = frame.width as i32;
    let h = frame.height as i32;
    let x0 = x0.clamp(0, w) as usize;
    let y0 = y0.clamp(0, h) as usize;
    let x1 = x1.clamp(0, w) as usize;
    let y1 = y1.clamp(0, h) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let pixel = [MASK_COLOR_RGB[2], MASK_COLOR_RGB[1], MASK_COLOR_RGB[0], 255];
    let stride = frame.width as usize;
    for y in y0..y1 {
        let row = y * stride;
        for x in x0..x1 {
            let idx = (row + x) * 4;
            frame.bgrx[idx..idx + 4].copy_from_slice(&pixel);
        }
    }
}

#[inline]
fn set_rgb(frame: &mut Frame, x: i64, y: i64, rgb: [u8; 3]) {
    if x < 0 || y < 0 || x >= frame.width as i64 || y >= frame.height as i64 {
        return;
    }
    let idx = (y as usize * frame.width as usize + x as usize) * 4;
    frame.bgrx[idx] = rgb[2];
    frame.bgrx[idx + 1] = rgb[1];
    frame.bgrx[idx + 2] = rgb[0];
    frame.bgrx[idx + 3] = 255;
}

#[inline]
fn blend_white(frame: &mut Frame, x: i64, y: i64, alpha: u8) {
    if alpha == 0 || x < 0 || y < 0 || x >= frame.width as i64 || y >= frame.height as i64 {
        return;
    }
    let idx = (y as usize * frame.width as usize + x as usize) * 4;
    let a = alpha as u32;
    let inv = 255 - a;
    frame.bgrx[idx] = ((255 * a + frame.bgrx[idx] as u32 * inv + 127) / 255) as u8;
    frame.bgrx[idx + 1] = ((255 * a + frame.bgrx[idx + 1] as u32 * inv + 127) / 255) as u8;
    frame.bgrx[idx + 2] = ((255 * a + frame.bgrx[idx + 2] as u32 * inv + 127) / 255) as u8;
    frame.bgrx[idx + 3] = 255;
}

fn draw_rect_outline(frame: &mut Frame, x0: i64, y0: i64, x1: i64, y1: i64, rgb: [u8; 3]) {
    for x in x0..=x1 {
        set_rgb(frame, x, y0, rgb);
        set_rgb(frame, x, y1, rgb);
    }
    for y in y0..=y1 {
        set_rgb(frame, x0, y, rgb);
        set_rgb(frame, x1, y, rgb);
    }
}

/// Repete exatamente `ImageDraw.rounded_rectangle((px0, py0, px1, py1), radius=3, fill, outline, width=1)`
/// do Pillow para as pílulas do SoM (`pw >= 12`, `ph == 10`).
fn draw_pill_r3(
    frame: &mut Frame,
    px0: i64,
    py0: i64,
    pw: i64,
    ph: i64,
    fill: [u8; 3],
    outline: [u8; 3],
) {
    for dy in 0..=ph {
        let y = py0 + dy;
        if dy == 0 || dy == ph {
            for dx in 2..=(pw - 2) {
                set_rgb(frame, px0 + dx, y, outline);
            }
        } else if dy == 1 || dy == ph - 1 {
            set_rgb(frame, px0 + 1, y, outline);
            for dx in 2..=(pw - 2) {
                set_rgb(frame, px0 + dx, y, fill);
            }
            set_rgb(frame, px0 + pw - 1, y, outline);
        } else {
            set_rgb(frame, px0, y, outline);
            for dx in 1..=(pw - 1) {
                set_rgb(frame, px0 + dx, y, fill);
            }
            set_rgb(frame, px0 + pw, y, outline);
        }
    }
}

/// Desenha os números de Set-of-Mark direto no `Frame` já reduzido, pixel a pixel igual ao Python.
pub fn draw_som(
    frame: &mut Frame,
    elements: &[UIElement],
    crop_origin: (i32, i32),
    source_size: Option<(u32, u32)>,
) {
    if elements.is_empty() || frame.width == 0 || frame.height == 0 {
        return;
    }
    let (ox, oy) = (crop_origin.0 as i64, crop_origin.1 as i64);
    let use_screen_offset = ox != 0 || oy != 0;
    let w_img = frame.width as i64;
    let h_img = frame.height as i64;
    let (src_w, src_h) = match source_size {
        Some((sw, sh)) if sw > 0 && sh > 0 => (sw as f64, sh as f64),
        _ => (frame.width as f64, frame.height as f64),
    };

    const BOX_OUTLINE: [u8; 3] = [169, 154, 255];
    const PILL_FILL: [u8; 3] = [18, 18, 28];
    const PILL_OUTLINE: [u8; 3] = [255, 224, 102];

    for el in elements {
        let (rx0, ry0, rx1, ry1) = if use_screen_offset {
            (
                el.rect.left as i64 - ox,
                el.rect.top as i64 - oy,
                el.rect.right as i64 - ox,
                el.rect.bottom as i64 - oy,
            )
        } else {
            (
                el.rel_rect.left as i64,
                el.rel_rect.top as i64,
                el.rel_rect.right as i64,
                el.rel_rect.bottom as i64,
            )
        };

        let x0 = (rx0 as f64 * w_img as f64 / src_w).round_ties_even() as i64;
        let x1 = (rx1 as f64 * w_img as f64 / src_w).round_ties_even() as i64;
        let y0 = (ry0 as f64 * h_img as f64 / src_h).round_ties_even() as i64;
        let y1 = (ry1 as f64 * h_img as f64 / src_h).round_ties_even() as i64;

        let bx0 = x0.min(w_img - 1).max(0);
        let by0 = y0.min(h_img - 1).max(0);
        let bx1 = x1.min(w_img - 1).max(bx0 + 1);
        let by1 = y1.min(h_img - 1).max(by0 + 1);

        draw_rect_outline(frame, bx0, by0, bx1, by1, BOX_OUTLINE);

        let label = el.element_id.to_string();
        let tw = (label.len() as i64) * 6;
        let th = 8i64;
        let pad_x = 3i64;
        let pad_y = 1i64;
        let pw = tw + pad_x * 2;
        let ph = th + pad_y * 2;

        let px0 = bx0.min(w_img - pw - 1).max(0);
        let py0_raw = if by0 >= ph { by0 - ph + 2 } else { by0 };
        let py0 = py0_raw.min(h_img - ph - 1).max(0);

        draw_pill_r3(frame, px0, py0, pw, ph, PILL_FILL, PILL_OUTLINE);

        let text_x0 = px0 + pad_x;
        // `draw.text((px0 + pad_x, py0 + pad_y - 1), ...)` com glifo começando em y = 2.
        let text_y0 = py0 + pad_y - 1 + 2;
        for (idx, b) in label.bytes().enumerate() {
            if !b.is_ascii_digit() {
                continue;
            }
            let glyph = &DIGIT_MASKS[(b - b'0') as usize];
            let gx = text_x0 + (idx as i64) * 6;
            for (dy, row) in glyph.iter().enumerate() {
                let gy = text_y0 + dy as i64;
                for (dx, &alpha) in row.iter().enumerate() {
                    if alpha != 0 {
                        blend_white(frame, gx + dx as i64, gy, alpha);
                    }
                }
            }
        }
    }
}

/// Parâmetros do `settle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettleConfig {
    pub min_ms: u64,
    pub max_ms: u64,
    pub poll_ms: u64,
}

impl Default for SettleConfig {
    fn default() -> Self {
        Self {
            min_ms: 60,
            max_ms: 600,
            poll_ms: 45,
        }
    }
}

/// Erro do `settle`: cancelado ou falha na captura.
#[derive(Debug, PartialEq, Eq)]
pub enum SettleError<E> {
    Cancelled,
    Capture(E),
}

/// Espera a tela assentar depois de uma ação: devolve `(último quadro, mudou em relação a prev)`.
///
/// - `now`: relógio monotônico injetado.
/// - `wait`: espera pelo prazo indicado (ou `Duration::ZERO` para checar cancelamento);
///   deve retornar `false` imediatamente se cancelado.
/// - `mudou_desde_a_ultima_foto`: quando retorna `Some(false)`, reaproveita o quadro e a miniatura
///   anteriores sem fotografar de novo; com `Some(true)` ou `None`, fotografa.
pub fn settle<E, Grab, Clock, Wait, Changed>(
    prev: &Frame,
    cfg: SettleConfig,
    mut grab: Grab,
    mut now: Clock,
    mut wait: Wait,
    mut mudou_desde_a_ultima_foto: Option<Changed>,
) -> Result<(Frame, bool), SettleError<E>>
where
    Grab: FnMut() -> Result<Frame, E>,
    Clock: FnMut() -> Duration,
    Wait: FnMut(Duration) -> bool,
    Changed: FnMut() -> Option<bool>,
{
    let start = now();
    let deadline = start + Duration::from_millis(cfg.max_ms);
    let poll = Duration::from_millis(cfg.poll_ms.max(5));
    let reference = thumbnail(prev);
    let mut streak = [0u32; BLOCK_COUNT];

    let mut last_frame: Option<Frame> = None;
    let mut last_thumb: Option<Vec<u8>> = None;
    let mut has_last = false;
    let mut last_changed_from_prev = false;

    loop {
        if !wait(Duration::ZERO) {
            return Err(SettleError::Cancelled);
        }

        let skip_grab = mudou_desde_a_ultima_foto.as_mut().and_then(|f| f()) == Some(false);

        let (frame_changed_from_prev, new_frame, new_thumb) = if skip_grab {
            (last_changed_from_prev, None, None)
        } else {
            let frame = grab().map_err(SettleError::Capture)?;
            let thumb = thumbnail(&frame);
            let changed = frame.width != prev.width
                || frame.height != prev.height
                || changed_blocks(&reference, &thumb).into_iter().any(|b| b);
            (changed, Some(frame), Some(thumb))
        };

        let mut stable = false;
        if has_last {
            if skip_grab {
                // Mesma foto anterior: nenhum bloco mudou entre last e atual.
                streak.fill(0);
                stable = true;
            } else if let (Some(frame), Some(thumb)) = (new_frame.as_ref(), new_thumb.as_ref()) {
                let (prev_w, prev_h) = match last_frame.as_ref() {
                    Some(f) => (f.width, f.height),
                    None => (prev.width, prev.height),
                };
                if frame.width == prev_w && frame.height == prev_h {
                    let prev_thumb = last_thumb.as_deref().unwrap_or(&reference);
                    let blocks = changed_blocks(prev_thumb, thumb);
                    let mut moved_count = 0usize;
                    let mut animated = 0usize;
                    let mut rest = 0usize;
                    for (slot, &moved) in streak.iter_mut().zip(blocks.iter()) {
                        if moved {
                            *slot += 1;
                            moved_count += 1;
                            if *slot >= ANIMATED_STREAK {
                                animated += 1;
                            } else {
                                rest += 1;
                            }
                        } else {
                            *slot = 0;
                        }
                    }
                    let allowed = blocks.len() as f64 * (1.0 - STABLE_SHARE);
                    stable = (moved_count as f64) <= allowed;
                    if !stable && (animated as f64) < (blocks.len() as f64) * 0.6 {
                        stable = (rest as f64) <= allowed;
                    }
                }
            }
        }

        let current_now = now();
        let elapsed_ms = current_now.saturating_sub(start).as_secs_f64() * 1000.0;
        let done = (stable
            && elapsed_ms >= cfg.min_ms as f64
            && (frame_changed_from_prev || elapsed_ms >= UNCHANGED_GRACE_MS))
            || current_now >= deadline;

        if done {
            let final_frame = match new_frame {
                Some(f) => f,
                None => match last_frame {
                    Some(f) => f,
                    None => prev.clone(),
                },
            };
            return Ok((final_frame, frame_changed_from_prev));
        }

        has_last = true;
        last_changed_from_prev = frame_changed_from_prev;
        if let Some(frame) = new_frame {
            last_frame = Some(frame);
            last_thumb = new_thumb;
        }

        let wake = deadline.min(current_now + poll);
        let to_wait = wake.saturating_sub(current_now);
        if !wait(to_wait) {
            return Err(SettleError::Cancelled);
        }
    }
}

/// Codificação Base64 padrão (RFC 4648), sem dependência externa.
pub fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for c in chunks {
        let n = ((c[0] as u32) << 16) | ((c[1] as u32) << 8) | (c[2] as u32);
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(TABLE[((n >> 6) & 63) as usize] as char);
        out.push(TABLE[(n & 63) as usize] as char);
    }
    match remainder {
        [a] => {
            let n = (*a as u32) << 16;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        [a, b] => {
            let n = ((*a as u32) << 16) | ((*b as u32) << 8);
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}
