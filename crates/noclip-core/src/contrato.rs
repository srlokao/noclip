//! Tipos que as partes do Noclip trocam entre si. Só o orquestrador altera este arquivo.
//!
//! Os nomes em texto são os do Python: aparecem no JSON da IA, na configuração e nas provas.

use crate::agente::{Agente, AvisoAgente};
use crate::cancelamento::Cancelamento;
use crate::voz::Wav;
use std::time::Duration;

/// Enum em que cada variante tem o nome usado em texto pelo Python.
macro_rules! com_nome {
    ($(#[$meta:meta])* $tipo:ident { $($(#[$vmeta:meta])* $variante:ident = $nome:literal,)+ }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $tipo { $($(#[$vmeta])* $variante,)+ }

        impl $tipo {
            pub const TODOS: &[Self] = &[$(Self::$variante,)+];

            pub const fn nome(self) -> &'static str {
                match self { $(Self::$variante => $nome,)+ }
            }

            pub fn de_nome(nome: &str) -> Option<Self> {
                match nome { $($nome => Some(Self::$variante),)+ _ => None }
            }
        }
    };
}

com_nome! {
    #[derive(Default)]
    Mode {
        #[default]
        Fazer = "fazer",
        Mostrar = "mostrar",
        Manual = "manual",
    }
}

com_nome! {
    /// Efeito que a IA declara ou que as regras descobrem. Só serve para aumentar o cuidado.
    #[derive(Default)]
    Effect {
        #[default]
        None = "none",
        Send = "send",
        Delete = "delete",
        Pay = "pay",
        Install = "install",
        Permission = "permission",
    }
}

com_nome! {
    Expect {
        None = "none",
        Changed = "changed",
        Focused = "focused",
        FieldFocused = "field_focused",
        SearchFieldFocused = "search_field_focused",
        TextEntered = "text_entered",
        QueryMatches = "query_matches",
        ResultsVisible = "results_visible",
        Navigated = "navigated",
        DialogOpened = "dialog_opened",
        ElementVisible = "element_visible",
    }
}

com_nome! {
    /// O `target` de um passo dentro de um plano com vários.
    Target {
        ActiveElement = "active_element",
        VerifiedField = "verified_field",
        VerifiedSearchField = "verified_search_field",
        SameRegion = "same_region",
    }
}

com_nome! {
    #[derive(Default)]
    Axis {
        #[default]
        Vertical = "vertical",
        Horizontal = "horizontal",
    }
}

com_nome! {
    Level {
        Allow = "allow",
        /// Pergunta antes de fazer.
        Confirm = "confirm",
        /// Só a pessoa pode fazer: senha, código.
        User = "user",
        Block = "block",
    }
}

com_nome! {
    Phase {
        Pensando = "pensando",
        Agindo = "agindo",
        Esperando = "esperando",
        Pausado = "pausado",
    }
}

com_nome! {
    /// O que a cápsula mostra. Os nomes são os de `ilha.VIEWS`.
    View {
        Desconectado = "desconectado",
        Parado = "parado",
        Entrada = "entrada",
        Menu = "menu",
        Trabalhando = "trabalhando",
        Ouvindo = "ouvindo",
        Confirmar = "confirmar",
        Assumir = "assumir",
        Pronto = "pronto",
        Pergunta = "pergunta",
        Erro = "erro",
        /// Parado, com um agente de programação trabalhando em segundo plano.
        Agente = "agente",
        /// Qual IA usar: na primeira abertura e pelo menu.
        Escolher = "escolher",
        /// A segunda página do menu: diagnóstico, desconectar e apagar.
        Dados = "dados",
    }
}

com_nome! {
    /// Os nomes são os de `agent_provider` em `config.json`.
    Provedor {
        Claude = "claude",
        Codex = "codex",
        Gemini = "gemini",
    }
}

com_nome! {
    /// Como uma tarefa terminou. `Limit` e `Error` viram o cartão de erro.
    DoneKind {
        Done = "done",
        Ask = "ask",
        Limit = "limit",
        Error = "error",
    }
}

