//! Disposição pura (medidas, itens e áreas clicáveis) das vistas da cápsula.
//! Sem chamadas ao Windows: a medição de texto entra por `Medidor`.
//!
//! A cápsula é uma ilha preta colada no topo da tela. As medidas são em pixels lógicos a partir do
//! canto superior esquerdo dela.

use noclip_core::{
    capsula::{Area, Machine},
    config::py_strip,
    contrato::{Icon, Mode, Phase, Provedor, View},
};

pub use crate::texto::Medidor;
use crate::{
    icones::Traco,
    texto::{
        LIMITE_LIMPEZA, LIMITE_PARAGRAFOS, elipsizar_com, limpar_texto, paragrafos, quebrar_linhas,
        texto_trabalhando,
    },
};

/// Retângulo lógico relativo ao canto superior esquerdo da ilha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaixaLogica {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl CaixaLogica {
    pub fn contem(self, x: f32, y: f32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

pub type Cor = [u8; 4];

pub const FUNDO: Cor = [0, 0, 0, 255];
pub const INK: Cor = [0, 0, 0, 255];
pub const TEXT: Cor = [255, 255, 255, 255];
pub const TEXT2: Cor = [154, 154, 163, 255];
pub const DICA: Cor = [140, 140, 149, 255];
/// Listas do menu, sobre o preto.
pub const LISTA: Cor = [27, 27, 31, 255];
pub const LISTA_SOBRE: Cor = [40, 40, 46, 255];
pub const BOTAO: Cor = [30, 30, 34, 255];
pub const BOTAO_SOBRE: Cor = [52, 52, 59, 255];
pub const BOTAO_APERTADO: Cor = [22, 22, 25, 255];
/// Opção escolhida e chave desligada.
pub const MARCADO: Cor = [58, 58, 64, 255];
pub const DIVISORIA: Cor = [255, 255, 255, 18];
pub const TRACK: Cor = [255, 255, 255, 51];
pub const PRIMARY: Cor = [255, 255, 255, 255];
pub const PRIMARY_HOVER: Cor = [226, 226, 231, 255];
pub const PRIMARY_PRESS: Cor = [200, 200, 207, 255];
pub const ACCENT: Cor = [255, 31, 216, 255];
pub const AGENTE: Cor = [255, 154, 92, 255];
pub const ERRO: Cor = [255, 106, 85, 255];
pub const DANGER: Cor = [214, 52, 38, 255];
pub const DANGER_HOVER: Cor = [230, 72, 57, 255];
pub const DANGER_PRESS: Cor = [184, 40, 28, 255];
pub const SUCCESS: Cor = [61, 220, 132, 255];

pub const IDLE_W: f32 = 78.0;
pub const IDLE_H: f32 = 28.0;
/// Altura de uma linha só: trabalhando, pronto, erro.
pub const LINHA_H: f32 = 42.0;
pub const ENTRY_W: f32 = 500.0;
pub const ROW: f32 = 58.0;
pub const ENTRY_FONT_FAMILY: &str = "Segoe UI";
pub const ENTRY_FONT_PX: f32 = 16.0;
pub const ENTRY_LINE: f32 = 22.0;
pub const MAX_LINES: usize = 4;
const LISTEN_W: f32 = 330.0;
const LISTEN_H: f32 = 46.0;
const CARD_W: f32 = 384.0;
const ASK_W: f32 = 460.0;
/// Até onde uma linha só cresce antes de quebrar.
const LINHA_W: f32 = 460.0;
const TEXTO_W: f32 = 420.0;
const MENU_W: f32 = 316.0;
const MENU_H: f32 = 336.0;
const MENU_ROW: f32 = 40.0;
const ESCOLHER_W: f32 = 340.0;
const ESCOLHER_H: f32 = 252.0;
const ESCOLHER_ROW: f32 = 58.0;
/// Do meio da ilha parada até o satélite do agente.
const SATELITE_X: f32 = IDLE_W + 27.0;
pub const SATELITE_H: f32 = IDLE_H;
const SATELITE_MAX: f32 = 280.0;

pub const ENTRY_PLACEHOLDER: &str = "O que você quer fazer?";
pub const ENTRY_REPLY_PLACEHOLDER: &str = "Sua resposta…";
const LOGIN_PADRAO: &str = "Entrar com Google";
pub const BARRAS_OUVINDO: usize = 28;
/// As últimas barras, as da voz de agora, são magenta.
const BARRAS_ACESAS: usize = 6;

const MODES: [(Mode, &str); 3] = [
    (Mode::Fazer, "Fazer"),
    (Mode::Mostrar, "Mostrar"),
    (Mode::Manual, "Manual"),
];

const IAS: [(Provedor, &str); 3] = [
    (Provedor::Gemini, "Conta do Google. Entende voz."),
    (Provedor::Claude, "Conta paga da Anthropic"),
    (Provedor::Codex, "Conta do ChatGPT"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alinhamento {
    Esquerda,
    Centro,
    Direita,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Texto {
        x: f32,
        cy: f32,
        texto: String,
        px: f32,
        semibold: bool,
        cor: Cor,
        alinhamento: Alinhamento,
    },
    Icone {
        cx: f32,
        cy: f32,
        traco: Traco,
        tamanho: f32,
        cor: Cor,
    },
    Pilula {
        caixa: CaixaLogica,
        raio: f32,
        cor: Cor,
    },
    Disco {
        cx: f32,
        cy: f32,
        d: f32,
        cor: Cor,
    },
    Linha {
        x0: f32,
        x1: f32,
        y: f32,
        cor: Cor,
    },
}

/// O símbolo do Noclip. Fica numa camada à parte, que se mexe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Simbolo {
    pub cx: f32,
    pub cy: f32,
    pub tamanho: f32,
}

/// O anel que gira enquanto há trabalho.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Anel {
    pub cx: f32,
    pub cy: f32,
    pub d: f32,
    pub cor: Cor,
    pub gira: bool,
}

/// A frase do andamento: troca sozinha, sem a vista trocar.
#[derive(Debug, Clone, PartialEq)]
pub struct Andamento {
    pub x: f32,
    pub cy: f32,
    pub px: f32,
    pub texto: String,
    /// Uma luz passa pelas letras.
    pub brilha: bool,
}

/// O certo verde de `pronto`, desenhado aos poucos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Certo {
    pub cx: f32,
    pub cy: f32,
    pub tamanho: f32,
}

