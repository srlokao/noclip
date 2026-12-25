use windows::Win32::{
    Foundation::HWND,
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    },
};

/// Identificador fixo do atalho global padrão (Ctrl+Alt+M).
pub const ID_ATALHO_PADRAO: i32 = 1;

/// Guarda do atalho global; retira o registro automaticamente no `Drop`.
pub struct AtalhoGlobal {
    hwnd: HWND,
    id: i32,
}

impl AtalhoGlobal {
    /// Tenta registrar o atalho global associado à janela `hwnd`, sempre com `MOD_NOREPEAT`.
    ///
    /// Retorna `None` se outro programa já estiver usando o atalho, permitindo que
    /// a cápsula abra normalmente mesmo assim.
    pub fn registrar(hwnd: HWND, modificadores: u32, tecla: u32) -> Option<Self> {
        let mods = HOT_KEY_MODIFIERS(modificadores | MOD_NOREPEAT.0);
        // SAFETY: `hwnd` é uma janela válida da thread atual e `RegisterHotKey` valida
        // os códigos de modificadores e tecla virtual informados.
        let res = unsafe { RegisterHotKey(Some(hwnd), ID_ATALHO_PADRAO, mods, tecla) };
        if res.is_ok() {
            Some(Self {
                hwnd,
                id: ID_ATALHO_PADRAO,
            })
        } else {
            None
        }
    }
}

impl Drop for AtalhoGlobal {
    fn drop(&mut self) {
        // SAFETY: `self.hwnd` e `self.id` foram registrados com sucesso em `registrar`.
        let _ = unsafe { UnregisterHotKey(Some(self.hwnd), self.id) };
    }
}
