use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use noclip_core::contrato::{DiagError, Rect, WindowInfo};
use noclip_core::texto;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, STILL_ACTIVE,
};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentThreadId, GetExitCodeProcess, GetProcessTimes,
    OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EnumChildWindows, EnumWindows, GA_ROOT, GA_ROOTOWNER, GW_OWNER, GWL_EXSTYLE,
    GetAncestor, GetClassNameW, GetForegroundWindow, GetLastActivePopup, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsHungAppWindow,
    IsIconic, IsWindow, IsWindowVisible, MSG, PM_NOREMOVE, PeekMessageW, SW_RESTORE,
    SetForegroundWindow, ShowWindow, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{BOOL, PWSTR};

pub const DEFAULT_FOCUS_TIMEOUT: Duration = Duration::from_millis(800);

const SECURITY_MANDATORY_MEDIUM_RID: u32 = 0x2000;
const EX_TOPMOST: u32 = WS_EX_TOPMOST.0;
const EX_TRANSPARENT: u32 = WS_EX_TRANSPARENT.0;
const EX_TOOLWINDOW: u32 = WS_EX_TOOLWINDOW.0;
const EX_LAYERED: u32 = WS_EX_LAYERED.0;
const ANCESTOR_ROOT: u32 = GA_ROOT.0;
const ANCESTOR_ROOTOWNER: u32 = GA_ROOTOWNER.0;
const CMD_RESTORE: i32 = SW_RESTORE.0;

/// Estado de criação de um processo para cache de elevação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessCreation {
    Running(u64),
    AccessDenied,
    Ended,
}

/// Resultado da leitura de integridade do token de um processo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessIntegrity {
    Level(u32),
    AccessDenied,
    Ended,
}

/// Chamadas ao Windows usadas por `WindowManager`, permitindo testes sem mexer no PC.
pub trait SistemaJanelas: Send + Sync {
    fn enum_windows(&self) -> Vec<isize>;
    fn enum_child_windows(&self, hwnd: isize) -> Vec<isize>;
    fn is_window(&self, hwnd: isize) -> bool;
    fn is_window_visible(&self, hwnd: isize) -> bool;
    fn is_iconic(&self, hwnd: isize) -> bool;
    fn is_window_enabled(&self, hwnd: isize) -> bool;
    fn is_hung_app_window(&self, hwnd: isize) -> bool;
    fn ex_style(&self, hwnd: isize) -> u32;
    fn is_cloaked(&self, hwnd: isize) -> bool;
    fn window_text(&self, hwnd: isize) -> String;
    fn window_class(&self, hwnd: isize) -> String;
    fn pid(&self, hwnd: isize) -> u32;
    fn thread_id(&self, hwnd: isize) -> u32;
    fn current_thread_id(&self) -> u32;
    fn app_name(&self, pid: u32) -> Option<String>;
    fn frame_rect(&self, hwnd: isize) -> Option<Rect>;
    fn foreground_window(&self) -> isize;
    fn ancestor(&self, hwnd: isize, flags: u32) -> isize;
    fn window_from_point(&self, x: i32, y: i32) -> isize;
    fn last_active_popup(&self, hwnd: isize) -> isize;
    fn show_window(&self, hwnd: isize, cmd: i32);
    fn peek_message(&self);
    fn attach_thread_input(&self, id_attach: u32, id_attach_to: u32, attach: bool) -> bool;
    fn bring_window_to_top(&self, hwnd: isize) -> bool;
    fn set_foreground_window(&self, hwnd: isize) -> bool;
    fn own_integrity(&self) -> u32;
    fn process_creation(&self, pid: u32) -> ProcessCreation;
    fn process_integrity(&self, pid: u32) -> ProcessIntegrity;
}

/// Implementação real apoiada na Win32 API.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsReal;

#[inline]
fn to_hwnd(hwnd: isize) -> HWND {
    HWND(hwnd as *mut c_void)
}