/// A segunda ilha, menor, com o que o agente de programação está fazendo.
#[derive(Debug, Clone, PartialEq)]
pub struct Satelite {
    /// Na mesma régua da ilha: depois da borda direita dela.
    pub x: f32,
    pub largura: f32,
    /// Itens e áreas com `x` a partir de `x`.
    pub itens: Vec<Item>,
    pub anel: Anel,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disposicao {
    pub largura: f32,
    pub altura: f32,
    pub itens: Vec<Item>,
    pub areas: Vec<(Area, CaixaLogica)>,
    /// O que fica depois daqui anda com a borda direita, e o resto com a esquerda.
    pub split: Option<f32>,
    pub simbolo: Option<Simbolo>,
    pub anel: Option<Anel>,
    pub andamento: Option<Andamento>,
    pub certo: Option<Certo>,
    pub satelite: Option<Satelite>,
}

/// Uma barra do medidor de voz na vista `ouvindo` (3 px de largura, no meio da altura).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarraOuvindo {
    pub x: f32,
    pub altura: f32,
    pub cor: Cor,
}

/// Texto `m:ss` e posição lógica do cronômetro na vista `ouvindo`.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoOuvindo {
    pub x: f32,
    pub cy: f32,
    pub px: f32,
    pub cor: Cor,
    pub texto: String,
}

fn round_py(v: f32) -> i32 {
    (v + 0.5).floor() as i32
}

/// Largura par: o meio da ilha cai num pixel inteiro.
fn par(v: f32) -> f32 {
    2.0 * (v / 2.0).ceil()
}

fn normalizar_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.5, 4.0)
    } else {
        1.0
    }
}

/// Altura da linha de escrever com `lines` linhas de texto.
pub fn altura_campo(lines: usize) -> f32 {
    ROW + ENTRY_LINE * (lines.clamp(1, MAX_LINES) - 1) as f32
}

fn ou<'a>(texto: &'a str, vazio: &'a str) -> &'a str {
    if py_strip(texto).is_empty() {
        vazio
    } else {
        texto
    }
}

pub(crate) fn titulo(m: &Machine) -> &str {
    let texto = m.view_text();
    let pergunta = m.question.as_str();
    match m.view {
        View::Confirmar => ou(pergunta, "Posso continuar?"),
        View::Assumir => ou(
            texto,
            ou(pergunta, "Sua vez. Clique em Continuar quando terminar."),
        ),
        View::Pergunta => ou(pergunta, ou(texto, "Pode me dar mais um detalhe?")),
        View::Erro => ou(texto, "Algo deu errado."),
        View::Pronto => ou(texto, "Pronto."),
        View::Escolher => "Qual IA você usa?",
        View::Dados => "Diagnóstico e dados",
        _ => texto,
    }
}

pub(crate) fn nome_ia(p: Provedor) -> &'static str {
    match p {
        Provedor::Claude => "Claude",
        Provedor::Codex => "Codex",
        Provedor::Gemini => "Gemini",
    }
}

/// O que aparece no fim de uma linha do menu.
enum Fim<'a> {
    Nada,
    Seta(&'a str),
    Chave(bool),
}

struct EstiloBotao {
    cor: Cor,
    bg: Option<Cor>,
    over: Cor,
    press: Cor,
    d: f32,
}

impl EstiloBotao {
    const ESCURO: Self = Self {
        cor: TEXT,
        bg: Some(BOTAO),
        over: BOTAO_SOBRE,
        press: BOTAO_APERTADO,
        d: 26.0,
    };
    const SOLTO: Self = Self {
        cor: TEXT2,
        bg: None,
        over: BOTAO,
        press: BOTAO_APERTADO,
        d: 34.0,
    };
    const BRANCO: Self = Self {
        cor: INK,
        bg: Some(PRIMARY),
        over: PRIMARY_HOVER,
        press: PRIMARY_PRESS,
        d: 34.0,
    };
}

