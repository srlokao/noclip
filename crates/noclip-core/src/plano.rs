use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::agente::Agente;
use crate::contrato::{
    Action, Area, Axis, Do, Effect, Expect, Icon, Mode, Place, Plan, Point, Target,
};
use crate::politica::{check_bracketed_host, check_netloc};
use crate::unicode_tabela;

const PLAN_TEXT: usize = 240;
const FAZER_TEXT: usize = 2000;
const MAX_PLAN_CHARS: usize = 16384;
const MAX_JSON_DEPTH: usize = 2996;
const MAX_INT_DIGITS: usize = 4300;
const NOT_JSON: &str = "O agente não retornou uma proposta JSON válida. Nenhuma ação foi enviada.";
const NOT_ACTION_JSON: &str = "O modelo não enviou uma ação JSON. Tente outro modelo com visão.";
const INVALID_ACTION: &str = "Ação inválida. Nada foi executado.";
const INVALID_URL: &str = "Endereço inválido: use um link http ou https sem senha.";

/// Teclas aceitas em `Do::Key` com o código virtual do Windows.
pub const KEYS: &[(&str, u16)] = &[
    ("tab", 9),
    ("enter", 13),
    ("left", 37),
    ("up", 38),
    ("right", 39),
    ("down", 40),
    ("home", 36),
    ("end", 35),
    ("pageup", 33),
    ("pagedown", 34),
    ("backspace", 8),
    ("escape", 27),
    ("delete", 46),
    ("space", 32),
    ("f1", 112),
    ("f2", 113),
    ("f3", 114),
    ("f4", 115),
    ("f5", 116),
    ("f6", 117),
    ("f7", 118),
    ("f8", 119),
    ("f9", 120),
    ("f10", 121),
    ("f11", 122),
    ("f12", 123),
];

/// Combinações aceitas em `Do::Hotkey`.
pub const HOTKEYS: &[&str] = &[
    "ctrl+a",
    "ctrl+c",
    "ctrl+v",
    "ctrl+x",
    "ctrl+z",
    "ctrl+y",
    "ctrl+s",
    "ctrl+l",
    "ctrl+f",
    "ctrl+w",
    "ctrl+t",
    "ctrl+n",
    "ctrl+r",
    "ctrl+shift+t",
    "ctrl+tab",
    "ctrl+shift+tab",
    "ctrl+enter",
    "ctrl+home",
    "ctrl+end",
    "shift+tab",
    "alt+left",
    "alt+right",
    "alt+tab",
    "ctrl+1",
    "ctrl+2",
    "ctrl+3",
    "ctrl+4",
    "ctrl+5",
    "ctrl+6",
    "ctrl+7",
    "ctrl+8",
    "ctrl+9",
];

/// Ações aceitas no modo Fazer.
pub const FAZER_ACTIONS: &[&str] = &[
    "click",
    "double_click",
    "right_click",
    "hover",
    "drag",
    "scroll",
    "key",
    "hotkey",
    "type",
    "zoom",
    "highlight",
    "done",
    "ask",
    "focus_window",
    "switch_tab",
    "open_app",
    "open_url",
    "wait",
    "agent",
    "agent_stop",
];

/// Chaves próprias de cada ação (exceto cliques e `highlight`, cuja forma depende dos campos).
pub const ACTION_KEYS: &[(&str, &[&str])] = &[
    ("drag", &["x", "y", "to_x", "to_y"]),
    ("scroll", &["x", "y", "amount", "axis"]),
    ("key", &["key"]),
    ("hotkey", &["keys"]),
    ("type", &["text", "submit", "clear"]),
    ("zoom", &["x1", "y1", "x2", "y2"]),
    ("done", &[]),
    ("ask", &[]),
    ("focus_window", &["window_id"]),
    ("switch_tab", &["tab_id"]),
    ("open_app", &["name"]),
    ("open_url", &["url"]),
    ("wait", &["ms"]),
    ("agent", &["agent", "folder", "text", "resume"]),
    ("agent_stop", &[]),
];

const POINT_ACTIONS: &[&str] = &["click", "double_click", "right_click", "hover"];
const ALL_SINGLE_ACTIONS: &[&str] = &[
    "click",
    "double_click",
    "right_click",
    "hover",
    "drag",
    "scroll",
    "key",
    "hotkey",
    "type",
    "zoom",
    "highlight",
    "done",
    "ask",
];
const BATCH_FORBIDDEN: &[&str] = &["zoom", "highlight", "steps"];
/// `done` e `ask` só valem no último passo de um lote.
const BATCH_FORBIDDEN_ANTES: &[&str] = &["zoom", "highlight", "steps", "done", "ask"];
const MOSTRAR_ALLOWED: &[&str] = &["highlight", "zoom", "done", "ask"];
const TRAINING_ALLOWED: &[&str] = &["click", "ask", "done"];
const EFFECT_CARRIERS: &[&str] = &[
    "click",
    "double_click",
    "right_click",
    "drag",
    "type",
    "key",
    "hotkey",
    "open_url",
    "open_app",
];

/// Opções de validação para `parse_plan`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanOptions {
    pub training: bool,
    pub allow_batch: bool,
    pub max_batch: usize,
    pub mode: Mode,
}

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            training: false,
            allow_batch: false,
            max_batch: 3,
            mode: Mode::Manual,
        }
    }
}

