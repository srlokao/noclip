//! Captura de região da tela via GDI (`BitBlt` + `CreateDIBSection` 32 bits reutilizável).
//!
//! A máscara da cápsula não entra aqui: quem chama aplica `noclip_core::quadro::mask`.

use std::ffi::c_void;
use std::ptr::null_mut;

use noclip_core::contrato::{Frame, Rect};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::core::Error;

/// Limite superior por lado (em pixels) e total de bytes por quadro (256 MiB) para evitar estouro.
pub const MAX_LADO_PX: u32 = 16_384;
pub const MAX_BYTES_QUADRO: usize = 256 * 1024 * 1024;

struct ScreenDc(HDC);

impl ScreenDc {
    fn adquirir() -> Result<Self, Error> {
        // SAFETY: `GetDC(None)` obtém o DC da tela virtual inteira; `Drop` libera com `ReleaseDC`.
        let hdc = unsafe { GetDC(None) };
        if hdc.is_invalid() {
            return Err(Error::from(E_FAIL));
        }
        Ok(Self(hdc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: `self.0` foi obtido por `GetDC(None)` e ainda não foi liberado.
        unsafe {
            let _ = ReleaseDC(None, self.0);
        }
    }
}

struct DibCache {
    mem_dc: HDC,
    bmp: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u8,
    width: u32,
    height: u32,
    byte_len: usize,
}

impl DibCache {
    fn criar(screen_dc: HDC, width: u32, height: u32, byte_len: usize) -> Result<Self, Error> {
        // SAFETY: `screen_dc` é um DC válido; cada recurso GDI criado é liberado em caso de erro.
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            if mem_dc.is_invalid() {
                return Err(Error::from(E_FAIL));
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width as i32,
                    biHeight: -(height as i32), // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut c_void = null_mut();
            let bmp = match CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(mem_dc);
                    return Err(e);
                }
            };
            if bits.is_null() {
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem_dc);
                return Err(Error::from(E_FAIL));
            }
            let old_obj = SelectObject(mem_dc, bmp.into());
            if old_obj.is_invalid() {
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(mem_dc);
                return Err(Error::from(E_FAIL));
            }
            Ok(Self {
                mem_dc,
                bmp,
                old_obj,
                bits: bits as *mut u8,
                width,
                height,
                byte_len,
            })
        }
    }
}

impl Drop for DibCache {
    fn drop(&mut self) {
        // SAFETY: restaura o bitmap anterior antes de deletar `bmp` e `mem_dc`.
        unsafe {
            let _ = SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

/// Capturador GDI de regiões da tela. Reaproveita DC compatível e DIBSection quando o tamanho
/// se repete, sem vazar objetos GDI em caminhos de erro.
#[derive(Default)]
pub struct Capturer {
    cache: Option<DibCache>,
}

impl Capturer {
    pub fn new() -> Self {
        Self { cache: None }
    }

    /// Fotografa a região `rect` (em coordenadas da tela virtual, aceitando negativas).
    /// Áreas fora dos monitores saem pretas, nunca com lixo da foto anterior.
    pub fn grab(&mut self, rect: Rect) -> Result<Frame, Error> {
        let (width, height, byte_len) = validar_retangulo(rect)?;
        let screen = ScreenDc::adquirir()?;

        let precisa_recriar = match self.cache.as_ref() {
            Some(c) => c.width != width || c.height != height,
            None => true,
        };
        if precisa_recriar {
            self.cache = None;
            self.cache = Some(DibCache::criar(screen.0, width, height, byte_len)?);
        }

        let Some(cache) = self.cache.as_ref() else {
            return Err(Error::from(E_FAIL));
        };

        // Zera o buffer antes do BitBlt: pixels fora dos monitores saem pretos, nunca lixo anterior.
        // SAFETY: `cache.bits` aponta para `cache.byte_len` bytes válidos do DIB selecionado.
        unsafe {
            std::ptr::write_bytes(cache.bits, 0, cache.byte_len);
        }

        // Sem `CAPTUREBLT` (evita piscar do cursor; sob DWM no Windows 10, `SRCCOPY` já captura
        // janelas `WS_EX_LAYERED` normalmente).
        // SAFETY: `cache.mem_dc` e `screen.0` são DCs válidos e `width`/`height` cabem em `i32`.
        let blt = unsafe {
            BitBlt(
                cache.mem_dc,
                0,
                0,
                width as i32,
                height as i32,
                Some(screen.0),
                rect.left,
                rect.top,
                SRCCOPY,
            )
        };
        if let Err(e) = blt {
            // Falha na captura: descarta o cache para a próxima chamada tentar do zero.
            self.cache = None;
            return Err(e);
        }

        // SAFETY: `GdiFlush` garante que o `BitBlt` terminou de escrever em `cache.bits` antes da leitura.
        unsafe {
            let _ = GdiFlush();
        }

        // SAFETY: `cache.bits` aponta para `cache.byte_len` bytes inicializados e válidos.
        let bgrx = unsafe { std::slice::from_raw_parts(cache.bits, cache.byte_len) }.to_vec();
        Ok(Frame {
            width,
            height,
            bgrx,
        })
    }
}

fn validar_retangulo(rect: Rect) -> Result<(u32, u32, usize), Error> {
    let w_i64 = i64::from(rect.right) - i64::from(rect.left);
    let h_i64 = i64::from(rect.bottom) - i64::from(rect.top);
    if w_i64 <= 0 || h_i64 <= 0 {
        return Err(Error::from(E_INVALIDARG));
    }
    let width = u32::try_from(w_i64).map_err(|_| Error::from(E_INVALIDARG))?;
    let height = u32::try_from(h_i64).map_err(|_| Error::from(E_INVALIDARG))?;
    if width > MAX_LADO_PX || height > MAX_LADO_PX {
        return Err(Error::from(E_INVALIDARG));
    }
    let byte_len = usize::try_from(width)
        .ok()
        .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
        .and_then(|px| px.checked_mul(4))
        .filter(|&bytes| bytes <= MAX_BYTES_QUADRO)
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    Ok((width, height, byte_len))
}