struct Pincel<'a> {
    m: &'a Machine,
    scale: f32,
    medidor: &'a dyn Medidor,
    d: Disposicao,
}

impl<'a> Pincel<'a> {
    fn tamanho(&mut self, w: f32, h: f32) {
        self.d.largura = w;
        self.d.altura = h;
    }

    fn sobre(&self, area: Area) -> bool {
        self.m.hover == Some(area)
    }

    fn apertada(&self, area: Area) -> bool {
        self.m.press == Some(area)
    }

    fn medir(&self, texto: &str, px: f32, semibold: bool) -> f32 {
        self.medidor.largura(texto, px * self.scale, semibold) / self.scale
    }

    /// O texto limpo e, se não couber em `largura`, com reticências.
    fn cortar(&self, texto: &str, px: f32, semibold: bool, largura: f32) -> String {
        let limite = round_py(largura * self.scale) as f32;
        elipsizar_com(&limpar_texto(texto, LIMITE_LIMPEZA), limite, |s| {
            self.medidor.largura(s, px * self.scale, semibold)
        })
    }

    fn quebrar(
        &self,
        texto: &str,
        px: f32,
        semibold: bool,
        largura: f32,
        max: usize,
    ) -> Vec<String> {
        let limite = round_py(largura * self.scale) as f32;
        quebrar_linhas(texto, limite, max, |s| {
            self.medidor.largura(s, px * self.scale, semibold)
        })
    }

    fn area(&mut self, area: Area, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.d.areas.push((area, CaixaLogica { x0, y0, x1, y1 }));
    }

    fn pilula(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, raio: f32, cor: Cor) {
        self.d.itens.push(Item::Pilula {
            caixa: CaixaLogica { x0, y0, x1, y1 },
            raio,
            cor,
        });
    }

    fn icone(&mut self, cx: f32, cy: f32, traco: Traco, tamanho: f32, cor: Cor) {
        self.d.itens.push(Item::Icone {
            cx,
            cy,
            traco,
            tamanho,
            cor,
        });
    }

    fn linha(&mut self, x0: f32, x1: f32, y: f32, cor: Cor) {
        self.d.itens.push(Item::Linha { x0, x1, y, cor });
    }

    fn escrever(&mut self, x: f32, cy: f32, texto: &str, px: f32, semibold: bool, cor: Cor) {
        self.alinhado(x, cy, texto, px, semibold, cor, Alinhamento::Esquerda);
    }

    #[allow(clippy::too_many_arguments)]
    fn alinhado(
        &mut self,
        x: f32,
        cy: f32,
        texto: &str,
        px: f32,
        semibold: bool,
        cor: Cor,
        alinhamento: Alinhamento,
    ) {
        if !texto.is_empty() {
            self.d.itens.push(Item::Texto {
                x,
                cy,
                texto: texto.to_owned(),
                px,
                semibold,
                cor,
                alinhamento,
            });
        }
    }

    fn botao(&mut self, area: Area, cx: f32, cy: f32, traco: Traco, tamanho: f32, e: EstiloBotao) {
        let (sobre, apertado) = (self.sobre(area), self.apertada(area));
        let fundo = if apertado {
            Some(e.press)
        } else if sobre {
            Some(e.over)
        } else {
            e.bg
        };
        if let Some(cor) = fundo {
            let d = if apertado { e.d - 2.0 } else { e.d };
            self.d.itens.push(Item::Disco { cx, cy, d, cor });
        }
        let cor = if e.cor == TEXT2 && (sobre || apertado) {
            TEXT
        } else {
            e.cor
        };
        self.icone(cx, cy, traco, tamanho, cor);
        let r = e.d / 2.0;
        self.area(area, cx - r, cy - r, cx + r, cy + r);
    }

    /// Botão largo dos cartões, de `x0` a `x1`.
    fn botao_texto(&mut self, area: Area, x0: f32, x1: f32, y: f32, rotulo: &str, cores: [Cor; 4]) {
        let [normal, sobre, apertado, letra] = cores;
        let h = 38.0;
        let i = if self.apertada(area) { 1.0 } else { 0.0 };
        let cor = if self.apertada(area) {
            apertado
        } else if self.sobre(area) {
            sobre
        } else {
            normal
        };
        self.pilula(x0 + i, y + i, x1 - i, y + h - i, h / 2.0 - i, cor);
        let rotulo = self.cortar(rotulo, 14.0, true, x1 - x0 - 24.0);
        self.alinhado(
            (x0 + x1) / 2.0,
            y + h / 2.0,
            &rotulo,
            14.0,
            true,
            letra,
            Alinhamento::Centro,
        );
        self.area(area, x0, y, x1, y + h);
    }