/// Converte um ponto relativo (0..=1000) em pixels de uma imagem `(largura, altura)`.
pub fn point(p: Point, size: (i32, i32)) -> (i32, i32) {
    let x = (f64::from(p.x) * (f64::from(size.0) - 1.0) / 1000.0).round_ties_even() as i32;
    let y = (f64::from(p.y) * (f64::from(size.1) - 1.0) / 1000.0).round_ties_even() as i32;
    (x, y)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum JsonStr {
    Utf8(String),
    /// String com ao menos um substituto solto (`0xD800..=0xDFFF`), aceito pelo `json.loads` do Python.
    CodePoints(Vec<u32>),
}

impl JsonStr {
    fn as_utf8(&self) -> Option<&str> {
        match self {
            Self::Utf8(s) => Some(s.as_str()),
            Self::CodePoints(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
enum JsonValue {
    Null,
    Bool(bool),
    Int(i64),
    BigInt,
    Float,
    Str(JsonStr),
    Array(Vec<JsonValue>),
    Object(HashMap<JsonStr, JsonValue>),
}

enum JsonError {
    Syntax,
    DuplicateKey,
    IntLimit(usize),
}

enum Frame {
    Array(Vec<JsonValue>),
    Object {
        pairs: Vec<(JsonStr, JsonValue)>,
        pending_key: Option<JsonStr>,
    },
}

struct JsonParser<'a> {
    texto: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            texto: input,
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_root(mut self) -> Result<JsonValue, JsonError> {
        let mut stack: Vec<Frame> = Vec::new();

        'parse_val: loop {
            self.skip_ws();
            let b = self.peek().ok_or(JsonError::Syntax)?;
            let mut val = match b {
                b'{' => {
                    if stack.len() + 1 >= MAX_JSON_DEPTH {
                        return Err(JsonError::Syntax);
                    }
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(b'}') {
                        self.pos += 1;
                        JsonValue::Object(HashMap::new())
                    } else {
                        let key = self.parse_string()?;
                        self.skip_ws();
                        if self.peek() != Some(b':') {
                            return Err(JsonError::Syntax);
                        }
                        self.pos += 1;
                        stack.push(Frame::Object {
                            pairs: Vec::new(),
                            pending_key: Some(key),
                        });
                        continue 'parse_val;
                    }
                }
                b'[' => {
                    if stack.len() + 1 >= MAX_JSON_DEPTH {
                        return Err(JsonError::Syntax);
                    }
                    self.pos += 1;
                    self.skip_ws();
                    if self.peek() == Some(b']') {
                        self.pos += 1;
                        JsonValue::Array(Vec::new())
                    } else {
                        stack.push(Frame::Array(Vec::new()));
                        continue 'parse_val;
                    }
                }
                b'"' => JsonValue::Str(self.parse_string()?),
                b't' => self.parse_literal(b"true", JsonValue::Bool(true))?,
                b'f' => self.parse_literal(b"false", JsonValue::Bool(false))?,
                b'n' => self.parse_literal(b"null", JsonValue::Null)?,
                b'N' => self.parse_literal(b"NaN", JsonValue::Float)?,
                b'I' => self.parse_literal(b"Infinity", JsonValue::Float)?,
                b'-' => {
                    if self.bytes[self.pos..].starts_with(b"-Infinity") {
                        self.pos += 9;
                        JsonValue::Float
                    } else {
                        self.parse_number()?
                    }
                }
                b'0'..=b'9' => self.parse_number()?,
                _ => return Err(JsonError::Syntax),
            };

            loop {
                match stack.pop() {
                    None => {
                        self.skip_ws();
                        if self.pos != self.bytes.len() {
                            return Err(JsonError::Syntax);
                        }
                        return Ok(val);
                    }
                    Some(Frame::Array(mut items)) => {
                        items.push(val);
                        self.skip_ws();
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                stack.push(Frame::Array(items));
                                continue 'parse_val;
                            }
                            Some(b']') => {
                                self.pos += 1;
                                val = JsonValue::Array(items);
                            }
                            _ => return Err(JsonError::Syntax),
                        }
                    }
                    Some(Frame::Object {
                        mut pairs,
                        pending_key,
                    }) => {
                        let key = pending_key.ok_or(JsonError::Syntax)?;
                        pairs.push((key, val));
                        self.skip_ws();
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                self.skip_ws();
                                let next_key = self.parse_string()?;
                                self.skip_ws();
                                if self.peek() != Some(b':') {
                                    return Err(JsonError::Syntax);
                                }
                                self.pos += 1;
                                stack.push(Frame::Object {
                                    pairs,
                                    pending_key: Some(next_key),
                                });
                                continue 'parse_val;
                            }
                            Some(b'}') => {
                                self.pos += 1;
                                let mut map = HashMap::with_capacity(pairs.len());
                                for (k, v) in pairs {
                                    if map.insert(k, v).is_some() {
                                        return Err(JsonError::DuplicateKey);
                                    }
                                }
                                val = JsonValue::Object(map);
                            }
                            _ => return Err(JsonError::Syntax),
                        }
                    }
                }
            }
        }
    }

    fn parse_literal(&mut self, lit: &[u8], val: JsonValue) -> Result<JsonValue, JsonError> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(val)
        } else {
            Err(JsonError::Syntax)
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let int_start = self.pos;
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonError::Syntax),
        }
        let int_digits = self.pos - int_start;
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::Syntax);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::Syntax);
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if is_float {
            return Ok(JsonValue::Float);
        }
        if int_digits > MAX_INT_DIGITS {
            return Err(JsonError::IntLimit(int_digits));
        }
        match self.texto[start..self.pos].parse::<i64>() {
            Ok(n) => Ok(JsonValue::Int(n)),
            Err(_) => Ok(JsonValue::BigInt),
        }
    }

    fn parse_hex4(&mut self) -> Result<u16, JsonError> {
        if self.pos + 4 > self.bytes.len() {
            return Err(JsonError::Syntax);
        }
        let mut val: u16 = 0;
        for &b in &self.bytes[self.pos..self.pos + 4] {
            let d = match b {
                b'0'..=b'9' => u16::from(b - b'0'),
                b'a'..=b'f' => u16::from(b - b'a' + 10),
                b'A'..=b'F' => u16::from(b - b'A' + 10),
                _ => return Err(JsonError::Syntax),
            };
            val = (val << 4) | d;
        }
        self.pos += 4;
        Ok(val)
    }

    fn parse_string(&mut self) -> Result<JsonStr, JsonError> {
        if self.peek() != Some(b'"') {
            return Err(JsonError::Syntax);
        }
        self.pos += 1;

        let mut utf8 = String::new();
        let mut code_points: Option<Vec<u32>> = None;

        let push_cp = |utf8: &mut String, cps: &mut Option<Vec<u32>>, cp: u32| {
            if let Some(vec) = cps.as_mut() {
                vec.push(cp);
            } else if let Some(ch) = char::from_u32(cp) {
                utf8.push(ch);
            } else {
                let mut vec: Vec<u32> = utf8.chars().map(u32::from).collect();
                vec.push(cp);
                *cps = Some(vec);
            }
        };

        loop {
            let b = self.peek().ok_or(JsonError::Syntax)?;
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(match code_points {
                        Some(vec) => JsonStr::CodePoints(vec),
                        None => JsonStr::Utf8(utf8),
                    });
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek().ok_or(JsonError::Syntax)?;
                    self.pos += 1;
                    match esc {
                        b'"' => push_cp(&mut utf8, &mut code_points, u32::from(b'"')),
                        b'\\' => push_cp(&mut utf8, &mut code_points, u32::from(b'\\')),
                        b'/' => push_cp(&mut utf8, &mut code_points, u32::from(b'/')),
                        b'b' => push_cp(&mut utf8, &mut code_points, 0x08),
                        b'f' => push_cp(&mut utf8, &mut code_points, 0x0C),
                        b'n' => push_cp(&mut utf8, &mut code_points, u32::from(b'\n')),
                        b'r' => push_cp(&mut utf8, &mut code_points, u32::from(b'\r')),
                        b't' => push_cp(&mut utf8, &mut code_points, u32::from(b'\t')),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code)
                                && self.bytes[self.pos..].starts_with(b"\\u")
                            {
                                let saved = self.pos;
                                self.pos += 2;
                                let low = self.parse_hex4()?;
                                if (0xDC00..=0xDFFF).contains(&low) {
                                    let combined = 0x10000
                                        + ((u32::from(code) - 0xD800) << 10)
                                        + (u32::from(low) - 0xDC00);
                                    push_cp(&mut utf8, &mut code_points, combined);
                                } else {
                                    self.pos = saved;
                                    push_cp(&mut utf8, &mut code_points, u32::from(code));
                                }
                            } else {
                                push_cp(&mut utf8, &mut code_points, u32::from(code));
                            }
                        }
                        _ => return Err(JsonError::Syntax),
                    }
                }
                0x00..=0x1F => return Err(JsonError::Syntax),
                _ => {
                    let ch = self.texto[self.pos..]
                        .chars()
                        .next()
                        .ok_or(JsonError::Syntax)?;
                    self.pos += ch.len_utf8();
                    push_cp(&mut utf8, &mut code_points, u32::from(ch));
                }
            }
        }
    }
}

