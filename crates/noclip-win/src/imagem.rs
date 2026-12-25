//! Redução de imagem, JPEG (4:2:0), PNG sem perda e recorte 1:1 via WIC (Windows Imaging Component).
//!
//! Nota: WebP não existe nativamente no WIC do Windows 10; a configuração `webp` vira JPEG
//! na camada chamadora (fase 4).

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::null;

use noclip_core::contrato::{Area, Frame, Rect};
use noclip_core::quadro::{crop_box, preview_size};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatJpeg, GUID_ContainerFormatPng,
    GUID_WICPixelFormat24bppBGR, GUID_WICPixelFormat32bppBGR, IWICBitmapFrameEncode,
    IWICBitmapSource, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICBitmapInterpolationModeHighQualityCubic, WICJpegYCrCbSubsampling420,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, IPropertyBag2, PROPBAG2,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Variant::{VARIANT, VT_R4, VT_UI1};
use windows::core::{Error, GUID, Interface, PWSTR, w};

struct ComGuard {
    inicializado: bool,
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.inicializado {
            // SAFETY: corresponde ao `CoInitializeEx` bem-sucedido na mesma thread (`!Send`).
            // Como `_com` é o último campo de `Imagens`, `factory` já foi liberada antes disto.
            unsafe { CoUninitialize() };
        }
    }
}

/// Fábrica WIC que vive numa thread só (`!Send`, `!Sync`).
pub struct Imagens {
    factory: IWICImagingFactory,
    _com: ComGuard,
    _nao_enviar: PhantomData<*const ()>,
}

impl Imagens {
    /// Cria a fábrica WIC na thread atual.
    pub fn novo() -> Result<Self, Error> {
        // SAFETY: inicializa COM na thread atual; aceita `RPC_E_CHANGED_MODE` caso já inicializado.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let com_inicializado = if hr.is_ok() {
            true
        } else if hr == RPC_E_CHANGED_MODE {
            false
        } else {
            return Err(Error::from(hr));
        };
        let com = ComGuard {
            inicializado: com_inicializado,
        };

        // SAFETY: COM está inicializado na thread atual; `CLSID_WICImagingFactory` cria `IWICImagingFactory`.
        let factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;