    /// A linha de escrever. `top` é onde ela começa e `x` onde fica o texto.
    fn linha_do_campo(&mut self, top: f32, x: f32, mais: bool) {
        let altura = altura_campo(self.m.lines);
        let cy = top + altura - ROW / 2.0;
        let mut cx = self.d.largura - 29.0;
        self.botao(Area::Send, cx, cy, Traco::Enviar, 17.0, EstiloBotao::BRANCO);
        if self.m.audio {
            cx -= 40.0;
            self.botao(Area::Mic, cx, cy, Traco::Mic, 19.0, EstiloBotao::SOLTO);
        }
        if mais {
            cx -= 40.0;
            // Só aparece com o ponteiro em cima da ilha, mas o lugar dele fica guardado.
            if self.m.hover.is_some() {
                self.botao(Area::More, cx, cy, Traco::Mais, 18.0, EstiloBotao::SOLTO);
            } else {
                self.area(Area::More, cx - 17.0, cy - 17.0, cx + 17.0, cy + 17.0);
            }
        }
        let direita = cx - 17.0 - 8.0;
        let y = top + (ROW - ENTRY_LINE) / 2.0;
        self.area(Area::Entry, x, y, direita, y + altura - ROW + ENTRY_LINE);
        if !self.m.draft {
            let dica = if self.m.view == View::Pergunta {
                ENTRY_REPLY_PLACEHOLDER
            } else {
                ENTRY_PLACEHOLDER
            };
            let dica = self.cortar(dica, ENTRY_FONT_PX, false, direita - x - 5.0);
            // Um respiro para o cursor de texto.
            self.escrever(
                x + 5.0,
                y + ENTRY_LINE / 2.0,
                &dica,
                ENTRY_FONT_PX,
                false,
                DICA,
            );
        }
    }

    /// O fundo de uma lista e as divisórias entre as linhas dela.
    fn lista(&mut self, x: f32, y: f32, linhas: usize, alta: f32) {
        let x1 = self.d.largura - x;
        self.pilula(x, y, x1, y + 4.0 + alta * linhas as f32, 16.0, LISTA);
        for i in 1..linhas {
            self.linha(x + 14.0, x1 - 14.0, y + 2.0 + alta * i as f32, DIVISORIA);
        }
    }

    /// O fundo de uma linha com o ponteiro em cima, e a área dela.
    fn linha_viva(&mut self, area: Area, x: f32, y: f32, alta: f32) {
        let x1 = self.d.largura - x;
        if self.sobre(area) || self.apertada(area) {
            self.pilula(
                x + 4.0,
                y + 2.0,
                x1 - 4.0,
                y + alta - 2.0,
                12.0,
                LISTA_SOBRE,
            );
        }
        self.area(area, x, y, x1, y + alta);
    }

    fn linha_menu(&mut self, area: Area, y: f32, rotulo: &str, cor: Cor, fim: Fim<'_>) {
        self.linha_viva(area, 14.0, y, MENU_ROW);
        let cy = y + MENU_ROW / 2.0;
        self.escrever(28.0, cy, rotulo, 14.0, false, cor);
        let x1 = self.d.largura - 28.0;
        match fim {
            Fim::Nada => {}
            Fim::Seta(valor) => {
                self.icone(x1 - 6.0, cy, Traco::Seta, 15.0, TEXT2);
                let valor = self.cortar(valor, 13.0, false, 170.0);
                self.alinhado(
                    x1 - 17.0,
                    cy,
                    &valor,
                    13.0,
                    false,
                    TEXT2,
                    Alinhamento::Direita,
                );
            }
            Fim::Chave(ligada) => {
                let cor = if ligada { ACCENT } else { MARCADO };
                self.pilula(x1 - 36.0, cy - 11.0, x1, cy + 11.0, 11.0, cor);
                self.d.itens.push(Item::Disco {
                    cx: if ligada { x1 - 11.0 } else { x1 - 25.0 },
                    cy,
                    d: 18.0,
                    cor: TEXT,
                });
            }
        }
    }

    /// Título de uma página do menu. Na primeira abertura não há para onde voltar.
    fn cabecalho(&mut self, cy: f32, volta: bool) {
        let mut x = 20.0;
        if volta {
            self.botao(
                Area::Voltar,
                27.0,
                cy,
                Traco::Volta,
                16.0,
                EstiloBotao {
                    d: 28.0,
                    ..EstiloBotao::SOLTO
                },
            );
            x = 46.0;
        }
        self.escrever(x, cy, titulo(self.m), 16.5, true, TEXT);
    }
}

fn dispor_desconectado(p: &mut Pincel<'_>) {
    let rotulo = if p.m.primeira_vez {
        "Escolher a IA"
    } else {
        p.m.login.as_deref().unwrap_or(LOGIN_PADRAO)
    };
    let rotulo = p.cortar(rotulo, 14.0, true, 220.0);
    let w = par(42.0 + p.medir(&rotulo, 14.0, true) + 8.0 + 15.0 + 13.0);
    p.tamanho(w, LINHA_H);
    p.d.simbolo = Some(Simbolo {
        cx: 25.0,
        cy: 21.0,
        tamanho: 17.0,
    });
    p.escrever(42.0, 21.0, &rotulo, 14.0, true, TEXT);
    let cor = if p.sobre(Area::Login) { TEXT } else { TEXT2 };
    p.icone(w - 19.5, 21.0, Traco::Seta, 15.0, cor);
    p.d.split = Some(w - 30.0);
    p.area(Area::Login, 0.0, 0.0, w, LINHA_H);
}