fn parse_json(s: &str, syntax_msg: &str) -> Result<JsonValue, String> {
    JsonParser::new(s).parse_root().map_err(|e| match e {
        JsonError::Syntax => syntax_msg.to_owned(),
        JsonError::DuplicateKey => "Chave repetida na proposta.".to_owned(),
        JsonError::IntLimit(n) => format!(
            "Exceeds the limit ({MAX_INT_DIGITS} digits) for integer string conversion: value has {n} digits; use sys.set_int_max_str_digits() to increase the limit"
        ),
    })
}

fn strip_py(s: &str) -> &str {
    s.trim_matches(unicode_tabela::is_space)
}

fn strip_fence(raw: &str) -> &str {
    let s = strip_py(raw);
    let Some(after_open) = s.strip_prefix("```") else {
        return s;
    };
    let Some(body) = after_open.strip_suffix("```") else {
        return s;
    };
    // Equivalente a `re.fullmatch(r"```(?:json)?\s*(.*?)\s*```", s, re.I | re.S)`
    let rest = match strip_json_tag_ci(body) {
        Some(r) => r,
        None => body,
    };
    strip_py(rest)
}

fn strip_json_tag_ci(s: &str) -> Option<&str> {
    let mut chars = s.chars();
    let c0 = chars.next()?;
    let c1 = chars.next()?;
    let c2 = chars.next()?;
    let c3 = chars.next()?;
    let ok = matches!(c0, 'j' | 'J')
        && matches!(c1, 's' | 'S' | '\u{017f}')
        && matches!(c2, 'o' | 'O')
        && matches!(c3, 'n' | 'N');
    if ok { Some(chars.as_str()) } else { None }
}

fn json_span(s: &str) -> &str {
    match (s.find('{'), s.rfind('}')) {
        (Some(start), Some(end)) if start < end => &s[start..=end],
        _ => s,
    }
}

fn check(ok: bool, msg: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(msg.to_owned()) }
}

fn valid_text_str(s: &str, max_len: usize, newline: bool) -> bool {
    let len = s.chars().count();
    if len == 0 || len > max_len {
        return false;
    }
    !s.chars()
        .any(|c| unicode_tabela::is_unsafe_category(c) && !(newline && c == '\n'))
}