extern "system" fn coletar_hwnds(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` aponta para um `Vec<isize>` vivo na pilha durante `EnumWindows`/`EnumChildWindows`.
    let lista = unsafe { &mut *(lparam.0 as *mut Vec<isize>) };
    lista.push(hwnd.0 as isize);
    BOOL(1)
}

fn ler_integridade_token(token: HANDLE) -> Option<u32> {
    let mut tamanho = 0u32;
    // SAFETY: primeira chamada com buffer nulo apenas consulta o tamanho necessário em bytes.
    let _ = unsafe { GetTokenInformation(token, TokenIntegrityLevel, None, 0, &mut tamanho) };
    if tamanho == 0 {
        return None;
    }

    // `u64` garante o alinhamento de `TOKEN_MANDATORY_LABEL`, que começa com um ponteiro.
    let mut buffer = vec![0u64; (tamanho as usize).div_ceil(8)];
    // SAFETY: `buffer` tem pelo menos `tamanho` bytes válidos e alinhados a 8.
    if unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            tamanho,
            &mut tamanho,
        )
    }
    .is_err()
    {
        return None;
    }

    // SAFETY: `GetTokenInformation(TokenIntegrityLevel)` preenche `TOKEN_MANDATORY_LABEL` no início de `buffer`.
    let label = unsafe { &*(buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()) };
    let sid = label.Label.Sid;
    if sid.0.is_null() {
        return None;
    }
    // SAFETY: `sid` foi retornado por `GetTokenInformation` e é válido enquanto `buffer` viver.
    let count_ptr = unsafe { GetSidSubAuthorityCount(sid) };
    if count_ptr.is_null() {
        return None;
    }
    // SAFETY: `count_ptr` não é nulo e aponta para a contagem de subautoridades do SID.
    let count = unsafe { *count_ptr };
    if count == 0 {
        return None;
    }
    // SAFETY: `u32::from(count - 1)` está dentro dos limites do SID válido.
    let rid_ptr = unsafe { GetSidSubAuthority(sid, u32::from(count - 1)) };
    if rid_ptr.is_null() {
        return None;
    }
    // SAFETY: `rid_ptr` aponta para o último RID do SID de integridade.
    Some(unsafe { *rid_ptr })
}

fn abrir_processo_consulta(pid: u32) -> windows::core::Result<HANDLE> {
    // SAFETY: `OpenProcess` com `PROCESS_QUERY_LIMITED_INFORMATION` é somente leitura.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
}

/// Usa o código guardado no erro: `GetLastError` depois da chamada já pode ter mudado.
fn acesso_negado(erro: &windows::core::Error) -> bool {
    erro.code() == ERROR_ACCESS_DENIED.to_hresult()
}

impl SistemaJanelas for WindowsReal {
    fn enum_windows(&self) -> Vec<isize> {
        let mut lista = Vec::new();
        let ptr = (&mut lista as *mut Vec<isize>) as isize;
        // SAFETY: `coletar_hwnds` tem ABI system e `ptr` aponta para `lista` válida durante `EnumWindows`.
        let _ = unsafe { EnumWindows(Some(coletar_hwnds), LPARAM(ptr)) };
        lista
    }

    fn enum_child_windows(&self, hwnd: isize) -> Vec<isize> {
        let mut lista = Vec::new();
        let ptr = (&mut lista as *mut Vec<isize>) as isize;
        // SAFETY: `coletar_hwnds` tem ABI system e `ptr` aponta para `lista` válida durante `EnumChildWindows`.
        let _ = unsafe { EnumChildWindows(Some(to_hwnd(hwnd)), Some(coletar_hwnds), LPARAM(ptr)) };
        lista
    }

    fn is_window(&self, hwnd: isize) -> bool {
        // SAFETY: `IsWindow` valida internamente o handle fornecido.
        unsafe { IsWindow(Some(to_hwnd(hwnd))).as_bool() }
    }

    fn is_window_visible(&self, hwnd: isize) -> bool {
        // SAFETY: `IsWindowVisible` é somente leitura sobre o handle fornecido.
        unsafe { IsWindowVisible(to_hwnd(hwnd)).as_bool() }
    }

    fn is_iconic(&self, hwnd: isize) -> bool {
        // SAFETY: `IsIconic` é somente leitura sobre o handle fornecido.
        unsafe { IsIconic(to_hwnd(hwnd)).as_bool() }
    }

    fn is_window_enabled(&self, hwnd: isize) -> bool {
        // SAFETY: `IsWindowEnabled` é somente leitura sobre o handle fornecido.
        unsafe { IsWindowEnabled(to_hwnd(hwnd)).as_bool() }
    }

    fn is_hung_app_window(&self, hwnd: isize) -> bool {
        // SAFETY: `IsHungAppWindow` é somente leitura sobre o handle fornecido.
        unsafe { IsHungAppWindow(to_hwnd(hwnd)).as_bool() }
    }

    fn ex_style(&self, hwnd: isize) -> u32 {
        // SAFETY: `GetWindowLongPtrW` é somente leitura sobre o handle fornecido.
        unsafe { GetWindowLongPtrW(to_hwnd(hwnd), GWL_EXSTYLE) as u32 }
    }

    fn is_cloaked(&self, hwnd: isize) -> bool {
        let mut cloaked = 0u32;
        // SAFETY: `&mut cloaked` é um `u32` válido com o tamanho exato passado ao DWM.
        let ok = unsafe {
            DwmGetWindowAttribute(
                to_hwnd(hwnd),
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            )
        }
        .is_ok();
        ok && cloaked != 0
    }

    fn window_text(&self, hwnd: isize) -> String {
        let mut buf = [0u16; 512];
        // SAFETY: `buf` é um buffer UTF-16 válido na pilha.
        let len = unsafe { GetWindowTextW(to_hwnd(hwnd), &mut buf) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn window_class(&self, hwnd: isize) -> String {
        let mut buf = [0u16; 256];
        // SAFETY: `buf` é um buffer UTF-16 válido na pilha.
        let len = unsafe { GetClassNameW(to_hwnd(hwnd), &mut buf) };
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }

    fn pid(&self, hwnd: isize) -> u32 {
        let mut pid = 0u32;
        // SAFETY: `&mut pid` é um ponteiro válido para `u32`.
        unsafe { GetWindowThreadProcessId(to_hwnd(hwnd), Some(&mut pid)) };
        pid
    }

    fn thread_id(&self, hwnd: isize) -> u32 {
        // SAFETY: consulta somente leitura do identificador da thread dona da janela.
        unsafe { GetWindowThreadProcessId(to_hwnd(hwnd), None) }
    }

    fn current_thread_id(&self) -> u32 {
        // SAFETY: `GetCurrentThreadId` sempre retorna o ID da thread atual.
        unsafe { GetCurrentThreadId() }
    }

    fn app_name(&self, pid: u32) -> Option<String> {
        let handle = abrir_processo_consulta(pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `handle` é válido e `buf` tem capacidade `len` em `u16`.
        let mut ok = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        }
        .is_ok();
        if !ok {
            buf.resize(32_768, 0);
            len = buf.len() as u32;
            // SAFETY: `handle` é válido e `buf` foi redimensionado para 32768 `u16`.
            ok = unsafe {
                QueryFullProcessImageNameW(
                    handle,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
            }
            .is_ok();
        }
        // SAFETY: `handle` foi aberto por `OpenProcess` nesta função.
        let _ = unsafe { CloseHandle(handle) };
        if !ok || len == 0 {
            return None;
        }
        let caminho = String::from_utf16_lossy(&buf[..len as usize]);
        let nome = caminho.rsplit(['\\', '/']).next().unwrap_or(&caminho);
        Some(nome.to_lowercase())
    }

    fn frame_rect(&self, hwnd: isize) -> Option<Rect> {
        let mut r = RECT::default();
        // SAFETY: `&mut r` é um `RECT` válido com o tamanho exato passado ao DWM.
        let dwm_ok = unsafe {
            DwmGetWindowAttribute(
                to_hwnd(hwnd),
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut r as *mut RECT).cast::<c_void>(),
                std::mem::size_of::<RECT>() as u32,
            )
        }
        .is_ok();
        if dwm_ok && r.right > r.left && r.bottom > r.top {
            return Some(Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
        // SAFETY: `&mut r` é um `RECT` válido na pilha.
        if unsafe { GetWindowRect(to_hwnd(hwnd), &mut r) }.is_ok()
            && r.right > r.left
            && r.bottom > r.top
        {
            return Some(Rect {
                left: r.left,
                top: r.top,
                right: r.right,
                bottom: r.bottom,
            });
        }
        None
    }

    fn foreground_window(&self) -> isize {
        // SAFETY: leitura passiva do HWND em primeiro plano.
        unsafe { GetForegroundWindow() }.0 as isize
    }

    fn ancestor(&self, hwnd: isize, flags: u32) -> isize {
        let flag = if flags == ANCESTOR_ROOTOWNER {
            GA_ROOTOWNER
        } else {
            GA_ROOT
        };
        // SAFETY: `GetAncestor` valida o handle internamente e é somente leitura.
        unsafe { GetAncestor(to_hwnd(hwnd), flag) }.0 as isize
    }

    fn window_from_point(&self, x: i32, y: i32) -> isize {
        // SAFETY: consulta somente leitura da janela sob o ponto informado.
        unsafe { WindowFromPoint(POINT { x, y }) }.0 as isize
    }

    fn last_active_popup(&self, hwnd: isize) -> isize {
        // SAFETY: `GetLastActivePopup` é somente leitura sobre o handle fornecido.
        unsafe { GetLastActivePopup(to_hwnd(hwnd)) }.0 as isize
    }

    fn show_window(&self, hwnd: isize, cmd: i32) {
        // SAFETY: `ShowWindow` atua apenas sobre a janela solicitada pelo chamador.
        let _ = unsafe {
            ShowWindow(
                to_hwnd(hwnd),
                windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD(cmd),
            )
        };
    }

    fn peek_message(&self) {
        let mut msg = MSG::default();
        // SAFETY: `PeekMessageW` com `PM_NOREMOVE` apenas garante a criação da fila de mensagens da thread.
        let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
    }

    fn attach_thread_input(&self, id_attach: u32, id_attach_to: u32, attach: bool) -> bool {
        // SAFETY: `AttachThreadInput` anexa ou desanexa as filas de entrada das threads informadas.
        unsafe { AttachThreadInput(id_attach, id_attach_to, attach).as_bool() }
    }

    fn bring_window_to_top(&self, hwnd: isize) -> bool {
        // SAFETY: `BringWindowToTop` traz a janela informada ao topo da ordem Z.
        unsafe { BringWindowToTop(to_hwnd(hwnd)) }.is_ok()
    }

    fn set_foreground_window(&self, hwnd: isize) -> bool {
        // SAFETY: `SetForegroundWindow` solicita foco para a janela informada.
        unsafe { SetForegroundWindow(to_hwnd(hwnd)).as_bool() }
    }

    fn own_integrity(&self) -> u32 {
        let mut token = HANDLE::default();
        // SAFETY: `GetCurrentProcess` retorna o pseudo-handle do processo atual.
        let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
        if opened.is_err() {
            return SECURITY_MANDATORY_MEDIUM_RID;
        }
        let level = ler_integridade_token(token).unwrap_or(SECURITY_MANDATORY_MEDIUM_RID);
        // SAFETY: `token` foi aberto por `OpenProcessToken` acima.
        let _ = unsafe { CloseHandle(token) };
        level
    }

    fn process_creation(&self, pid: u32) -> ProcessCreation {
        if pid == 0 {
            return ProcessCreation::Ended;
        }
        let handle = match abrir_processo_consulta(pid) {
            Ok(h) => h,
            Err(err) if acesso_negado(&err) => return ProcessCreation::AccessDenied,
            Err(_) => return ProcessCreation::Ended,
        };

        let mut exit_code = 0u32;
        // SAFETY: `handle` é válido e `&mut exit_code` aponta para `u32` na pilha.
        let vivo = unsafe { GetExitCodeProcess(handle, &mut exit_code) }.is_ok()
            && exit_code == STILL_ACTIVE.0 as u32;
        if !vivo {
            // SAFETY: `handle` foi aberto por `OpenProcess` acima.
            let _ = unsafe { CloseHandle(handle) };
            return ProcessCreation::Ended;
        }

        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: `handle` é válido e os quatro ponteiros `FILETIME` apontam para variáveis na pilha.
        let ok =
            unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }
                .is_ok();
        // SAFETY: `handle` foi aberto por `OpenProcess` acima.
        let _ = unsafe { CloseHandle(handle) };
        if !ok {
            return ProcessCreation::Ended;
        }
        let ticks = (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime);
        ProcessCreation::Running(ticks)
    }

    fn process_integrity(&self, pid: u32) -> ProcessIntegrity {
        if pid == 0 {
            return ProcessIntegrity::Ended;
        }
        let handle = match abrir_processo_consulta(pid) {
            Ok(h) => h,
            Err(err) if acesso_negado(&err) => return ProcessIntegrity::AccessDenied,
            Err(_) => return ProcessIntegrity::Ended,
        };

        let mut token = HANDLE::default();
        // SAFETY: `handle` é válido e `&mut token` recebe o handle do token de acesso.
        let opened = unsafe { OpenProcessToken(handle, TOKEN_QUERY, &mut token) };
        if let Err(err) = opened {
            // SAFETY: `handle` foi aberto por `OpenProcess` acima.
            let _ = unsafe { CloseHandle(handle) };
            return if acesso_negado(&err) {
                ProcessIntegrity::AccessDenied
            } else {
                ProcessIntegrity::Ended
            };
        }

        let level = ler_integridade_token(token);
        // SAFETY: `token` foi aberto por `OpenProcessToken` acima.
        let _ = unsafe { CloseHandle(token) };
        // SAFETY: `handle` foi aberto por `OpenProcess` acima.
        let _ = unsafe { CloseHandle(handle) };

        match level {
            Some(rid) => ProcessIntegrity::Level(rid),
            None => ProcessIntegrity::Ended,
        }
    }
}

struct EstadoJanelas {
    exclude_hwnds: HashSet<isize>,
    exclude_pids: HashSet<u32>,
    window_ids: HashMap<(isize, u32), u32>,
    window_keys: HashMap<u32, (isize, u32)>,
    last_external: isize,
    elevated_cache: HashMap<(u32, u64), bool>,
}

/// Lista janelas, acompanha a janela externa ativa e traz janelas à frente.
/// IDs de janela valem enquanto o programa roda.
pub struct WindowManager<S: SistemaJanelas = WindowsReal> {
    sys: S,
    own_integrity: u32,
    estado: Mutex<EstadoJanelas>,
}

impl WindowManager<WindowsReal> {
    pub fn new() -> Self {
        Self::with_backend(WindowsReal, std::process::id())
    }
}

impl Default for WindowManager<WindowsReal> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: SistemaJanelas> WindowManager<S> {
    pub fn with_backend(sys: S, own_pid: u32) -> Self {
        let own_integrity = sys.own_integrity();
        let mut exclude_pids = HashSet::new();
        exclude_pids.insert(own_pid);
        Self {
            sys,
            own_integrity,
            estado: Mutex::new(EstadoJanelas {
                exclude_hwnds: HashSet::new(),
                exclude_pids,
                window_ids: HashMap::new(),
                window_keys: HashMap::new(),
                last_external: 0,
                elevated_cache: HashMap::new(),
            }),
        }
    }

    pub fn exclude_hwnd(&self, hwnd: isize) {
        let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.exclude_hwnds.insert(hwnd);
    }

    pub fn exclude_pid(&self, pid: u32) {
        let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.exclude_pids.insert(pid);
    }

    pub fn backend(&self) -> &S {
        &self.sys
    }

    pub(crate) fn title(&self, hwnd: isize) -> String {
        texto::clean_janelas(&self.sys.window_text(hwnd), 512)
    }

    fn root(&self, hwnd: isize) -> isize {
        let r = self.sys.ancestor(hwnd, ANCESTOR_ROOT);
        if r != 0 { r } else { hwnd }
    }

    fn is_own(&self, hwnd: isize) -> bool {
        let pid = self.sys.pid(hwnd);
        let st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.exclude_hwnds.contains(&hwnd) || st.exclude_pids.contains(&pid)
    }

    fn listable(&self, hwnd: isize) -> bool {
        if !self.sys.is_window_visible(hwnd) || self.is_own(hwnd) {
            return false;
        }
        if (self.sys.ex_style(hwnd) & EX_TOOLWINDOW) != 0 || self.sys.is_cloaked(hwnd) {
            return false;
        }
        let t = self.title(hwnd);
        !t.is_empty() && t != "Program Manager"
    }

    fn exe(&self, pid: u32) -> String {
        self.sys.app_name(pid).unwrap_or_default()
    }

    fn app(&self, hwnd: isize, pid: u32) -> String {
        let app = self.exe(pid);
        if app != "applicationframehost.exe" {
            return app;
        }
        // App da Store: o processo de verdade é o dono de uma janela filha.
        for child in self.sys.enum_child_windows(hwnd) {
            let child_pid = self.sys.pid(child);
            if child_pid != pid {
                let child_exe = self.exe(child_pid);
                if !child_exe.is_empty() {
                    return child_exe;
                }
                break;
            }
        }
        app
    }

    fn is_elevated(&self, pid: u32) -> bool {
        let creation = match self.sys.process_creation(pid) {
            ProcessCreation::Running(t) => t,
            ProcessCreation::AccessDenied => return true,
            ProcessCreation::Ended => return false,
        };

        {
            let st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&cached) = st.elevated_cache.get(&(pid, creation)) {
                return cached;
            }
        }

        let elevated = match self.sys.process_integrity(pid) {
            ProcessIntegrity::Level(rid) => rid > self.own_integrity,
            ProcessIntegrity::AccessDenied => true,
            // Falha de leitura não vai para o cache: a próxima leitura tenta de novo.
            ProcessIntegrity::Ended => return false,
        };

        let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.elevated_cache.insert((pid, creation), elevated);
        elevated
    }

    fn info(&self, hwnd: isize, active: bool) -> WindowInfo {
        let pid = self.sys.pid(hwnd);
        let window_id = {
            let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&id) = st.window_ids.get(&(hwnd, pid)) {
                id
            } else {
                let id = (st.window_ids.len() as u32).saturating_add(1);
                st.window_ids.insert((hwnd, pid), id);
                st.window_keys.insert(id, (hwnd, pid));
                id
            }
        };
        let minimized = self.sys.is_iconic(hwnd);
        let klass = self.sys.window_class(hwnd);
        let title = shell_title(&klass)
            .map(str::to_owned)
            .unwrap_or_else(|| self.title(hwnd));
        let app = self.app(hwnd, pid);
        let rect = if minimized {
            None
        } else {
            self.sys.frame_rect(hwnd)
        };
        let elevated = self.is_elevated(pid);
        WindowInfo {
            id: window_id,
            hwnd,
            pid,
            title,
            app,
            minimized,
            active,
            rect,
            elevated,
        }
    }

    fn external_behind(&self) -> isize {
        let top = self
            .sys
            .enum_windows()
            .into_iter()
            .find(|&h| {
                self.listable(h)
                    && !self.sys.is_iconic(h)
                    && (self.sys.ex_style(h) & EX_TOPMOST) == 0
            })
            .unwrap_or(0);

        let last = {
            let st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
            st.last_external
        };
        if last != 0
            && self.sys.is_window(last)
            && self.sys.is_window_visible(last)
            && !self.sys.is_iconic(last)
            && (top == 0 || (self.sys.ex_style(last) & EX_TOPMOST) != 0)
        {
            return last;
        }
        top
    }

    fn current(&self) -> isize {
        let foreground = self.sys.foreground_window();
        if foreground == 0 {
            return 0;
        }
        let root = self.root(foreground);
        if self.is_own(root) {
            return self.external_behind();
        }
        let klass = self.sys.window_class(root);
        if shell_title(&klass).is_some() {
            if is_desktop_class(&klass) {
                let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
                st.last_external = 0;
            }
            return 0;
        }
        let mut st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
        st.last_external = root;
        root
    }

    /// Ordem Z, com as minimizadas; sem as próprias, ocultas, de ferramenta ou sem título.
    pub fn list_windows(&self) -> Vec<WindowInfo> {
        let mut current = self.current();
        let handles: Vec<isize> = self
            .sys
            .enum_windows()
            .into_iter()
            .filter(|&h| self.listable(h))
            .collect();
        if current != 0 && !handles.contains(&current) {
            current = self.sys.ancestor(current, ANCESTOR_ROOTOWNER);
        }
        handles
            .into_iter()
            .map(|h| self.info(h, h == current))
            .collect()
    }

    pub fn get(&self, window_id: u32) -> Option<WindowInfo> {
        let key = {
            let st = self.estado.lock().unwrap_or_else(|e| e.into_inner());
            st.window_keys.get(&window_id).copied()
        }?;
        let (hwnd, pid) = key;
        if !self.sys.is_window(hwnd)
            || self.sys.pid(hwnd) != pid
            || !self.sys.is_window_visible(hwnd)
        {
            return None;
        }
        Some(self.info(hwnd, hwnd == self.current()))
    }

    /// A janela em uso (diálogos inclusive). Com o Noclip à frente, a última externa.
    pub fn foreground(&self) -> Option<WindowInfo> {
        let current = self.current();
        if current == 0 {
            None
        } else {
            Some(self.info(current, true))
        }
    }

    /// Janela raiz sob o ponto, ignorando as do Noclip. Barra de tarefas e menus contam.
    pub fn at(&self, x: i32, y: i32) -> Option<WindowInfo> {
        let hit = self.sys.window_from_point(x, y);
        let mut root = if hit != 0 { self.root(hit) } else { 0 };
        if root != 0 && self.is_own(root) {
            root = self.below_own(x, y);
        }
        if root == 0 {
            return None;
        }
        Some(self.info(root, root == self.current()))
    }

    fn below_own(&self, x: i32, y: i32) -> isize {
        let click_through = EX_TRANSPARENT | EX_LAYERED;
        for hwnd in self.sys.enum_windows() {
            if self.is_own(hwnd) || !self.sys.is_window_visible(hwnd) || self.sys.is_iconic(hwnd) {
                continue;
            }
            if self.sys.is_cloaked(hwnd)
                || (self.sys.ex_style(hwnd) & click_through) == click_through
            {
                continue;
            }
            if let Some(r) = self.sys.frame_rect(hwnd)
                && r.left <= x
                && x < r.right
                && r.top <= y
                && y < r.bottom
            {
                return hwnd;
            }
        }
        0
    }

    fn has_focus(&self, hwnd: isize) -> bool {
        let foreground = self.sys.foreground_window();
        if foreground == 0 || self.sys.is_iconic(hwnd) {
            return false;
        }
        self.root(foreground) == hwnd || self.sys.ancestor(foreground, ANCESTOR_ROOTOWNER) == hwnd
    }

    fn wait_focus(&self, hwnd: isize, end: Instant) -> bool {
        while !self.has_focus(hwnd) {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    fn force_foreground(&self, hwnd: isize) {
        self.sys.peek_message();
        let current = self.sys.current_thread_id();
        let foreground = self.sys.foreground_window();
        let mut threads = Vec::with_capacity(2);
        for h in [foreground, hwnd] {
            if h != 0 && !self.sys.is_hung_app_window(h) {
                let tid = self.sys.thread_id(h);
                if tid != 0 && tid != current && !threads.contains(&tid) {
                    threads.push(tid);
                }
            }
        }

        struct DetachGuard<'a, S: SistemaJanelas> {
            sys: &'a S,
            current: u32,
            attached: Vec<u32>,
        }

        impl<S: SistemaJanelas> Drop for DetachGuard<'_, S> {
            fn drop(&mut self) {
                for &tid in &self.attached {
                    self.sys.attach_thread_input(self.current, tid, false);
                }
            }
        }

        let mut guard = DetachGuard {
            sys: &self.sys,
            current,
            attached: Vec::with_capacity(threads.len()),
        };

        for tid in threads {
            if self.sys.attach_thread_input(current, tid, true) {
                guard.attached.push(tid);
            }
        }
        self.sys.bring_window_to_top(hwnd);
        self.sys.set_foreground_window(hwnd);
    }

    /// Traz à frente, restaurando se minimizada. `true` só com a confirmação do Windows.
    /// `uia_set_focus` é o último recurso (UI Automation do pacote 3.2).
    pub fn focus(
        &self,
        hwnd: isize,
        timeout: Duration,
        uia_set_focus: Option<&dyn Fn(isize) -> bool>,
    ) -> bool {
        if hwnd == 0 || !self.sys.is_window(hwnd) || self.sys.is_hung_app_window(hwnd) {
            return false;
        }
        let end = Instant::now() + timeout;
        if self.sys.is_iconic(hwnd) {
            self.sys.show_window(hwnd, CMD_RESTORE);
        }
        if self.has_focus(hwnd) {
            return true;
        }
        let mut target = hwnd;
        if !self.sys.is_window_enabled(hwnd) {
            let popup = self.sys.last_active_popup(hwnd);
            if popup != 0 && self.sys.is_window_visible(popup) {
                target = popup;
            }
        }
        self.sys.set_foreground_window(target);
        if self.wait_focus(hwnd, end.min(Instant::now() + Duration::from_millis(120))) {
            return true;
        }
        self.force_foreground(target);
        if self.wait_focus(hwnd, end.min(Instant::now() + Duration::from_millis(200))) {
            return true;
        }
        if let Some(set_focus) = uia_set_focus {
            let _ = set_focus(target);
        }
        self.wait_focus(hwnd, end)
    }
}

fn is_desktop_class(klass: &str) -> bool {
    matches!(klass, "Progman" | "WorkerW")
}

fn shell_title(klass: &str) -> Option<&'static str> {
    match klass {
        "Progman" | "WorkerW" => Some("Área de Trabalho"),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => Some("Barra de tarefas"),
        _ => None,
    }
}

/// Retângulo inteiro do monitor da janela, ou do monitor principal se `hwnd` for `None`.
pub fn monitor_rect(hwnd: Option<isize>) -> Result<Rect, DiagError> {
    let monitor = match hwnd.filter(|&h| h != 0) {
        Some(h) => {
            // SAFETY: `MonitorFromWindow` valida o handle internamente e é somente leitura.
            unsafe { MonitorFromWindow(to_hwnd(h), MONITOR_DEFAULTTONEAREST) }
        }
        None => {
            // SAFETY: `MonitorFromPoint` com `MONITOR_DEFAULTTOPRIMARY` devolve o monitor principal.
            unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
        }
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info.cbSize` foi preenchido com o tamanho exato de `MONITORINFO`.
    let ok = !monitor.is_invalid() && unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() };
    if !ok {
        return Err(DiagError::new(
            "NOCLIP-E04",
            "geometry",
            "Monitor indisponível.",
        ));
    }
    let r = info.rcMonitor;
    Ok(Rect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    })
}

/// Janela dona de um diálogo (`GW_OWNER`), ou `None` se não houver.
pub fn owner(hwnd: isize) -> Option<isize> {
    if hwnd == 0 {
        return None;
    }
    // SAFETY: `GetWindow(hwnd, GW_OWNER)` é somente leitura e valida o handle internamente.
    let dono = unsafe { GetWindow(to_hwnd(hwnd), GW_OWNER) }.ok()?;
    let raw = dono.0 as isize;
    (raw != 0 && raw != hwnd).then_some(raw)
}