fn dispor_parado(p: &mut Pincel<'_>) {
    let acordada = p.m.view == View::Parado && (p.m.hover.is_some() || p.m.press.is_some());
    let dica = p.cortar(&p.m.hint, 12.5, false, 150.0);
    let (cx, cy) = if acordada && !dica.is_empty() {
        let w = par(39.0 + p.medir(&dica, 12.5, false) + 17.0);
        p.tamanho(w, 34.0);
        p.escrever(39.0, 16.5, &dica, 12.5, false, TEXT2);
        (24.0, 16.5)
    } else {
        p.tamanho(IDLE_W, IDLE_H);
        (IDLE_W / 2.0 + 1.0, 13.0)
    };
    p.d.simbolo = Some(Simbolo {
        cx,
        cy,
        tamanho: 15.0,
    });
    p.d.split = Some(p.d.largura);
}

fn dispor_agente(p: &mut Pincel<'_>) {
    dispor_parado(p);
    p.d.split = None;
    let cy = 13.5;
    let limpo = limpar_texto(p.m.view_text(), LIMITE_LIMPEZA);
    let (nome, passo) = limpo.split_once(": ").unwrap_or(("", &limpo));
    let passo = {
        let mut letras = passo.chars();
        letras
            .next()
            .map(|c| c.to_lowercase().chain(letras).collect::<String>())
            .unwrap_or_default()
    };
    let nome_w = if nome.is_empty() {
        0.0
    } else {
        p.medir(nome, 12.5, true) + 4.0
    };
    let x = SATELITE_X;
    let passo = p.cortar(&passo, 12.5, false, SATELITE_MAX - 64.0 - nome_w);
    let largura = par(35.0 + nome_w + p.medir(&passo, 12.5, false) + 8.0 + 21.0);
    let texto = |x, texto: &str, semibold, cor| Item::Texto {
        x,
        cy,
        texto: texto.to_owned(),
        px: 12.5,
        semibold,
        cor,
        alinhamento: Alinhamento::Esquerda,
    };
    let mut itens = Vec::new();
    if !nome.is_empty() {
        itens.push(texto(x + 35.0, nome, true, TEXT));
    }
    if !passo.is_empty() {
        itens.push(texto(
            x + 35.0 + nome_w,
            &passo,
            false,
            [169, 169, 178, 255],
        ));
    }
    let parar = x + largura - 17.0;
    if p.sobre(Area::StopAgent) || p.apertada(Area::StopAgent) {
        itens.push(Item::Disco {
            cx: parar,
            cy,
            d: 20.0,
            cor: BOTAO_SOBRE,
        });
    }
    itens.push(Item::Icone {
        cx: parar,
        cy,
        traco: Traco::Parar,
        tamanho: 8.0,
        cor: TEXT,
    });
    p.area(Area::StopAgent, parar - 12.0, 0.0, x + largura, SATELITE_H);
    p.d.satelite = Some(Satelite {
        x,
        largura,
        itens,
        anel: Anel {
            cx: x + 20.0,
            cy,
            d: 14.0,
            cor: AGENTE,
            gira: true,
        },
    });
}

fn dispor_entrada(p: &mut Pincel<'_>) {
    p.tamanho(ENTRY_W, altura_campo(p.m.lines));
    p.linha_do_campo(0.0, 20.0, true);
}

fn dispor_menu(p: &mut Pincel<'_>) {
    p.tamanho(MENU_W, MENU_H);
    p.pilula(14.0, 14.0, MENU_W - 14.0, 52.0, 13.0, LISTA);
    let celula = (MENU_W - 34.0) / 3.0;
    for (i, (modo, rotulo)) in MODES.into_iter().enumerate() {
        let x = 17.0 + celula * i as f32;
        let area = Area::Mode(modo);
        let escolhido = p.m.mode == modo;
        if escolhido {
            p.pilula(x, 17.0, x + celula, 49.0, 10.0, MARCADO);
        }
        let cor = if escolhido || p.sobre(area) {
            TEXT
        } else {
            TEXT2
        };
        p.alinhado(
            x + celula / 2.0,
            33.0,
            rotulo,
            13.0,
            escolhido,
            cor,
            Alinhamento::Centro,
        );
        p.area(area, x, 14.0, x + celula, 52.0);
    }
    p.lista(14.0, 62.0, 4, MENU_ROW);
    let ia = if p.m.model.is_empty() {
        nome_ia(p.m.ia)
    } else {
        &p.m.model
    };
    let linhas = [
        (Area::Escolher, "IA", Fim::Seta(ia)),
        (
            Area::Startup,
            "Abrir com o Windows",
            Fim::Chave(p.m.startup),
        ),
        (Area::Capture, "Aparecer em prints", Fim::Chave(p.m.visible)),
        (Area::Motion, "Menos movimento", Fim::Chave(p.m.reduced)),
    ];
    for (i, (area, rotulo, fim)) in linhas.into_iter().enumerate() {
        p.linha_menu(area, 64.0 + MENU_ROW * i as f32, rotulo, TEXT, fim);
    }
    p.lista(14.0, 236.0, 2, MENU_ROW);
    p.linha_menu(
        Area::Dados,
        238.0,
        "Diagnóstico e dados",
        TEXT,
        Fim::Seta(""),
    );
    p.linha_menu(Area::Quit, 278.0, "Sair", TEXT, Fim::Nada);
}