fn clean_reason(val: Option<&JsonValue>) -> Result<String, String> {
    let Some(v) = val else {
        return Ok(String::new());
    };
    let JsonValue::Str(js) = v else {
        return Err(INVALID_ACTION.to_owned());
    };

    let mut out = String::new();
    let mut in_word = false;
    let mut need_space = false;
    let mut count = 0usize;

    let mut feed = |ch: Option<char>| -> bool {
        if count >= 900 {
            return false;
        }
        let is_sep = match ch {
            None => true, // substituto solto (Cs) vira espaço
            Some(c) => unicode_tabela::is_unsafe_category(c) || unicode_tabela::is_space(c),
        };
        if is_sep {
            if in_word {
                need_space = true;
                in_word = false;
            }
        } else if let Some(c) = ch {
            if need_space {
                out.push(' ');
                count += 1;
                need_space = false;
                if count >= 900 {
                    return false;
                }
            }
            out.push(c);
            count += 1;
            in_word = true;
        }
        count < 900
    };

    match js {
        JsonStr::Utf8(s) => {
            for c in s.chars() {
                if !feed(Some(c)) {
                    break;
                }
            }
        }
        JsonStr::CodePoints(cps) => {
            for &cp in cps {
                if !feed(char::from_u32(cp)) {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn valid_port(port: &str) -> bool {
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let trimmed = port.trim_start_matches('0');
    if trimmed.is_empty() {
        return true; // porta 0 é aceita por urllib.parse
    }
    if trimmed.len() > 5 {
        return false;
    }
    trimmed.parse::<u16>().is_ok()
}

fn valid_url(url: &str) -> bool {
    if !valid_text_str(url, 500, false)
        || url.contains('\\')
        || url.chars().any(unicode_tabela::is_space)
    {
        return false;
    }
    let Some((scheme_raw, rest)) = url.split_once(':') else {
        return false;
    };
    if scheme_raw.is_empty()
        || !scheme_raw.as_bytes()[0].is_ascii_alphabetic()
        || !scheme_raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return false;
    }
    if !scheme_raw.eq_ignore_ascii_case("http") && !scheme_raw.eq_ignore_ascii_case("https") {
        return false;
    }
    let Some(after_slashes) = rest.strip_prefix("//") else {
        return false;
    };
    let delim = after_slashes
        .find(['/', '?', '#'])
        .unwrap_or(after_slashes.len());
    let netloc = &after_slashes[..delim];
    if netloc.is_empty() || netloc.contains('@') {
        return false;
    }

    let has_open = netloc.contains('[');
    let has_close = netloc.contains(']');
    if has_open != has_close {
        return false;
    }

    let (hostname, port) = if has_open {
        let Some((before, bracketed)) = netloc.split_once('[') else {
            return false;
        };
        if !before.is_empty() {
            return false;
        }
        let Some((host, after)) = bracketed.split_once(']') else {
            return false;
        };
        if !after.is_empty() && !after.starts_with(':') {
            return false;
        }
        if check_bracketed_host(host).is_err() {
            return false;
        }
        let p = after.strip_prefix(':').filter(|s| !s.is_empty());
        (host, p)
    } else {
        match netloc.split_once(':') {
            Some((h, p)) => (h, if p.is_empty() { None } else { Some(p) }),
            None => (netloc, None),
        }
    };

    if hostname.is_empty() {
        return false;
    }
    if let Some(p) = port
        && !valid_port(p)
    {
        return false;
    }

    check_netloc(netloc).is_ok()
}

fn valid_coord(val: Option<&JsonValue>) -> Option<u16> {
    match val {
        Some(JsonValue::Int(n)) if (0..=1000).contains(n) => u16::try_from(*n).ok(),
        _ => None,
    }
}

fn valid_element_id(val: Option<&JsonValue>) -> Option<u32> {
    match val {
        Some(JsonValue::Int(n)) if *n >= 1 => u32::try_from(*n).ok(),
        _ => None,
    }
}

fn schema_keys(kind: &str, obj: &HashMap<JsonStr, JsonValue>) -> &'static [&'static str] {
    if POINT_ACTIONS.contains(&kind) || kind == "highlight" {
        if obj.contains_key(&JsonStr::Utf8("element_id".to_owned())) {
            return &["element_id"];
        }
        if kind == "highlight" && obj.contains_key(&JsonStr::Utf8("x1".to_owned())) {
            return &["x1", "y1", "x2", "y2"];
        }
        return &["x", "y"];
    }
    ACTION_KEYS
        .iter()
        .find(|&&(k, _)| k == kind)
        .map_or(&[], |&(_, keys)| keys)
}

fn get_field<'a>(obj: &'a HashMap<JsonStr, JsonValue>, name: &str) -> Option<&'a JsonValue> {
    obj.get(&JsonStr::Utf8(name.to_owned()))
}

fn get_utf8<'a>(obj: &'a HashMap<JsonStr, JsonValue>, name: &str) -> Option<&'a str> {
    match get_field(obj, name) {
        Some(JsonValue::Str(s)) => s.as_utf8(),
        _ => None,
    }
}

struct SingleOpts<'a> {
    require_reason: bool,
    allow_step_meta: bool,
    max_text: usize,
    forbid_actions: &'a [&'a str],
    fazer: bool,
}