com_nome! {
    /// Os ícones de `icones.py`.
    Icon {
        Mic = "mic",
        Enviar = "enviar",
        Parar = "parar",
        Pausar = "pausar",
        Tocar = "tocar",
        Mais = "mais",
        Fechar = "fechar",
        Ok = "ok",
        Globo = "globo",
        Buscar = "buscar",
        Teclado = "teclado",
        Mouse = "mouse",
        Janela = "janela",
        Abrir = "abrir",
        Pasta = "pasta",
        Olho = "olho",
        Alerta = "alerta",
        Info = "info",
        Sair = "sair",
        Cadeado = "cadeado",
        Lixeira = "lixeira",
        Email = "email",
        Link = "link",
        Baixo = "baixo",
        Baixar = "baixar",
        Carrinho = "carrinho",
        Atualizar = "atualizar",
        App = "app",
        Rolar = "rolar",
        Relogio = "relogio",
        Raio = "raio",
        Mao = "mao",
        Config = "config",
        Usuario = "usuario",
        Abas = "abas",
        Zoom = "zoom",
        Lapis = "lapis",
        Movimento = "movimento",
        Power = "power",
        Ponteiro = "ponteiro",
    }
}

/// Ponto da imagem enviada à IA, de 0 a 1000 em cada eixo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Point {
    pub x: u16,
    pub y: u16,
}

/// Região da imagem enviada à IA, de 0 a 1000. O começo é sempre menor que o fim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x1: u16,
    pub y1: u16,
    pub x2: u16,
    pub y2: u16,
}

/// Retângulo em pixels da tela. Pode ser negativo com dois monitores. `right` e `bottom` ficam fora.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Point(Point),
    /// O `element_id`, sempre 1 ou mais.
    Element(u32),
}

/// O que fazer. Quem lê a resposta da IA já conferiu os limites, então aqui não há ação inválida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    Click(Place),
    DoubleClick(Place),
    RightClick(Place),
    Hover(Place),
    Drag {
        from: Point,
        to: Point,
    },
    /// `amount` vai de -5 a 5 e nunca é 0. Negativo desce ou vai para a esquerda.
    Scroll {
        at: Point,
        amount: i8,
        axis: Axis,
    },
    /// Um dos nomes de `KEYS`.
    Key(String),
    /// Uma das combinações de `HOTKEYS`.
    Hotkey(String),
    Type {
        text: String,
        submit: bool,
        clear: bool,
    },
    Zoom(Area),
    HighlightPlace(Place),
    HighlightArea(Area),
    Done,
    Ask,
    FocusWindow(u32),
    SwitchTab(u32),
    OpenApp(String),
    OpenUrl(String),
    /// Milissegundos.
    Wait(u32),
    /// Entrega um trabalho a um agente de programação, que segue em segundo plano.
    Agent {
        /// `None` usa o preferido.
        quem: Option<Agente>,
        /// Nome ou caminho.
        folder: String,
        text: String,
        /// Segue a última conversa do agente nessa pasta.
        resume: bool,
    },
    StopAgent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub what: Do,
    pub reason: String,
    pub effect: Effect,
    pub expect: Option<Expect>,
    pub target: Option<Target>,
}

impl Action {
    pub fn new(what: Do, reason: impl Into<String>) -> Self {
        Self {
            what,
            reason: reason.into(),
            effect: Effect::None,
            expect: None,
            target: None,
        }
    }
}

/// Resposta da IA para um quadro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    One(Action),
    Steps { steps: Vec<Action>, reason: String },
}

/// Veredito das regras de segurança sobre um passo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub level: Level,
    pub question: String,
    pub detail: String,
    pub ok_label: String,
    pub icon: Icon,
    pub effect: Effect,
}