fn dispor_dados(p: &mut Pincel<'_>) {
    let mut linhas = vec![(Area::Diag, "Abrir diagnóstico".to_owned(), TEXT)];
    if p.m.connected {
        linhas.push((
            Area::Disconnect,
            format!("Desconectar do {}", nome_ia(p.m.ia)),
            TEXT,
        ));
    }
    let apagar = if p.m.erase_armed {
        "Clique de novo para apagar tudo"
    } else {
        "Apagar meus dados"
    };
    linhas.push((Area::Erase, apagar.to_owned(), ERRO));
    p.tamanho(MENU_W, 52.0 + 4.0 + MENU_ROW * linhas.len() as f32 + 16.0);
    p.cabecalho(30.0, true);
    p.lista(14.0, 52.0, linhas.len(), MENU_ROW);
    for (i, (area, rotulo, cor)) in linhas.into_iter().enumerate() {
        let fim = if area == Area::Diag {
            Fim::Seta("")
        } else {
            Fim::Nada
        };
        p.linha_menu(area, 54.0 + MENU_ROW * i as f32, &rotulo, cor, fim);
    }
}

fn dispor_escolher(p: &mut Pincel<'_>) {
    p.tamanho(ESCOLHER_W, ESCOLHER_H);
    p.cabecalho(31.0, !p.m.primeira_vez);
    p.lista(18.0, 52.0, IAS.len(), ESCOLHER_ROW);
    for (i, (ia, detalhe)) in IAS.into_iter().enumerate() {
        let y = 54.0 + ESCOLHER_ROW * i as f32;
        p.linha_viva(Area::Ia(ia), 18.0, y, ESCOLHER_ROW);
        p.escrever(32.0, y + 20.0, nome_ia(ia), 14.5, true, TEXT);
        p.escrever(32.0, y + 39.0, detalhe, 12.5, false, TEXT2);
        let cx = ESCOLHER_W - 39.0;
        if !p.m.primeira_vez && ia == p.m.ia {
            p.icone(cx, y + 29.0, Traco::Ok, 16.0, SUCCESS);
        } else {
            p.icone(cx, y + 29.0, Traco::Seta, 15.0, TEXT2);
        }
    }
}

fn dispor_trabalhando(p: &mut Pincel<'_>) {
    let pausado = p.m.view_phase() == Phase::Pausado;
    let pausa = p.m.busy && (pausado || p.m.hover.is_some());
    let botoes = if pausa { 68.0 } else { 36.0 };
    let texto = texto_trabalhando(p.m.view_text(), p.m.view_phase());
    let texto = p.cortar(&texto, 14.0, false, TEXTO_W - 42.0 - 8.0 - botoes);
    let w = par(42.0 + p.medir(&texto, 14.0, false) + botoes + 8.0);
    p.tamanho(w, LINHA_H);
    p.d.anel = Some(Anel {
        cx: 23.5,
        cy: 21.0,
        d: 17.0,
        cor: ACCENT,
        gira: !pausado,
    });
    p.d.andamento = Some(Andamento {
        x: 42.0,
        cy: 21.0,
        px: 14.0,
        texto,
        brilha: !pausado,
    });
    p.botao(
        Area::Stop,
        w - 21.0,
        21.0,
        Traco::Parar,
        9.0,
        EstiloBotao::ESCURO,
    );
    if pausa {
        let traco = if pausado { Traco::Tocar } else { Traco::Pausar };
        p.botao(
            Area::Pause,
            w - 53.0,
            21.0,
            traco,
            15.0,
            EstiloBotao::ESCURO,
        );
    }
    p.d.split = Some(w - botoes);
}

fn dispor_ouvindo(p: &mut Pincel<'_>) {
    p.tamanho(LISTEN_W, LISTEN_H);
    p.botao(
        Area::Cancel,
        268.0,
        23.0,
        Traco::Fechar,
        15.0,
        EstiloBotao::ESCURO,
    );
    p.botao(
        Area::Send,
        306.0,
        23.0,
        Traco::Enviar,
        16.0,
        EstiloBotao {
            d: 30.0,
            ..EstiloBotao::BRANCO
        },
    );
}

