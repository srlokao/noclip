//! O que mais de um teste usa.

use std::cell::Cell;

use windows::Win32::{
    Foundation::HWND,
    System::Threading::GetCurrentProcessId,
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::{
            DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow,
            GetWindowThreadProcessId, MSG, PM_REMOVE, PeekMessageW, WINEVENT_OUTOFCONTEXT,
        },
    },
};

thread_local! {
    static ROUBOS: Cell<u32> = const { Cell::new(0) };
}

/// Anota cada vez que uma janela deste processo vai para a frente. Comparar a janela da frente
/// antes e depois falhava quando a pessoa trocava de programa durante o teste, e não via um roubo
/// passageiro.
pub struct VigiaFoco(HWINEVENTHOOK);

impl VigiaFoco {
    pub fn nova() -> Self {
        ROUBOS.set(0);
        // SAFETY: gancho só deste processo, entregue a esta thread e solto no `Drop`.
        let gancho = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(anotar),
                GetCurrentProcessId(),
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        assert!(!gancho.is_invalid(), "sem vigia do foco");
        Self(gancho)
    }

    /// Falha se alguma janela deste processo foi para a frente desde `nova`.
    pub fn conferir(&self) {
        // O Windows entrega o aviso um instante depois da troca.
        std::thread::sleep(std::time::Duration::from_millis(30));
        let mut msg = MSG::default();
        let mut dono = 0;
        // SAFETY: entrega os avisos pendentes desta thread e consulta a janela da frente.
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut dono));
            assert_ne!(dono, GetCurrentProcessId(), "o teste roubou o foco");
        }
        assert_eq!(ROUBOS.get(), 0, "o teste roubou o foco por um momento");
    }
}

impl Drop for VigiaFoco {
    fn drop(&mut self) {
        // SAFETY: solta o gancho criado em `nova`, na mesma thread.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn anotar(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    ROUBOS.set(ROUBOS.get() + 1);
}
