//! Motor gráfico (Direct2D + DirectWrite sobre D3D11 WARP) e superfícies do compositor.

use std::{cell::Cell, ffi::c_void};

use windows::{
    Foundation::{Numerics::Vector2, Size},
    Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat},
    UI::Composition::{
        CompositionBitmapInterpolationMode, CompositionDrawingSurface, CompositionGraphicsDevice,
        CompositionStretch, CompositionSurfaceBrush, Compositor,
    },
    Win32::{
        Foundation::{HMODULE, POINT},
        Graphics::{
            Direct2D::{
                Common::{
                    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT,
                },
                D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
                D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
                D2D1_INTERPOLATION_MODE_LINEAR, D2D1_PRIMITIVE_BLEND_SOURCE_OVER,
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device,
                ID2D1DeviceContext, ID2D1Factory1,
            },
            Direct3D::{
                D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
            },
            Direct3D11::{
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice,
                ID3D11Device, ID3D11DeviceContext,
            },
            DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_DEFAULT, DWriteCreateFactory, IDWriteFactory,
            },
            Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice, IDXGISurface},
        },
        System::WinRT::Composition::{ICompositionDrawingSurfaceInterop, ICompositorInterop},
    },
    core::{Error, Interface},
};

/// Motor gráfico Direct2D + DirectWrite sobre dispositivo D3D11 WARP.
pub struct MotorGrafico {
    _d3d: ID3D11Device,
    _d3d_ctx: ID3D11DeviceContext,
    pub d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    pub d2d_ctx: ID2D1DeviceContext,
    pub dwrite: IDWriteFactory,
    pub comp_gfx: CompositionGraphicsDevice,
    desenhos: Cell<u32>,
}

fn propriedades_bitmap(opcoes: D2D1_BITMAP_OPTIONS) -> D2D1_BITMAP_PROPERTIES1 {
    D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: opcoes,
        ..Default::default()
    }
}

