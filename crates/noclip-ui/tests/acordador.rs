use noclip_ui::janela::Capsula;
use std::{
    cell::Cell,
    collections::VecDeque,
    rc::Rc,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, SendMessageW, WM_NULL,
    },
};
static EXCLUSIVO: Mutex<()> = Mutex::new(());
const LIMITE: Duration = Duration::from_secs(2);
#[test]
fn integracao_fila() {
    let _guarda = EXCLUSIVO.lock().unwrap();
    let c = Capsula::criar_com_opcoes(Default::default()).unwrap();
    let fila = Arc::new(Mutex::new(VecDeque::<(usize, usize)>::new()));
    let contagem = Rc::new(Cell::new([0; 2]));
    let f = fila.clone();
    let n = contagem.clone();
    c.ao_acordar(move |_| {
        let mut atual = n.get();
        for (id, i) in f.lock().unwrap().drain(..) {
            assert_eq!(atual[id], i);
            atual[id] += 1;
        }
        n.set(atual);
    });
    let produtores = [0, 1].map(|id| {
        let a = c.acordador();
        let f = fila.clone();
        thread::spawn(move || {
            for i in 0..500 {
                f.lock().unwrap().push_back((id, i));
                a.acordar();
            }
        })
    });
    assert!(c.atender_ate(LIMITE, || contagem.get() == [500, 500]));
    for p in produtores {
        p.join().unwrap();
    }
}
/// Quem atende pode atender mensagens no meio (abrir uma janela, por exemplo).
#[test]
fn aviso_no_meio_do_atendimento_nao_se_perde() {
    let _guarda = EXCLUSIVO.lock().unwrap();
    let c = Capsula::criar_com_opcoes(Default::default()).unwrap();
    let vezes = Rc::new(Cell::new(0));
    let n = vezes.clone();
    let a = c.acordador();
    c.ao_acordar(move |_| {
        n.set(n.get() + 1);
        if n.get() == 1 {
            a.acordar();
            let mut msg = MSG::default();
            // SAFETY: esvazia a fila desta thread; `msg` é gravável.
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                // SAFETY: mensagem retirada da fila desta thread.
                unsafe { DispatchMessageW(&msg) };
            }
        }
    });
    c.acordador().acordar();
    assert!(c.atender_ate(LIMITE, || vezes.get() == 2));
}

#[test]
fn integracao_espera() {
    let _guarda = EXCLUSIVO.lock().unwrap();
    let c = Capsula::criar_com_opcoes(Default::default()).unwrap();
    assert_eq!(
        c.janelas(),
        [
            c.hwnd_desenho().0 as isize,
            c.hwnd_entrada().0 as isize,
            c.hwnd_campo().0 as isize
        ]
    );
    // SAFETY: apenas a fila desta thread de teste.
    unsafe { PostQuitMessage(0) };
    c.executar_laco();
    // SAFETY: simula outro encerramento durante a espera.
    unsafe { PostQuitMessage(0) };
    let prazo = Duration::from_millis(30);
    let inicio = Instant::now();
    assert!(!c.atender_ate(prazo, || false));
    assert!((prazo..prazo + Duration::from_millis(50)).contains(&inicio.elapsed()));
    let pronto = Rc::new(Cell::new(false));
    let p = pronto.clone();
    c.ao_acordar(move |_| p.set(true));
    let a = c.acordador();
    let h = c.janelas()[1];
    let t = thread::spawn(move || {
        thread::sleep(prazo);
        // SAFETY: mensagem vazia para a nossa janela, viva ate o join.
        unsafe { SendMessageW(HWND(h as _), WM_NULL, Some(WPARAM(0)), Some(LPARAM(0))) };
        thread::sleep(prazo);
        let inicio = Instant::now();
        a.acordar();
        inicio
    });
    assert!(c.atender_ate(LIMITE, || pronto.get()));
    let fim = Instant::now();
    assert!(fim.duration_since(t.join().unwrap()) < Duration::from_millis(50));
}