fn dispor_cartao(p: &mut Pincel<'_>) {
    let largura = CARD_W - 36.0;
    let max = if p.m.view == View::Confirmar { 3 } else { 4 };
    let titulos = p.quebrar(titulo(p.m), 16.5, true, largura, max);
    let detalhes = p.quebrar(&p.m.detail, 13.0, false, largura, 4);
    let mut y = 20.0;
    let mut linhas = Vec::new();
    for t in titulos {
        linhas.push((y + 11.0, t, 16.5, true, TEXT));
        y += 22.0;
    }
    if !detalhes.is_empty() {
        y += 4.0;
    }
    for t in detalhes {
        linhas.push((y + 9.0, t, 13.0, false, TEXT2));
        y += 18.0;
    }
    y += 20.0;
    p.tamanho(CARD_W, y + 38.0 + 16.0);
    for (cy, texto, px, semibold, cor) in linhas {
        p.escrever(18.0, cy, &texto, px, semibold, cor);
    }
    let ok = if p.m.ok_label.is_empty() {
        "Continuar"
    } else {
        &p.m.ok_label
    };
    if p.m.view == View::Assumir {
        let cores = [PRIMARY, PRIMARY_HOVER, PRIMARY_PRESS, INK];
        p.botao_texto(Area::Continue, 18.0, CARD_W - 18.0, y, ok, cores);
        return;
    }
    let meio = CARD_W / 2.0;
    let cinza = [[34, 34, 39, 255], BOTAO_SOBRE, BOTAO_APERTADO, TEXT];
    p.botao_texto(Area::Cancel, 18.0, meio - 4.0, y, "Não", cinza);
    let cores = if p.m.view_icon() == Some(Icon::Lixeira) {
        [DANGER, DANGER_HOVER, DANGER_PRESS, TEXT]
    } else {
        [PRIMARY, PRIMARY_HOVER, PRIMARY_PRESS, INK]
    };
    p.botao_texto(Area::Confirm, meio + 4.0, CARD_W - 18.0, y, ok, cores);
}

fn dispor_pergunta(p: &mut Pincel<'_>) {
    let linhas = p.quebrar(titulo(p.m), 15.0, true, ASK_W - 20.0 - 50.0, 4);
    let y = 18.0 + 22.0 * linhas.len() as f32 + 6.0;
    p.tamanho(ASK_W, y + altura_campo(p.m.lines));
    for (i, linha) in linhas.iter().enumerate() {
        p.escrever(20.0, 29.0 + 22.0 * i as f32, linha, 15.0, true, TEXT);
    }
    p.botao(
        Area::Close,
        ASK_W - 29.0,
        29.0,
        Traco::Fechar,
        15.0,
        EstiloBotao::ESCURO,
    );
    p.linha(20.0, ASK_W - 20.0, y, DIVISORIA);
    p.linha_do_campo(y, 20.0, false);
}

fn dispor_resultado(p: &mut Pincel<'_>) {
    const LINK: &str = "Tentar de novo";
    let erro = p.m.view == View::Erro;
    let x = if erro { 44.0 } else { 43.0 };
    let link = (erro && p.m.retry).then(|| p.medir(LINK, 13.0, false));
    let fechar = p.m.hover.is_some();
    let texto = titulo(p.m);
    let limpo = limpar_texto(texto, LIMITE_LIMPEZA);
    let largura = p.medir(&limpo, 14.0, false);
    let depois = link.map_or(0.0, |l| 22.0 + l);
    let uma_linha =
        paragrafos(texto, LIMITE_PARAGRAFOS).len() <= 1 && x + largura + depois + 44.0 <= LINHA_W;
    let onde = if uma_linha {
        let w = par(x + largura + depois + if fechar { 44.0 } else { 16.0 });
        p.tamanho(w, LINHA_H);
        p.escrever(x, 21.0, &limpo, 14.0, false, TEXT);
        (x + largura + 22.0, 21.0)
    } else {
        let linhas = p.quebrar(texto, 14.0, false, TEXTO_W - x - 44.0, 4);
        let base = 22.0 + 20.0 * linhas.len() as f32;
        p.tamanho(TEXTO_W, base + if link.is_some() { 26.0 } else { 0.0 });
        for (i, linha) in linhas.iter().enumerate() {
            p.escrever(x, 21.0 + 20.0 * i as f32, linha, 14.0, false, TEXT);
        }
        (x, base + 3.0)
    };
    if erro {
        p.icone(25.0, 21.0, Traco::Alerta, 18.0, ERRO);
    } else {
        p.d.certo = Some(Certo {
            cx: 24.5,
            cy: 21.0,
            tamanho: 17.0,
        });
    }
    let w = p.d.largura;
    if let Some(l) = link {
        let (lx, cy) = onde;
        let sobre = p.sobre(Area::Retry) || p.apertada(Area::Retry);
        p.escrever(lx, cy, LINK, 13.0, false, TEXT);
        let risco = if sobre { TEXT } else { [255, 255, 255, 90] };
        p.linha(lx, lx + l, cy + 9.0, risco);
        let x1 = (lx + l + 8.0).min(w - 14.0);
        p.area(Area::Retry, lx - 8.0, cy - 14.0, x1, cy + 14.0);
    }
    if fechar {
        p.botao(
            Area::Close,
            w - 21.0,
            21.0,
            Traco::Fechar,
            15.0,
            EstiloBotao::ESCURO,
        );
    } else {
        // Quem usa leitor de tela fecha sem passar o ponteiro.
        p.area(Area::Close, w - 14.0, 0.0, w, LINHA_H);
    }
    p.d.split = Some(w - if fechar { 40.0 } else { 14.0 });
}