fn validate_single_action(
    raw_val: &JsonValue,
    inherited_reason: Option<&str>,
    opts: SingleOpts<'_>,
) -> Result<Action, String> {
    let JsonValue::Object(raw_obj) = raw_val else {
        return Err(INVALID_ACTION.to_owned());
    };
    let actions = if opts.fazer {
        FAZER_ACTIONS
    } else {
        ALL_SINGLE_ACTIONS
    };
    let Some(kind) = get_utf8(raw_obj, "action") else {
        return Err(INVALID_ACTION.to_owned());
    };
    check(actions.contains(&kind), INVALID_ACTION)?;
    check(!opts.forbid_actions.contains(&kind), INVALID_ACTION)?;

    // No modo fazer, filtra só chaves conhecidas e normaliza campos de apresentação.
    let mut keys: HashSet<&str> = HashSet::new();
    let mut owned_reason: Option<String> = None;
    let mut owned_text: Option<String> = None;
    let mut owned_url: Option<String> = None;
    let mut owned_name: Option<String> = None;
    let mut effect = Effect::None;

    if opts.fazer {
        let mut known: HashSet<&str> = schema_keys(kind, raw_obj).iter().copied().collect();
        known.insert("action");
        known.insert("reason");
        known.insert("effect");
        if opts.allow_step_meta {
            known.insert("expect");
            known.insert("target");
        }
        for k in raw_obj.keys() {
            if let Some(ks) = k.as_utf8()
                && known.contains(ks)
            {
                keys.insert(ks);
            }
        }
        let reason_str = match get_field(raw_obj, "reason") {
            Some(v) => clean_reason(Some(v))?,
            None => inherited_reason.unwrap_or_default().to_owned(),
        };
        owned_reason = Some(reason_str);
        keys.insert("reason");

        if keys.contains("text")
            && let Some(t) = get_utf8(raw_obj, "text")
        {
            owned_text = Some(t.replace("\r\n", "\n"));
        }
        if keys.contains("url")
            && let Some(u) = get_utf8(raw_obj, "url")
        {
            owned_url = Some(strip_py(u).to_owned());
        }
        if keys.contains("name")
            && let Some(n) = get_utf8(raw_obj, "name")
        {
            owned_name = Some(strip_py(n).to_owned());
        }
        if keys.contains("effect") {
            let eff = get_utf8(raw_obj, "effect").and_then(Effect::de_nome);
            effect = eff.ok_or_else(|| INVALID_ACTION.to_owned())?;
        }
    } else {
        for k in raw_obj.keys() {
            let Some(ks) = k.as_utf8() else {
                // Chave com substituto solto nunca pertence ao schema.
                return Err(INVALID_ACTION.to_owned());
            };
            keys.insert(ks);
        }
    }

    let mut base_keys: HashSet<&str> = HashSet::new();
    base_keys.insert("action");
    if opts.fazer {
        base_keys.insert("reason");
        base_keys.insert("effect");
    } else if opts.require_reason {
        check(keys.contains("reason"), INVALID_ACTION)?;
        base_keys.insert("reason");
    } else if keys.contains("reason") {
        base_keys.insert("reason");
    }

    let mut expect = None;
    let mut target = None;
    if opts.allow_step_meta {
        if keys.contains("expect") {
            let exp = get_utf8(raw_obj, "expect").and_then(Expect::de_nome);
            expect = Some(exp.ok_or_else(|| INVALID_ACTION.to_owned())?);
            base_keys.insert("expect");
        }
        if keys.contains("target") {
            let tgt = get_utf8(raw_obj, "target").and_then(Target::de_nome);
            target = Some(tgt.ok_or_else(|| INVALID_ACTION.to_owned())?);
            base_keys.insert("target");
        }
    }

    let extra: HashSet<&str> = keys.difference(&base_keys).copied().collect();

    let reason = if let Some(r) = owned_reason {
        r
    } else if keys.contains("reason") {
        let Some(r) = get_utf8(raw_obj, "reason") else {
            return Err(INVALID_ACTION.to_owned());
        };
        check(valid_text_str(r, 900, false), INVALID_ACTION)?;
        r.to_owned()
    } else {
        String::new()
    };

    let has_only = |expected: &[&str]| {
        extra.len() == expected.len() && expected.iter().all(|k| extra.contains(k))
    };

    let read_place = || -> Result<Place, String> {
        if has_only(&["x", "y"]) {
            let x =
                valid_coord(get_field(raw_obj, "x")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let y =
                valid_coord(get_field(raw_obj, "y")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            Ok(Place::Point(Point { x, y }))
        } else if has_only(&["element_id"]) {
            let id = valid_element_id(get_field(raw_obj, "element_id"))
                .ok_or_else(|| INVALID_ACTION.to_owned())?;
            Ok(Place::Element(id))
        } else {
            Err(INVALID_ACTION.to_owned())
        }
    };

    let read_area = || -> Result<Area, String> {
        let x1 = valid_coord(get_field(raw_obj, "x1")).ok_or_else(|| INVALID_ACTION.to_owned())?;
        let y1 = valid_coord(get_field(raw_obj, "y1")).ok_or_else(|| INVALID_ACTION.to_owned())?;
        let x2 = valid_coord(get_field(raw_obj, "x2")).ok_or_else(|| INVALID_ACTION.to_owned())?;
        let y2 = valid_coord(get_field(raw_obj, "y2")).ok_or_else(|| INVALID_ACTION.to_owned())?;
        check(x1 < x2 && y1 < y2, INVALID_ACTION)?;
        Ok(Area { x1, y1, x2, y2 })
    };

    let what = match kind {
        "click" => Do::Click(read_place()?),
        "double_click" => Do::DoubleClick(read_place()?),
        "right_click" => Do::RightClick(read_place()?),
        "hover" => Do::Hover(read_place()?),
        "drag" => {
            check(has_only(&["x", "y", "to_x", "to_y"]), INVALID_ACTION)?;
            let x =
                valid_coord(get_field(raw_obj, "x")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let y =
                valid_coord(get_field(raw_obj, "y")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let to_x =
                valid_coord(get_field(raw_obj, "to_x")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let to_y =
                valid_coord(get_field(raw_obj, "to_y")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            Do::Drag {
                from: Point { x, y },
                to: Point { x: to_x, y: to_y },
            }
        }
        "scroll" => {
            check(
                has_only(&["x", "y", "amount"]) || has_only(&["x", "y", "amount", "axis"]),
                INVALID_ACTION,
            )?;
            let x =
                valid_coord(get_field(raw_obj, "x")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let y =
                valid_coord(get_field(raw_obj, "y")).ok_or_else(|| INVALID_ACTION.to_owned())?;
            let amount = match get_field(raw_obj, "amount") {
                Some(JsonValue::Int(n)) if (1..=5).contains(&n.unsigned_abs()) => {
                    i8::try_from(*n).map_err(|_| INVALID_ACTION.to_owned())?
                }
                _ => return Err(INVALID_ACTION.to_owned()),
            };
            let axis = if extra.contains("axis") {
                get_utf8(raw_obj, "axis")
                    .and_then(Axis::de_nome)
                    .ok_or_else(|| INVALID_ACTION.to_owned())?
            } else {
                Axis::Vertical
            };
            Do::Scroll {
                at: Point { x, y },
                amount,
                axis,
            }
        }
        "key" => {
            check(has_only(&["key"]), INVALID_ACTION)?;
            let k = get_utf8(raw_obj, "key").ok_or_else(|| INVALID_ACTION.to_owned())?;
            check(KEYS.iter().any(|&(name, _)| name == k), INVALID_ACTION)?;
            Do::Key(k.to_owned())
        }
        "hotkey" => {
            check(has_only(&["keys"]), INVALID_ACTION)?;
            let k = get_utf8(raw_obj, "keys").ok_or_else(|| INVALID_ACTION.to_owned())?;
            check(HOTKEYS.contains(&k), INVALID_ACTION)?;
            Do::Hotkey(k.to_owned())
        }
        "type" => {
            check(extra.contains("text"), INVALID_ACTION)?;
            let allowed_type: &[&str] = if opts.fazer {
                &["text", "submit", "clear"]
            } else {
                &["text"]
            };
            check(
                extra.iter().all(|k| allowed_type.contains(k)),
                INVALID_ACTION,
            )?;
            let text_str = match owned_text {
                Some(t) => t,
                None => get_utf8(raw_obj, "text")
                    .ok_or_else(|| INVALID_ACTION.to_owned())?
                    .to_owned(),
            };
            check(
                valid_text_str(&text_str, opts.max_text, opts.fazer),
                INVALID_ACTION,
            )?;
            let submit = if extra.contains("submit") {
                match get_field(raw_obj, "submit") {
                    Some(JsonValue::Bool(b)) => *b,
                    _ => return Err(INVALID_ACTION.to_owned()),
                }
            } else {
                false
            };
            let clear = if extra.contains("clear") {
                match get_field(raw_obj, "clear") {
                    Some(JsonValue::Bool(b)) => *b,
                    _ => return Err(INVALID_ACTION.to_owned()),
                }
            } else {
                false
            };
            Do::Type {
                text: text_str,
                submit,
                clear,
            }
        }
        "zoom" => {
            check(has_only(&["x1", "y1", "x2", "y2"]), INVALID_ACTION)?;
            Do::Zoom(read_area()?)
        }
        "highlight" => {
            if has_only(&["x", "y"]) || has_only(&["element_id"]) {
                Do::HighlightPlace(read_place()?)
            } else if has_only(&["x1", "y1", "x2", "y2"]) {
                Do::HighlightArea(read_area()?)
            } else {
                return Err(INVALID_ACTION.to_owned());
            }
        }
        "done" => {
            check(extra.is_empty(), INVALID_ACTION)?;
            Do::Done
        }
        "ask" => {
            check(extra.is_empty(), INVALID_ACTION)?;
            Do::Ask
        }
        "focus_window" => {
            check(has_only(&["window_id"]), INVALID_ACTION)?;
            let id = valid_element_id(get_field(raw_obj, "window_id"))
                .ok_or_else(|| INVALID_ACTION.to_owned())?;
            Do::FocusWindow(id)
        }
        "switch_tab" => {
            check(has_only(&["tab_id"]), INVALID_ACTION)?;
            let id = valid_element_id(get_field(raw_obj, "tab_id"))
                .ok_or_else(|| INVALID_ACTION.to_owned())?;
            Do::SwitchTab(id)
        }
        "open_app" => {
            check(has_only(&["name"]), INVALID_ACTION)?;
            let name = match owned_name {
                Some(n) => n,
                None => get_utf8(raw_obj, "name")
                    .ok_or_else(|| INVALID_ACTION.to_owned())?
                    .to_owned(),
            };
            check(valid_text_str(&name, 80, false), INVALID_ACTION)?;
            Do::OpenApp(name)
        }
        "open_url" => {
            let url = if has_only(&["url"]) {
                match owned_url {
                    Some(u) => Some(u),
                    None => get_utf8(raw_obj, "url").map(str::to_owned),
                }
            } else {
                None
            };
            let Some(u) = url.filter(|u| valid_url(u)) else {
                return Err(INVALID_URL.to_owned());
            };
            Do::OpenUrl(u)
        }
        "wait" => {
            check(has_only(&["ms"]), INVALID_ACTION)?;
            let ms = match get_field(raw_obj, "ms") {
                Some(JsonValue::Int(n)) if (100..=3000).contains(n) => {
                    u32::try_from(*n).map_err(|_| INVALID_ACTION.to_owned())?
                }
                _ => return Err(INVALID_ACTION.to_owned()),
            };
            Do::Wait(ms)
        }
        "agent" => {
            check(
                extra.contains("folder") && extra.contains("text"),
                INVALID_ACTION,
            )?;
            let quem = match get_field(raw_obj, "agent") {
                None => None,
                Some(_) => Some(
                    get_utf8(raw_obj, "agent")
                        .and_then(Agente::de_nome)
                        .ok_or_else(|| INVALID_ACTION.to_owned())?,
                ),
            };
            let folder = strip_py(get_utf8(raw_obj, "folder").unwrap_or_default());
            check(valid_text_str(folder, 260, false), INVALID_ACTION)?;
            let text = owned_text.unwrap_or_default();
            check(
                !strip_py(&text).is_empty() && valid_text_str(&text, opts.max_text, true),
                INVALID_ACTION,
            )?;
            let resume = match get_field(raw_obj, "resume") {
                None => false,
                Some(JsonValue::Bool(b)) => *b,
                Some(_) => return Err(INVALID_ACTION.to_owned()),
            };
            Do::Agent {
                quem,
                folder: folder.to_owned(),
                text,
                resume,
            }
        }
        "agent_stop" => {
            check(extra.is_empty(), INVALID_ACTION)?;
            Do::StopAgent
        }
        _ => return Err(INVALID_ACTION.to_owned()),
    };

    Ok(Action {
        what,
        reason,
        effect,
        expect,
        target,
    })
}

fn action_kind(what: &Do) -> &'static str {
    match what {
        Do::Click(_) => "click",
        Do::DoubleClick(_) => "double_click",
        Do::RightClick(_) => "right_click",
        Do::Hover(_) => "hover",
        Do::Drag { .. } => "drag",
        Do::Scroll { .. } => "scroll",
        Do::Key(_) => "key",
        Do::Hotkey(_) => "hotkey",
        Do::Type { .. } => "type",
        Do::Zoom(_) => "zoom",
        Do::HighlightPlace(_) | Do::HighlightArea(_) => "highlight",
        Do::Done => "done",
        Do::Ask => "ask",
        Do::FocusWindow(_) => "focus_window",
        Do::SwitchTab(_) => "switch_tab",
        Do::OpenApp(_) => "open_app",
        Do::OpenUrl(_) => "open_url",
        Do::Wait(_) => "wait",
        Do::Agent { .. } => "agent",
        Do::StopAgent => "agent_stop",
    }
}

/// Lê e valida uma ação isolada no modo estrito (equivalente a `brain.parse`).
pub fn parse(raw: &str) -> Result<Action, String> {
    let s = strip_fence(raw);
    let val = parse_json(s, NOT_ACTION_JSON)?;
    validate_single_action(
        &val,
        None,
        SingleOpts {
            require_reason: true,
            allow_step_meta: false,
            max_text: 300,
            forbid_actions: &[],
            fazer: false,
        },
    )
}

fn parse_batch(obj: &HashMap<JsonStr, JsonValue>, max_batch: usize) -> Result<Plan, String> {
    if let Some(act) = get_field(obj, "action") {
        let is_steps = matches!(act, JsonValue::Str(s) if s.as_utf8() == Some("steps"));
        check(is_steps, INVALID_ACTION)?;
    }
    let reason = clean_reason(get_field(obj, "reason"))?;
    let effect = match get_field(obj, "effect") {
        None => Effect::None,
        Some(JsonValue::Str(s)) => s
            .as_utf8()
            .and_then(Effect::de_nome)
            .ok_or_else(|| INVALID_ACTION.to_owned())?,
        Some(_) => return Err(INVALID_ACTION.to_owned()),
    };
    let Some(JsonValue::Array(steps_raw)) = get_field(obj, "steps") else {
        return Err(INVALID_ACTION.to_owned());
    };
    check(
        !steps_raw.is_empty() && steps_raw.len() <= max_batch,
        INVALID_ACTION,
    )?;

    let mut steps = Vec::with_capacity(steps_raw.len());
    let last_idx = steps_raw.len() - 1;
    for (index, step) in steps_raw.iter().enumerate() {
        let is_last = index == last_idx;
        let forbid: &[&str] = if is_last {
            BATCH_FORBIDDEN
        } else {
            BATCH_FORBIDDEN_ANTES
        };
        steps.push(validate_single_action(
            step,
            Some(&reason),
            SingleOpts {
                require_reason: true,
                allow_step_meta: true,
                max_text: FAZER_TEXT,
                forbid_actions: forbid,
                fazer: true,
            },
        )?);
    }

    if effect != Effect::None
        && let Some(carrier) = steps
            .iter_mut()
            .rev()
            .find(|s| EFFECT_CARRIERS.contains(&action_kind(&s.what)))
        && carrier.effect == Effect::None
    {
        carrier.effect = effect;
    }

    Ok(Plan::Steps { steps, reason })
}

/// Valida a resposta da IA para o quadro `uid`. Só o modo Fazer aceita ações novas e lotes.
pub fn parse_plan(raw: &str, uid: &str, options: PlanOptions) -> Result<Plan, String> {
    if raw.chars().count() > MAX_PLAN_CHARS {
        return Err("A proposta excedeu o tamanho máximo permitido.".to_owned());
    }
    let fazer = options.mode == Mode::Fazer && !options.training;
    let mut s = strip_fence(raw);
    if fazer {
        s = json_span(s);
    }
    let mut val = parse_json(s, NOT_JSON)?;

    let JsonValue::Object(ref mut obj) = val else {
        return Err("A proposta não corresponde à captura atual. Nada foi executado.".to_owned());
    };
    let frame_ok = match obj.remove(&JsonStr::Utf8("frame_id".to_owned())) {
        Some(JsonValue::Str(s)) => s.as_utf8() == Some(uid),
        _ => false,
    };
    if !frame_ok {
        return Err("A proposta não corresponde à captura atual. Nada foi executado.".to_owned());
    }

    if obj.contains_key(&JsonStr::Utf8("steps".to_owned())) {
        if !(options.allow_batch && fazer) {
            return Err("Plano em lote não é permitido neste modo.".to_owned());
        }
        return parse_batch(obj, options.max_batch);
    }

    if fazer {
        let action = validate_single_action(
            &val,
            None,
            SingleOpts {
                require_reason: true,
                allow_step_meta: false,
                max_text: FAZER_TEXT,
                forbid_actions: &[],
                fazer: true,
            },
        )?;
        return Ok(Plan::One(action));
    }

    let action = validate_single_action(
        &val,
        None,
        SingleOpts {
            require_reason: true,
            allow_step_meta: false,
            max_text: 300,
            forbid_actions: &[],
            fazer: false,
        },
    )?;
    if let Do::Type { ref text, .. } = action.what
        && text.chars().count() > PLAN_TEXT
    {
        return Err("Texto longo demais.".to_owned());
    }
    let kind = action_kind(&action.what);
    if options.training && !TRAINING_ALLOWED.contains(&kind) {
        return Err("No treino só é permitido simular um clique.".to_owned());
    }
    if options.mode == Mode::Mostrar && !MOSTRAR_ALLOWED.contains(&kind) {
        return Err("No modo Mostrar não é permitido executar ações físicas.".to_owned());
    }
    Ok(Plan::One(action))
}

#[allow(clippy::expect_used)] // Expressão fixa: os testes a compilam.
static BUSCA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[?&](?:q|k|query|keyword|search_query)=|/search\b|/busca\b")
        .expect("expressão de busca")
});

fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit - 1).chain(['…']).collect()
}

fn no_lugar(verbo: &str, place: Place) -> String {
    match place {
        Place::Element(id) => format!("{verbo} no elemento #{id}"),
        Place::Point(p) => format!("{verbo} em ({}, {})", p.x, p.y),
    }
}

/// Descreve um passo em português, para o cartão de confirmação e o histórico.
pub fn describe(action: &Action) -> String {
    match &action.what {
        Do::Type {
            text,
            submit,
            clear,
        } => {
            let texto = serde_json::Value::from(shorten(text, PLAN_TEXT));
            let trocando = if *clear {
                " no lugar do que há no campo"
            } else {
                ""
            };
            let enter = if *submit { " e apertar Enter" } else { "" };
            format!("Digitar {texto}{trocando}{enter}")
        }
        Do::Key(key) => format!("Tecla {}", key.to_uppercase()),
        Do::Hotkey(keys) => format!("Atalho {}", keys.to_uppercase()),
        Do::Click(place) => no_lugar("Clique", *place),
        Do::DoubleClick(place) => no_lugar("Duplo clique", *place),
        Do::RightClick(place) => no_lugar("Clique direito", *place),
        Do::Hover(place) => no_lugar("Passar o mouse", *place),
        Do::Drag { from, to } => format!(
            "Arrastar de ({}, {}) até ({}, {})",
            from.x, from.y, to.x, to.y
        ),
        Do::Scroll { at, amount, axis } => {
            let direcao = match (axis, *amount < 0) {
                (Axis::Horizontal, true) => "a esquerda",
                (Axis::Horizontal, false) => "a direita",
                (Axis::Vertical, true) => "baixo",
                (Axis::Vertical, false) => "cima",
            };
            format!(
                "Rolar {} para {direcao} em ({}, {})",
                amount.unsigned_abs(),
                at.x,
                at.y
            )
        }
        Do::Zoom(a) => format!("Ampliar região ({}, {}) a ({}, {})", a.x1, a.y1, a.x2, a.y2),
        Do::HighlightPlace(Place::Element(id)) => format!("Destacar elemento #{id}"),
        Do::HighlightPlace(Place::Point(p)) => format!("Destacar ponto ({}, {})", p.x, p.y),
        Do::HighlightArea(a) => {
            format!(
                "Destacar região ({}, {}) a ({}, {})",
                a.x1, a.y1, a.x2, a.y2
            )
        }
        Do::FocusWindow(id) => format!("Trazer a janela #{id} para a frente"),
        Do::SwitchTab(id) => format!("Ir para a aba #{id}"),
        Do::OpenApp(name) => format!("Abrir o app {name}"),
        Do::OpenUrl(url) => format!("Abrir {}", shorten(url, 80)),
        Do::Wait(ms) => format!("Aguardar {} s", f64::from(*ms) / 1000.0).replace('.', ","),
        Do::Agent { quem, folder, .. } => format!(
            "Passar o trabalho ao {} em {}",
            quem.map_or("agente", Agente::titulo),
            shorten(folder, 80)
        ),
        Do::StopAgent => "Parar o agente".to_owned(),
        Do::Done => "Concluído".to_owned(),
        Do::Ask => "Intervenção necessária".to_owned(),
    }
}

/// Descreve a resposta inteira da IA.
pub fn describe_plan(plan: &Plan) -> String {
    match plan {
        Plan::One(action) => describe(action),
        Plan::Steps { steps, .. } => {
            let n = steps.len();
            let nome = if n == 1 { "passo" } else { "passos" };
            let partes: Vec<String> = steps.iter().map(describe).collect();
            if partes.is_empty() {
                format!("Plano ({n} {nome})")
            } else {
                format!("Plano ({n} {nome}): {}", partes.join(" → "))
            }
        }
    }
}

/// O ícone que representa o passo.
pub fn icon_for(action: &Action) -> Icon {
    match action.effect {
        Effect::Send => return Icon::Enviar,
        Effect::Delete => return Icon::Lixeira,
        Effect::Pay => return Icon::Carrinho,
        Effect::Install => return Icon::Baixar,
        Effect::Permission => return Icon::Cadeado,
        Effect::None => {}
    }
    match &action.what {
        Do::Click(_) | Do::DoubleClick(_) | Do::RightClick(_) | Do::Hover(_) => Icon::Ponteiro,
        Do::Drag { .. } => Icon::Movimento,
        Do::Scroll { .. } => Icon::Rolar,
        Do::Type { .. } => Icon::Lapis,
        Do::Key(_) | Do::Hotkey(_) => Icon::Teclado,
        Do::Zoom(_) => Icon::Zoom,
        Do::HighlightPlace(_) | Do::HighlightArea(_) => Icon::Olho,
        Do::FocusWindow(_) => Icon::Janela,
        Do::SwitchTab(_) => Icon::Abas,
        Do::OpenApp(_) => Icon::App,
        Do::OpenUrl(url) if BUSCA.is_match(url) => Icon::Buscar,
        Do::OpenUrl(_) => Icon::Globo,
        Do::Wait(_) => Icon::Relogio,
        Do::Agent { .. } | Do::StopAgent => Icon::App,
        Do::Done => Icon::Ok,
        Do::Ask => Icon::Info,
    }
}