impl MotorGrafico {
    pub fn criar(compositor: &Compositor) -> Result<Self, Error> {
        let niveis = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let mut d3d: Option<ID3D11Device> = None;
        let mut d3d_ctx: Option<ID3D11DeviceContext> = None;
        // SAFETY: cria dispositivo D3D11 WARP com suporte a BGRA para Direct2D/Composition.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&niveis),
                D3D11_SDK_VERSION,
                Some(&mut d3d),
                None,
                Some(&mut d3d_ctx),
            )?;
        }
        let d3d = d3d.ok_or_else(Error::from_thread)?;
        let d3d_ctx = d3d_ctx.ok_or_else(Error::from_thread)?;

        let dxgi_dev: IDXGIDevice = d3d.cast()?;
        // SAFETY: cria factory D2D single-threaded (thread exclusiva da UI) e device context.
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }?;
        // SAFETY: `dxgi_dev` pertence ao device D3D11 WARP recém-criado.
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_dev) }?;
        // SAFETY: cria contexto de desenho D2D sem opções especiais.
        let d2d_ctx = unsafe { d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE) }?;
        // SAFETY: cria factory DirectWrite compartilhada.
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }?;
        // SAFETY: sem o reforço de contraste do Windows, que deixa o texto secundário claro demais.
        unsafe {
            let params = dwrite.CreateCustomRenderingParams(
                1.0,
                0.0,
                0.0,
                DWRITE_PIXEL_GEOMETRY_FLAT,
                DWRITE_RENDERING_MODE_DEFAULT,
            )?;
            d2d_ctx.SetTextRenderingParams(&params);
        }

        let comp_interop: ICompositorInterop = compositor.cast()?;
        // SAFETY: vincula `d2d_device` ao compositor para criar `CompositionDrawingSurface`.
        let comp_gfx = unsafe { comp_interop.CreateGraphicsDevice(&d2d_device) }?;

        Ok(Self {
            _d3d: d3d,
            _d3d_ctx: d3d_ctx,
            d2d_factory,
            _d2d_device: d2d_device,
            d2d_ctx,
            dwrite,
            comp_gfx,
            desenhos: Cell::new(0),
        })
    }

    /// Quantas superfícies já foram desenhadas.
    pub fn desenhos(&self) -> u32 {
        self.desenhos.get()
    }

    /// Reaproveita o mesmo dispositivo D3D11/D2D/DirectWrite e `CompositionGraphicsDevice`
    /// na mesma thread da UI, com contador de desenhos próprio.
    pub fn compartilhar(&self) -> Self {
        Self {
            _d3d: self._d3d.clone(),
            _d3d_ctx: self._d3d_ctx.clone(),
            d2d_factory: self.d2d_factory.clone(),
            _d2d_device: self._d2d_device.clone(),
            d2d_ctx: self.d2d_ctx.clone(),
            dwrite: self.dwrite.clone(),
            comp_gfx: self.comp_gfx.clone(),
            desenhos: Cell::new(0),
        }
    }

    pub fn criar_superficie(
        &self,
        w: f32,
        h: f32,
    ) -> Result<(CompositionDrawingSurface, ICompositionDrawingSurfaceInterop), Error> {
        let surface = self.comp_gfx.CreateDrawingSurface(
            Size {
                Width: w.max(1.0),
                Height: h.max(1.0),
            },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        let interop: ICompositionDrawingSurfaceInterop = surface.cast()?;
        Ok((surface, interop))
    }

    /// Limpa a superfície e chama `f` com a origem no canto dela.
    pub fn desenhar(
        &self,
        camada: &CamadaSuperficie,
        f: impl FnOnce(&ID2D1DeviceContext) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.desenhos.set(self.desenhos.get().wrapping_add(1));
        let mut offset = POINT::default();
        // SAFETY: inicia desenho na superfície inteira e a vincula como alvo do D2D.
        let alvo = unsafe {
            let dxgi: IDXGISurface = camada.interop.BeginDraw(None, &mut offset)?;
            self.d2d_ctx.CreateBitmapFromDxgiSurface(
                &dxgi,
                Some(&propriedades_bitmap(
                    D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                )),
            )
        };
        let res = alvo.and_then(|alvo| {
            // A superfície pode dividir um atlas: recorta e desloca para só tocar na própria área.
            // SAFETY: `alvo` acabou de ser criado; os pares de Begin/End e Push/Pop se fecham aqui.
            unsafe {
                self.d2d_ctx.SetTarget(&alvo);
                self.d2d_ctx.BeginDraw();
                let origem = windows::Foundation::Numerics::Matrix3x2::translation(
                    offset.x as f32,
                    offset.y as f32,
                );
                self.d2d_ctx.SetTransform(&origem);
                self.d2d_ctx.PushAxisAlignedClip(
                    &D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: camada.largura as f32,
                        bottom: camada.altura as f32,
                    },
                    D2D1_ANTIALIAS_MODE_ALIASED,
                );
            }
            self.preparar_contexto();
            let desenho = f(&self.d2d_ctx);
            // SAFETY: fecha o recorte e o `BeginDraw` abertos acima.
            let fim = unsafe {
                self.d2d_ctx.PopAxisAlignedClip();
                self.d2d_ctx
                    .SetTransform(&windows::Foundation::Numerics::Matrix3x2::identity());
                let fim = self.d2d_ctx.EndDraw(None, None);
                self.d2d_ctx.SetTarget(None);
                fim
            };
            desenho.and(fim)
        });
        // SAFETY: encerra o `BeginDraw` da superfície iniciado acima.
        let fim = unsafe { camada.interop.EndDraw() };
        res.and(fim)
    }

    /// Fundo transparente, texto em tons de cinza (ClearType não serve em alfa) e mistura normal.
    fn preparar_contexto(&self) {
        // SAFETY: só ajusta o estado do contexto dentro do `BeginDraw` ativo.
        unsafe {
            self.d2d_ctx.Clear(None);
            self.d2d_ctx
                .SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.d2d_ctx
                .SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
        }
    }

    /// Bitmap em memória que serve de alvo de desenho e de entrada de efeito.
    pub fn criar_bitmap_alvo(&self, w: u32, h: u32) -> Result<ID2D1Bitmap1, Error> {
        // SAFETY: cria um bitmap vazio com as propriedades válidas acima.
        unsafe {
            self.d2d_ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: w.max(1),
                    height: h.max(1),
                },
                None,
                0,
                &propriedades_bitmap(D2D1_BITMAP_OPTIONS_TARGET),
            )
        }
    }

    /// Desenha num bitmap em memória, limpo antes.
    pub fn desenhar_em_bitmap(
        &self,
        alvo: &ID2D1Bitmap1,
        f: impl FnOnce(&ID2D1DeviceContext) -> Result<(), Error>,
    ) -> Result<(), Error> {
        // SAFETY: `alvo` foi criado com `TARGET`; o `BeginDraw` é fechado logo abaixo.
        unsafe {
            self.d2d_ctx.SetTarget(alvo);
            self.d2d_ctx.BeginDraw();
        }
        self.preparar_contexto();
        let desenho = f(&self.d2d_ctx);
        // SAFETY: fecha o `BeginDraw` aberto acima.
        let fim = unsafe {
            let fim = self.d2d_ctx.EndDraw(None, None);
            self.d2d_ctx.SetTarget(None);
            fim
        };
        desenho.and(fim)
    }

    /// Copia um buffer BGRA pré-multiplicado (`w × h`) diretamente para uma superfície.
    pub fn enviar_bgra(
        &self,
        camada: &CamadaSuperficie,
        w: u32,
        h: u32,
        bgra: &[u8],
    ) -> Result<(), Error> {
        if w == 0 || h == 0 || bgra.len() < (w as usize * h as usize * 4) {
            return Ok(());
        }
        // SAFETY: cria bitmap D2D em memória a partir do slice válido `bgra`.
        let bmp = unsafe {
            self.d2d_ctx.CreateBitmap(
                D2D_SIZE_U {
                    width: w,
                    height: h,
                },
                Some(bgra.as_ptr() as *const c_void),
                w * 4,
                &propriedades_bitmap(D2D1_BITMAP_OPTIONS_NONE),
            )
        }?;
        self.desenhar(camada, |dc| {
            // SAFETY: copia o bitmap na origem dentro do `BeginDraw` ativo.
            unsafe {
                dc.DrawBitmap(
                    &bmp,
                    Some(&D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w as f32,
                        bottom: h as f32,
                    }),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
            Ok(())
        })
    }
}