impl Decision {
    pub fn new(level: Level) -> Self {
        Self {
            level,
            question: String::new(),
            detail: String::new(),
            ok_label: "Continuar".to_owned(),
            icon: Icon::Alerta,
            effect: Effect::None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: u32,
    pub hwnd: isize,
    pub pid: u32,
    pub title: String,
    /// Nome do executável, como `chrome.exe`.
    pub app: String,
    pub minimized: bool,
    pub active: bool,
    pub rect: Option<Rect>,
    /// Aberta com mais permissão que o Noclip (administrador): o Windows ignora nossos cliques nela.
    pub elevated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    pub id: u32,
    pub window_id: u32,
    pub title: String,
    pub active: bool,
}

/// Falha com código estável (`NOCLIP-E01` em diante) para o diagnóstico e frase para a pessoa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagError {
    pub code: &'static str,
    pub stage: &'static str,
    pub message: String,
}

impl DiagError {
    pub fn new(code: &'static str, stage: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            stage,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for DiagError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}/{}] {}", self.code, self.stage, self.message)
    }
}

impl std::error::Error for DiagError {}

/// Foto de uma região da tela: 4 bytes por pixel (azul, verde, vermelho e um sem uso), de cima para
/// baixo, sem folga entre as linhas. `bgrx.len()` é sempre `width * height * 4`.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub bgrx: Vec<u8>,
}

/// Só o tamanho: o conteúdo da tela nunca pode parar num diagnóstico.
impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

/// O que um controle aceita, já com o estado dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    Invoke,
    /// `None` é o meio-termo de uma caixa de três estados.
    Toggle(Option<bool>),
    Select(bool),
    Expand(bool),
    Value {
        readonly: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UIElement {
    pub element_id: u32,
    pub role: String,
    pub name: String,
    pub rect: Rect,
    /// Em relação ao canto da região capturada.
    pub rel_rect: Rect,
    pub clickable: Option<(i32, i32)>,
    pub patterns: Vec<Pattern>,
    pub password: bool,
    pub runtime_id: Vec<i32>,
}

impl UIElement {
    pub fn readonly(&self) -> bool {
        self.patterns.contains(&Pattern::Value { readonly: true })
    }
}

/// O controle com o foco do teclado. Nunca traz o texto digitado; em campo de senha, nem o nome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusInfo {
    /// `false` quando não deu para perguntar ao Windows.
    pub available: bool,
    /// O foco está na janela perguntada, ou em outra do mesmo programa.
    pub focused: bool,
    pub is_password: bool,
    pub is_editable: bool,
    pub is_enabled: bool,
    pub role: String,
    pub name: String,
    pub hwnd: isize,
    pub runtime_id: Vec<i32>,
}

impl Default for FocusInfo {
    fn default() -> Self {
        Self {
            available: false,
            focused: false,
            is_password: false,
            is_editable: false,
            is_enabled: true,
            role: String::new(),
            name: String::new(),
            hwnd: 0,
            runtime_id: Vec::new(),
        }
    }
}

/// O controle sob um ponto da tela, conferido antes do clique.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointInfo {
    pub available: bool,
    pub is_password: bool,
    pub is_enabled: bool,
    pub role: String,
    pub name: String,
}

impl Default for PointInfo {
    fn default() -> Self {
        Self {
            available: false,
            is_password: false,
            is_enabled: true,
            role: String::new(),
            name: String::new(),
        }
    }
}

/// Imagem já comprimida que vai para a IA.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// `image/jpeg` ou `image/png`.
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Só o tamanho: é uma foto da tela da pessoa.
impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.mime, self.bytes.len())
    }
}

/// Um pedido à IA: um quadro da tela, uma resposta.
#[derive(Clone, Copy)]
pub struct Turn<'a> {
    /// O texto de `prompt::build_fazer`, sem as instruções fixas.
    pub prompt: &'a str,
    pub image: Option<&'a Picture>,
    pub audio: Option<&'a Wav>,
}

/// Por que a IA não respondeu. O texto é para a pessoa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    /// Esta resposta não serve, mas vale perguntar de novo.
    Retry(String),
    /// Login, cota ou programa encerrado: a tarefa termina aqui.
    Gone(String),
    /// Igual a `Gone`, mas basta a pessoa entrar na conta dela.
    Login(String),
    Cancelled,
}