        Ok(Self {
            factory,
            _com: com,
            _nao_enviar: PhantomData,
        })
    }

    /// Reduz o `Frame` para caber em `max` usando `HighQualityCubic`, sem aumentar.
    pub fn preview(&self, frame: &Frame, max: (u32, u32)) -> Result<Frame, Error> {
        validar_frame(frame)?;
        let (dw, dh) = preview_size(frame.width, frame.height, max.0, max.1);
        if dw == frame.width && dh == frame.height {
            return Ok(frame.clone());
        }

        let src_stride = frame
            .width
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let dst_stride = dw.checked_mul(4).ok_or_else(|| Error::from(E_INVALIDARG))?;
        let dst_len = (dst_stride as usize)
            .checked_mul(dh as usize)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;

        // SAFETY: `frame.bgrx` tem tamanho validado (`width * height * 4`) e vive durante as chamadas WIC.
        unsafe {
            let src_bmp = self.factory.CreateBitmapFromMemory(
                frame.width,
                frame.height,
                &GUID_WICPixelFormat32bppBGR,
                src_stride,
                &frame.bgrx,
            )?;
            let scaler = self.factory.CreateBitmapScaler()?;
            scaler.Initialize(&src_bmp, dw, dh, WICBitmapInterpolationModeHighQualityCubic)?;
            let mut bgrx = vec![0u8; dst_len];
            scaler.CopyPixels(null(), dst_stride, &mut bgrx)?;
            Ok(Frame {
                width: dw,
                height: dh,
                bgrx,
            })
        }
    }

    /// Codifica o `Frame` em JPEG 4:2:0. `qualidade` segue a escala do Pillow (`1..=100`): com
    /// 4:2:0, a mesma qualidade no WIC dá o mesmo tamanho de arquivo.
    pub fn encode_jpeg(&self, frame: &Frame, qualidade: u8) -> Result<Vec<u8>, Error> {
        validar_frame(frame)?;
        let stride = frame
            .width
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;

        // SAFETY: `frame.bgrx` tem tamanho validado e todos os objetos COM são liberados por RAII.
        unsafe {
            let src_bmp = self.factory.CreateBitmapFromMemory(
                frame.width,
                frame.height,
                &GUID_WICPixelFormat32bppBGR,
                stride,
                &frame.bgrx,
            )?;
            let stream = CreateStreamOnHGlobal(Default::default(), true)?;
            let encoder = self
                .factory
                .CreateEncoder(&GUID_ContainerFormatJpeg, null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

            let mut frame_enc: Option<IWICBitmapFrameEncode> = None;
            let mut props: Option<IPropertyBag2> = None;
            encoder.CreateNewFrame(&mut frame_enc, &mut props)?;
            let frame_enc = frame_enc.ok_or_else(|| Error::from(E_FAIL))?;

            if let Some(bag) = props.as_ref() {
                let mut val_q = VARIANT::default();
                (*val_q.Anonymous.Anonymous).vt = VT_R4;
                (*val_q.Anonymous.Anonymous).Anonymous.fltVal =
                    f32::from(qualidade.clamp(1, 100)) / 100.0;
                let prop_q = PROPBAG2 {
                    pstrName: PWSTR(w!("ImageQuality").as_ptr() as *mut u16),
                    ..Default::default()
                };
                bag.Write(1, &prop_q, &val_q)?;

                let mut val_sub = VARIANT::default();
                (*val_sub.Anonymous.Anonymous).vt = VT_UI1;
                (*val_sub.Anonymous.Anonymous).Anonymous.bVal = WICJpegYCrCbSubsampling420.0 as u8;
                let prop_sub = PROPBAG2 {
                    pstrName: PWSTR(w!("JpegYCrCbSubsampling").as_ptr() as *mut u16),
                    ..Default::default()
                };
                bag.Write(1, &prop_sub, &val_sub)?;
            }

            frame_enc.Initialize(props.as_ref())?;
            frame_enc.SetSize(frame.width, frame.height)?;
            let mut pf: GUID = GUID_WICPixelFormat24bppBGR;
            frame_enc.SetPixelFormat(&mut pf)?;
            let src: IWICBitmapSource = src_bmp.cast()?;
            frame_enc.WriteSource(&src, null())?;
            frame_enc.Commit()?;
            encoder.Commit()?;

            ler_stream(&stream)
        }
    }

    /// Codifica o `Frame` em PNG sem perda.
    pub fn encode_png(&self, frame: &Frame) -> Result<Vec<u8>, Error> {
        validar_frame(frame)?;
        let stride = frame
            .width
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;

        // SAFETY: `frame.bgrx` tem tamanho validado e todos os objetos COM são liberados por RAII.
        unsafe {
            let src_bmp = self.factory.CreateBitmapFromMemory(
                frame.width,
                frame.height,
                &GUID_WICPixelFormat32bppBGR,
                stride,
                &frame.bgrx,
            )?;
            let stream = CreateStreamOnHGlobal(Default::default(), true)?;
            let encoder = self
                .factory
                .CreateEncoder(&GUID_ContainerFormatPng, null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;

            let mut frame_enc: Option<IWICBitmapFrameEncode> = None;
            encoder.CreateNewFrame(&mut frame_enc, null::<Option<IPropertyBag2>>() as *mut _)?;
            let frame_enc = frame_enc.ok_or_else(|| Error::from(E_FAIL))?;

            frame_enc.Initialize(None)?;
            frame_enc.SetSize(frame.width, frame.height)?;
            let mut pf: GUID = GUID_WICPixelFormat24bppBGR;
            frame_enc.SetPixelFormat(&mut pf)?;
            let src: IWICBitmapSource = src_bmp.cast()?;
            frame_enc.WriteSource(&src, null())?;
            frame_enc.Commit()?;
            encoder.Commit()?;

            ler_stream(&stream)
        }
    }

    /// Recorta uma `Area` normalizada `0..=1000` direto do `Frame` nativo em PNG 1:1 sem perda.
    pub fn crop_zoom(&self, frame: &Frame, area: Area) -> Result<(Vec<u8>, Rect), Error> {
        validar_frame(frame)?;
        let rect =
            crop_box(frame.width, frame.height, area).ok_or_else(|| Error::from(E_INVALIDARG))?;
        let cw = (rect.right - rect.left) as u32;
        let ch = (rect.bottom - rect.top) as u32;
        let mut bgrx = vec![0u8; (cw as usize) * (ch as usize) * 4];
        let src_stride = frame.width as usize * 4;
        let dst_stride = cw as usize * 4;
        for row in 0..ch as usize {
            let sy = rect.top as usize + row;
            let s0 = sy * src_stride + rect.left as usize * 4;
            let d0 = row * dst_stride;
            bgrx[d0..d0 + dst_stride].copy_from_slice(&frame.bgrx[s0..s0 + dst_stride]);
        }
        let recorte = Frame {
            width: cw,
            height: ch,
            bgrx,
        };
        let png = self.encode_png(&recorte)?;
        Ok((png, rect))
    }
}

fn validar_frame(frame: &Frame) -> Result<(), Error> {
    if frame.width == 0 || frame.height == 0 {
        return Err(Error::from(E_INVALIDARG));
    }
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| Error::from(E_INVALIDARG))?;
    if frame.bgrx.len() != expected {
        return Err(Error::from(E_INVALIDARG));
    }
    Ok(())
}

/// # Safety
/// `stream` deve ser um `IStream` válido recém-preenchido pelo encoder WIC.
unsafe fn ler_stream(stream: &windows::Win32::System::Com::IStream) -> Result<Vec<u8>, Error> {
    let mut stat = STATSTG::default();
    // SAFETY: `stream` é um `IStream` válido.
    unsafe {
        stream.Stat(&mut stat, STATFLAG_NONAME)?;
        let size = usize::try_from(stat.cbSize).map_err(|_| Error::from(E_FAIL))?;
        let size_u32 = u32::try_from(size).map_err(|_| Error::from(E_FAIL))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut buf = vec![0u8; size];
        let mut lidos = 0u32;
        stream
            .Read(buf.as_mut_ptr() as *mut c_void, size_u32, Some(&mut lidos))
            .ok()?;
        buf.truncate(lidos as usize);
        Ok(buf)
    }
}