/// Calcula a disposição natural (tamanho, itens e áreas) da vista atual de `m`.
pub fn dispor(m: &Machine, scale: f32, medidor: &dyn Medidor) -> Disposicao {
    let mut p = Pincel {
        m,
        scale: normalizar_scale(scale),
        medidor,
        d: Disposicao {
            largura: 0.0,
            altura: 0.0,
            itens: Vec::new(),
            areas: Vec::new(),
            split: None,
            simbolo: None,
            anel: None,
            andamento: None,
            certo: None,
            satelite: None,
        },
    };
    match m.view {
        View::Desconectado => dispor_desconectado(&mut p),
        View::Parado => dispor_parado(&mut p),
        View::Agente => dispor_agente(&mut p),
        View::Entrada => dispor_entrada(&mut p),
        View::Menu => dispor_menu(&mut p),
        View::Dados => dispor_dados(&mut p),
        View::Escolher => dispor_escolher(&mut p),
        View::Trabalhando => dispor_trabalhando(&mut p),
        View::Ouvindo => dispor_ouvindo(&mut p),
        View::Confirmar | View::Assumir => dispor_cartao(&mut p),
        View::Pergunta => dispor_pergunta(&mut p),
        View::Pronto | View::Erro => dispor_resultado(&mut p),
    }
    p.d
}

/// O bastante para achar uma caixa enquanto a ilha muda de largura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regua {
    pub largura: f32,
    pub split: Option<f32>,
    /// Onde o satélite começa.
    pub satelite: Option<f32>,
}

impl Regua {
    pub fn no_satelite(self, c: CaixaLogica) -> bool {
        self.satelite.is_some_and(|x| c.x0 >= x)
    }

    /// Onde a caixa está com a ilha na largura `atual`, a partir da borda esquerda dela.
    ///
    /// O que vem depois do `split` anda com a borda direita. Sem `split`, tudo fica no meio, e o
    /// satélite também: o meio da ilha não se mexe.
    pub fn caixa(self, atual: f32, area: Area, c: CaixaLogica) -> CaixaLogica {
        let delta = atual - self.largura;
        let (esquerda, direita) = match self.split {
            _ if self.no_satelite(c) => (delta / 2.0, delta / 2.0),
            _ if area == Area::Bar => (0.0, delta),
            None => (delta / 2.0, delta / 2.0),
            Some(split) if c.x0 >= split => (delta, delta),
            Some(_) if area == Area::Login => (0.0, delta),
            Some(_) => (0.0, 0.0),
        };
        CaixaLogica {
            x0: c.x0 + esquerda,
            x1: c.x1 + direita,
            ..c
        }
    }
}

impl Disposicao {
    pub fn regua(&self) -> Regua {
        Regua {
            largura: self.largura,
            split: self.split,
            satelite: self.satelite.as_ref().map(|s| s.x),
        }
    }
}

/// O que há em `(x, y)`, a partir do canto da ilha, que está com o tamanho dado. Dentro da ilha ou
/// do satélite, o que sobra é `Area::Bar`.
pub fn area_em(
    d: &Disposicao,
    largura_atual: f32,
    altura_atual: f32,
    x: f32,
    y: f32,
) -> Option<Area> {
    let na_ilha = largura_atual > 0.0
        && (0.0..largura_atual).contains(&x)
        && (0.0..altura_atual).contains(&y);
    let no_satelite = d.satelite.as_ref().is_some_and(|s| {
        let x0 = s.x + (largura_atual - d.largura) / 2.0;
        !na_ilha && (x0..x0 + s.largura).contains(&x) && (0.0..SATELITE_H).contains(&y)
    });
    if !na_ilha && !no_satelite {
        return None;
    }
    let regua = d.regua();
    let achada = d.areas.iter().find(|&&(area, c)| {
        regua.no_satelite(c) == no_satelite && regua.caixa(largura_atual, area, c).contem(x, y)
    });
    Some(achada.map_or(Area::Bar, |&(area, _)| area))
}

/// As 28 barras da onda de voz na vista `ouvindo`, da mais antiga para a de agora.
pub fn barras_ouvindo(m: &Machine) -> [BarraOuvindo; BARRAS_OUVINDO] {
    let faltam = BARRAS_OUVINDO.saturating_sub(m.levels.len());
    let sobram = m.levels.len().saturating_sub(BARRAS_OUVINDO);
    std::array::from_fn(|i| {
        let nivel = i
            .checked_sub(faltam)
            .and_then(|i| m.levels.get(i + sobram))
            .copied()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        BarraOuvindo {
            x: 18.0 + 7.0 * i as f32,
            altura: 3.0 + 19.0 * nivel.powf(0.8),
            cor: if i + BARRAS_ACESAS >= BARRAS_OUVINDO {
                ACCENT
            } else {
                TEXT
            },
        }
    })
}

/// Cronômetro `m:ss` e posição lógica na vista `ouvindo`.
pub fn tempo_ouvindo(m: &Machine) -> TempoOuvindo {
    let total = if m.elapsed.is_finite() && m.elapsed > 0.0 {
        m.elapsed as u64
    } else {
        0
    };
    TempoOuvindo {
        x: 219.0,
        cy: 23.0,
        px: 12.5,
        cor: [255, 255, 255, 178],
        texto: format!("{}:{:02}", total / 60, total % 60),
    }
}