/// Uma superfície do compositor com o pincel que a mostra.
pub struct CamadaSuperficie {
    pub surface: CompositionDrawingSurface,
    interop: ICompositionDrawingSurfaceInterop,
    pub brush: CompositionSurfaceBrush,
    pub largura: u32,
    pub altura: u32,
}

impl CamadaSuperficie {
    /// Com `esticar`, o pincel preenche o visual; sem, mostra os pixels a partir do canto.
    pub fn criar(
        compositor: &Compositor,
        gfx: &MotorGrafico,
        w: u32,
        h: u32,
        esticar: bool,
    ) -> Result<Self, Error> {
        let w = w.max(1);
        let h = h.max(1);
        let (surface, interop) = gfx.criar_superficie(w as f32, h as f32)?;
        let brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
        if esticar {
            brush.SetStretch(CompositionStretch::Fill)?;
        } else {
            fixar_no_canto(&brush)?;
        }
        brush.SetBitmapInterpolationMode(CompositionBitmapInterpolationMode::Linear)?;
        Ok(Self {
            surface,
            interop,
            brush,
            largura: w,
            altura: h,
        })
    }

    pub fn garantir_tamanho(&mut self, gfx: &MotorGrafico, w: u32, h: u32) -> Result<(), Error> {
        let w = w.max(1);
        let h = h.max(1);
        if self.largura == w && self.altura == h {
            return Ok(());
        }
        let (surface, interop) = gfx.criar_superficie(w as f32, h as f32)?;
        self.brush.SetSurface(&surface)?;
        self.surface = surface;
        self.interop = interop;
        self.largura = w;
        self.altura = h;
        Ok(())
    }
}

/// Pincel sem esticar, alinhado ao canto superior esquerdo do visual.
pub fn fixar_no_canto(brush: &CompositionSurfaceBrush) -> Result<(), Error> {
    brush.SetStretch(CompositionStretch::None)?;
    brush.SetHorizontalAlignmentRatio(0.0)?;
    brush.SetVerticalAlignmentRatio(0.0)?;
    brush.SetOffset(Vector2::default())
}