/// Uma IA conectada. É de uma thread só, a do motor; quem está fora só usa o `Cancelamento`.
///
/// As instruções fixas (`prompt::SYSTEM_FAZER`) são problema de cada IA. Ler o JSON da resposta é
/// do motor.
pub trait Model: Send {
    /// Nome para a pessoa, como `Claude Sonnet 5.6  ·  low`.
    fn label(&self) -> &str;

    fn accepts_audio(&self) -> bool;

    /// `false` quando o programa da IA encerrou sozinho.
    fn alive(&self) -> bool;

    /// Deixa a próxima conversa pronta em segundo plano. Volta na hora.
    fn warm(&mut self);

    /// Chamado no começo de cada tarefa. Segue na conversa atual ou abre outra, se ela já está
    /// longa demais ou caiu.
    fn begin_task(&mut self, cancel: &Cancelamento) -> Result<(), ModelError>;

    /// Quantas respostas a conversa atual já deu. Zero logo depois de abrir.
    fn turns(&self) -> u32;

    /// Pergunta e espera a resposta inteira. Cancelado, volta na hora com `Cancelled` e a próxima
    /// tarefa abre outra conversa.
    fn ask(&mut self, turn: Turn<'_>, cancel: &Cancelamento) -> Result<String, ModelError>;

    /// Consumo da última resposta, com os nomes que a própria IA usa. Vazio se ela não disse.
    fn last_usage(&self) -> &[(&'static str, u64)];
}

/// Uma resposta que ainda vem. Chamar não prende: `None` é "ainda não". Soltar cancela o pedido.
pub type Pending<T> = Box<dyn FnMut() -> Option<T>>;

/// Escolha entre opções fechadas. Sem `Debug`: tem o pedido e a tela da pessoa.
pub struct Question<'a> {
    pub task: &'a str,
    /// Nome interno e descrição de cada opção.
    pub choices: &'a [(String, String)],
    pub instructions: &'a str,
    pub picture: Option<&'a Picture>,
    pub timeout: Duration,
}

/// O modelo pequeno e rápido que só escolhe entre opções. Na dúvida ele não responde, e o pedido
/// segue para a IA. Uma pergunta por vez.
pub trait Decider {
    /// Tem chave, está livre e não falhou há pouco.
    fn available(&self) -> bool;
    /// Um comando de navegação. `None` se não deu para perguntar; a resposta `None` é "não sei".
    fn submit(&mut self, task: &str) -> Option<Pending<Option<Action>>>;
    /// O nome interno da opção escolhida.
    fn choose(&mut self, question: Question<'_>) -> Option<Pending<Option<String>>>;
}

/// Conferência feita pelas mãos antes de cada evento de entrada. Um erro para o gesto na hora.
pub type Check<'a> = &'a mut dyn FnMut() -> Result<(), DiagError>;

/// O que o motor enxerga do computador, e o que abre ou muda de lugar sem mouse nem teclado.
///
/// É da thread do motor. Separado de [`Hands`] porque a conferência de um clique olha a tela no
/// meio do gesto. Com os controles desligados na configuração, tudo que é de controle vem vazio.
pub trait Screen {
    /// O monitor da janela, ou o principal.
    fn monitor_rect(&mut self, hwnd: Option<isize>) -> Result<Rect, DiagError>;
    /// Onde a janela aparece na tela, sem a sombra.
    fn frame_rect(&mut self, hwnd: isize) -> Option<Rect>;
    /// A janela dona de um diálogo.
    fn owner(&mut self, hwnd: isize) -> Option<isize>;
    /// Menus e listas abertos por essa janela.
    fn popups(&mut self, hwnd: isize) -> Vec<isize>;
    /// O ponto cai sobre a cápsula ou outra janela do próprio Noclip.
    fn over_own_ui(&mut self, x: i32, y: i32) -> bool;

    /// Fotografa a região. Nada desenhado pelo Noclip aparece.
    fn grab(&mut self, region: Rect) -> Result<Frame, DiagError>;
    /// Marca de tempo para `changed_since`. Tire antes de fotografar.
    fn mark(&mut self) -> u64;
    /// A região mudou desde a marca? `None` é "não sei": fotografe e compare.
    fn changed_since(&mut self, mark: u64, region: Rect) -> Option<bool>;
    /// A foto reduzida e comprimida para a IA. `elements` ganham um número desenhado; vazio não
    /// desenha nada. `region` é de onde a foto saiu.
    fn picture(
        &mut self,
        frame: &Frame,
        elements: &[UIElement],
        region: Rect,
    ) -> Result<Picture, DiagError>;
    /// Como `picture`, em JPEG de no máximo 896 por 640, para o [`Decider`].
    fn small_picture(
        &mut self,
        frame: &Frame,
        elements: &[UIElement],
        region: Rect,
    ) -> Result<Picture, DiagError>;
    /// Só o pedaço da foto, com o retângulo que ele ocupa nela, em pixels.
    fn zoom(&mut self, frame: &Frame, area: Area) -> Result<(Picture, Rect), DiagError>;

    fn foreground(&mut self) -> Option<WindowInfo>;
    fn windows(&mut self) -> Vec<WindowInfo>;
    fn window(&mut self, id: u32) -> Option<WindowInfo>;
    fn window_at(&mut self, x: i32, y: i32) -> Option<WindowInfo>;
    /// `true` só com a confirmação do Windows.
    fn focus(&mut self, hwnd: isize) -> bool;
    /// `refresh` ignora a lista guardada.
    fn tabs(&mut self, refresh: bool) -> Vec<TabInfo>;
    fn select_tab(&mut self, id: u32) -> bool;
    fn tab_point(&mut self, id: u32) -> Option<(i32, i32)>;

    /// Nomes dos aplicativos instalados. Espera no máximo `timeout` pela primeira lista.
    fn app_names(&mut self, timeout: Duration) -> Vec<String>;
    /// O nome de verdade do aplicativo pedido.
    fn find_app(&mut self, name: &str) -> Option<String>;
    /// O nome do que abriu.
    fn open_app(&mut self, name: &str) -> Option<String>;
    fn open_url(&mut self, url: &str) -> bool;

    fn elements(&mut self, hwnd: isize, region: Rect, popups: &[isize]) -> Vec<UIElement>;
    /// O controle da última leitura, conferido agora. `None` se sumiu.
    fn verify(&mut self, element_id: u32, hwnd: isize, region: Rect) -> Option<UIElement>;
    fn at_point(&mut self, x: i32, y: i32) -> PointInfo;
    fn focused(&mut self, hwnd: Option<isize>) -> FocusInfo;
    /// A última leitura de controles passou por um campo de senha.
    fn password_seen(&mut self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Double,
    Right,
    /// Só leva o ponteiro.
    Hover,
}

/// Mouse, teclado, a vigia de quem está usando o PC e os desenhos que apontam a tela.
///
/// Todo gesto atravessa a cápsula sozinho. A vigia avisa o `Controle` direto da thread dela.
pub trait Hands {
    /// `before` roda uma vez, com o ponteiro já no lugar.
    fn click(
        &mut self,
        at: (i32, i32),
        kind: Click,
        glide_ms: u32,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError>;
    fn drag(
        &mut self,
        from: (i32, i32),
        to: (i32, i32),
        glide_ms: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError>;
    fn scroll(
        &mut self,
        at: (i32, i32),
        amount: i32,
        axis: Axis,
        glide_ms: u32,
        check: Check<'_>,
    ) -> Result<(), DiagError>;
    fn type_text(
        &mut self,
        text: &str,
        clear: bool,
        submit: bool,
        check: Check<'_>,
    ) -> Result<(), DiagError>;
    fn press_key(&mut self, key: &str, check: Check<'_>) -> Result<(), DiagError>;
    fn press_hotkey(&mut self, keys: &str, check: Check<'_>) -> Result<(), DiagError>;

    /// Liga ou desliga a vigia de Esc e de "você assumiu". Dura a tarefa e já começa armada.
    fn watch(&mut self, on: bool);
    /// Enquanto a pessoa responde um cartão, mexer no mouse não conta como assumir. Esc continua.
    /// Ligar de novo esquece o que ela mexeu e parte de onde o ponteiro está.
    fn arm(&mut self, on: bool);
    /// Há quanto tempo a pessoa não mexe em nada. `None` se ainda não mexeu.
    fn idle_for(&mut self) -> Option<Duration>;

    /// Modo Mostrar: contorna a área lida, destaca `target` e aponta `at`.
    fn point_out(&mut self, scope: Rect, target: Option<Rect>, at: Option<(i32, i32)>, text: &str);
    fn hide_cursor(&mut self);
    /// Tira todos os desenhos.
    fn clear(&mut self);
}

/// O relógio do motor. Nos testes ele é falso e anda sozinho.
pub trait Clock {
    fn now(&self) -> Duration;
    /// `false` se cancelou antes do prazo.
    fn sleep(&self, time: Duration, cancel: &Cancelamento) -> bool;
}

/// Do motor para a interface. `task` é o número dado em `Command::Run`: aviso de tarefa que já
/// acabou é ignorado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Activity {
        task: u64,
        text: String,
        icon: Option<Icon>,
        phase: Phase,
    },
    /// Espera um `Command::Answer` com o mesmo `id`.
    Confirm {
        task: u64,
        id: u64,
        decision: Decision,
    },
    /// A pessoa faz esta parte. Também espera um `Command::Answer`.
    Handoff { task: u64, id: u64, text: String },
    /// O motor não precisa mais da resposta: o cartão some.
    Dismiss { id: u64 },
    Done {
        task: u64,
        kind: DoneKind,
        text: String,
    },
    /// `attempt` é o número dado em `Command::Connect`: resposta de tentativa antiga é ignorada.
    Connection { attempt: u64, state: Connection },
    /// O agente de programação andou, terminou ou parou. Não pertence a tarefa nenhuma.
    Agente(AvisoAgente),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    /// O programa da IA encerrou. Chega antes do `Event::Done` da tarefa que ele derrubou.
    Disconnected,
    /// Andamento da conexão ou do download.
    Progress {
        text: String,
    },
    /// O programa da IA não está neste PC. Se dá para baixar, a interface pergunta antes;
    /// se não dá, `text` explica o que fazer.
    Missing {
        text: String,
        can_download: bool,
    },
    Connected {
        model: String,
        /// O modelo aceita áudio.
        audio: bool,
    },
    Failed {
        text: String,
    },
    /// O programa da IA não está neste PC e quem instala é a pessoa.
    PrecisaInstalar,
    /// O programa está aqui, mas sem conta aberta ou com o login vencido.
    PrecisaEntrar,
}

/// Da interface para o motor. Sem `Clone`: a gravação existe num lugar só e se apaga ao ser solta.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Connect {
        attempt: u64,
        /// A pessoa já aceitou baixar o programa da IA.
        download: bool,
    },
    Disconnect,
    Run {
        task: u64,
        text: String,
        mode: Mode,
        audio: Option<Wav>,
    },
    /// Correção no meio da tarefa.
    Steer {
        text: String,
        audio: Option<Wav>,
    },
    /// Pausar e retomar não geram `Event::Activity`: quem pediu já mostra isso na tela.
    Pause,
    Resume,
    /// Encerra a tarefa em andamento. O motor solta sozinho a pergunta que estiver esperando.
    Cancel,
    Answer {
        id: u64,
        ok: bool,
    },
    Quit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_e_de_nome_se_desfazem() {
        for &icone in Icon::TODOS {
            assert_eq!(Icon::de_nome(icone.nome()), Some(icone));
        }
        for &efeito in Effect::TODOS {
            assert_eq!(Effect::de_nome(efeito.nome()), Some(efeito));
        }
        assert_eq!(Mode::de_nome("Fazer"), None);
        assert_eq!(Mode::default().nome(), "fazer");
    }
}
