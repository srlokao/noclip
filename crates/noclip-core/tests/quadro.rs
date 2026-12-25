#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::time::Duration;

use noclip_core::contrato::{Area, Frame, Pattern, Rect, UIElement};
use noclip_core::elementos::compact_list;
use noclip_core::quadro::{
    MASK_COLOR_RGB, SAME_PATCH_RADIUS, SettleConfig, SettleError, base64, changed_blocks, crop_box,
    draw_som, frames_similar, mask, preview_size, same_patch, settle, state_fingerprint, thumbnail,
};

const W: u32 = 1280;
const H: u32 = 720;

fn solid_frame(w: u32, h: u32, rgb: [u8; 3]) -> Frame {
    let n = (w * h) as usize;
    let mut bgrx = vec![0u8; n * 4];
    for px in bgrx.as_chunks_mut::<4>().0 {
        px[0] = rgb[2];
        px[1] = rgb[1];
        px[2] = rgb[0];
        px[3] = 255;
    }
    Frame {
        width: w,
        height: h,
        bgrx,
    }
}

fn fill_rect(frame: &mut Frame, x0: u32, y0: u32, x1: u32, y1: u32, rgb: [u8; 3]) {
    let x1 = x1.min(frame.width);
    let y1 = y1.min(frame.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let idx = (y as usize * frame.width as usize + x as usize) * 4;
            frame.bgrx[idx] = rgb[2];
            frame.bgrx[idx + 1] = rgb[1];
            frame.bgrx[idx + 2] = rgb[0];
            frame.bgrx[idx + 3] = 255;
        }
    }
}

fn screen(color: [u8; 3], box_rect: Option<(u32, u32, u32, u32)>, fill: [u8; 3]) -> Frame {
    let mut f = solid_frame(W, H, color);
    if let Some((x0, y0, x1, y1)) = box_rect {
        fill_rect(&mut f, x0, y0, x1, y1, fill);
    }
    f
}

fn screen_default() -> Frame {
    screen([240, 240, 240], None, [20, 20, 20])
}

fn pixel_rgb(frame: &Frame, x: u32, y: u32) -> [u8; 3] {
    let idx = (y as usize * frame.width as usize + x as usize) * 4;
    [frame.bgrx[idx + 2], frame.bgrx[idx + 1], frame.bgrx[idx]]
}

fn video_frame(share: f64, i: usize) -> Frame {
    let width = (W as f64 * share) as u32;
    screen(
        [240, 240, 240],
        Some((0, 0, width, H)),
        [((i * 90) % 256) as u8, ((i * 50) % 256) as u8, 120],
    )
}

fn run_settle_fake_clock<F>(
    prev: &Frame,
    cfg: SettleConfig,
    mut grab_at: F,
) -> (Frame, bool, u64, usize)
where
    F: FnMut(u64, usize) -> Frame,
{
    let clock_ms = Cell::new(0u64);
    let grabs = Cell::new(0usize);
    let (frame, changed) = settle::<(), _, _, _, fn() -> Option<bool>>(
        prev,
        cfg,
        || {
            let n = grabs.get();
            grabs.set(n + 1);
            Ok(grab_at(clock_ms.get(), n))
        },
        || Duration::from_millis(clock_ms.get()),
        |dur| {
            clock_ms.set(clock_ms.get() + dur.as_millis() as u64);
            true
        },
        None,
    )
    .expect("settle não deveria falhar");
    (frame, changed, clock_ms.get(), grabs.get())
}

// ---------------------------------------------------------------------------
// Settle (test_windows.py)
// ---------------------------------------------------------------------------

#[test]
fn test_nothing_changes_waits_the_grace_and_reports_it() {
    let prev = screen_default();
    let (_, changed, ms, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 2000,
            poll_ms: 20,
        },
        |_, _| screen_default(),
    );
    assert!(!changed);
    assert!(ms >= 240);
    assert!(ms < 1000);
}

#[test]
fn test_change_then_still_returns_early() {
    let prev = screen_default();
    let after = screen([240, 240, 240], Some((100, 100, 400, 300)), [20, 20, 20]);
    let (img, changed, ms, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 2000,
            poll_ms: 20,
        },
        |_, _| after.clone(),
    );
    assert!(changed);
    assert_eq!(img, after);
    assert!(ms >= 60);
    assert!(ms < 240);
}

#[test]
fn test_small_change_is_seen() {
    let prev = screen_default();
    let after = screen([240, 240, 240], Some((600, 300, 614, 314)), [20, 20, 20]);
    let (_, changed, _, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 600,
            poll_ms: 20,
        },
        |_, _| after.clone(),
    );
    assert!(changed);
}

#[test]
fn test_slow_reaction_is_not_missed() {
    let prev = screen_default();
    let late_frame = screen([240, 240, 240], Some((0, 0, 900, 600)), [20, 20, 20]);
    let (_, changed, _, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 2000,
            poll_ms: 20,
        },
        |now_ms, _| {
            if now_ms > 150 {
                late_frame.clone()
            } else {
                screen_default()
            }
        },
    );
    assert!(changed);
}

#[test]
fn test_video_in_a_region_does_not_block() {
    let prev = screen_default();
    for share in [0.05, 0.35] {
        let (_, changed, ms, _) = run_settle_fake_clock(
            &prev,
            SettleConfig {
                min_ms: 60,
                max_ms: 4000,
                poll_ms: 30,
            },
            |_, i| video_frame(share, i),
        );
        assert!(changed, "share={share}");
        assert!(ms < 1500, "share={share} ms={ms}");
    }
}

#[test]
fn test_whole_screen_in_motion_waits_until_the_limit() {
    let prev = screen_default();
    let (_, changed, ms, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 500,
            poll_ms: 20,
        },
        |_, i| video_frame(1.0, i),
    );
    assert!(changed);
    assert!(ms >= 500);
}

#[test]
fn test_size_change_counts_as_change() {
    let prev = screen_default();
    let smaller = solid_frame(640, 480, [240, 240, 240]);
    let (_, changed, _, _) = run_settle_fake_clock(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 600,
            poll_ms: 20,
        },
        |_, _| smaller.clone(),
    );
    assert!(changed);
}

#[test]
fn test_guard_cancels() {
    let prev = screen_default();
    let clock_ms = Cell::new(0u64);
    let waits = Cell::new(0usize);
    let res = settle::<(), _, _, _, fn() -> Option<bool>>(
        &prev,
        SettleConfig {
            min_ms: 60,
            max_ms: 5000,
            poll_ms: 500,
        },
        || Ok(screen_default()),
        || Duration::from_millis(clock_ms.get()),
        |dur| {
            if dur > Duration::ZERO {
                waits.set(waits.get() + 1);
                // Simula cancelamento imediato durante a primeira espera (em 50ms), sem consultar a cada 20ms.
                clock_ms.set(clock_ms.get() + 50);
                return false;
            }
            true
        },
        None,
    );
    assert_eq!(res, Err(SettleError::Cancelled));
    assert_eq!(waits.get(), 1);
    assert!(clock_ms.get() < 200);
}

#[test]
fn test_settle_capture_error_propagates() {
    let prev = screen_default();
    let clock_ms = Cell::new(0u64);
    let res = settle::<&str, _, _, _, fn() -> Option<bool>>(
        &prev,
        SettleConfig::default(),
        || Err("sessão bloqueada"),
        || Duration::from_millis(clock_ms.get()),
        |_| true,
        None,
    );
    assert_eq!(res, Err(SettleError::Capture("sessão bloqueada")));
}

#[test]
fn test_settle_with_change_hint_skips_grabs_and_keeps_same_decision() {
    let prev = screen_default();
    let after = screen([240, 240, 240], Some((100, 100, 400, 300)), [20, 20, 20]);
    let cfg = SettleConfig {
        min_ms: 60,
        max_ms: 2000,
        poll_ms: 45,
    };

    // Caso 1: nada muda -> 0 fotos com aviso Some(false), mesma decisão (false)
    let clock1 = Cell::new(0u64);
    let grabs1 = Cell::new(0usize);
    let (f1, c1) = settle::<(), _, _, _, _>(
        &prev,
        cfg,
        || {
            grabs1.set(grabs1.get() + 1);
            Ok(screen_default())
        },
        || Duration::from_millis(clock1.get()),
        |d| {
            clock1.set(clock1.get() + d.as_millis() as u64);
            true
        },
        Some(|| Some(false)),
    )
    .unwrap();
    assert!(!c1);
    assert_eq!(grabs1.get(), 0);
    assert_eq!(f1, prev);

    // Caso 2: muda em t=0 e depois para -> 1 foto com aviso, mesma decisão (true)
    let clock2 = Cell::new(0u64);
    let grabs2 = Cell::new(0usize);
    let first = Cell::new(true);
    let (f2, c2) = settle::<(), _, _, _, _>(
        &prev,
        cfg,
        || {
            grabs2.set(grabs2.get() + 1);
            Ok(after.clone())
        },
        || Duration::from_millis(clock2.get()),
        |d| {
            clock2.set(clock2.get() + d.as_millis() as u64);
            true
        },
        Some(|| {
            if first.replace(false) {
                Some(true)
            } else {
                Some(false)
            }
        }),
    )
    .unwrap();
    assert!(c2);
    assert_eq!(grabs2.get(), 1);
    assert_eq!(f2, after);
}

// ---------------------------------------------------------------------------
// SamePatch (test_windows.py)
// ---------------------------------------------------------------------------

#[test]
fn test_identical_and_far_changes() {
    let base = screen_default();
    assert!(same_patch(
        &base,
        &base.clone(),
        (300, 300),
        SAME_PATCH_RADIUS
    ));
    let far = screen([240, 240, 240], Some((800, 500, 900, 600)), [20, 20, 20]);
    assert!(same_patch(&base, &far, (300, 300), SAME_PATCH_RADIUS));
}

#[test]
fn test_target_changes() {
    let base = screen_default();
    let hit = screen([240, 240, 240], Some((295, 295, 306, 306)), [20, 20, 20]);
    assert!(!same_patch(&base, &hit, (300, 300), SAME_PATCH_RADIUS));
    let darker = screen([200, 200, 200], None, [20, 20, 20]);
    assert!(!same_patch(&base, &darker, (300, 300), SAME_PATCH_RADIUS));
}

#[test]
fn test_blinking_caret_and_noise_are_ignored() {
    let base = screen_default();
    let caret = screen([240, 240, 240], Some((305, 290, 306, 309)), [20, 20, 20]);
    assert!(same_patch(&base, &caret, (300, 300), SAME_PATCH_RADIUS));
    let noise = screen([236, 236, 236], None, [20, 20, 20]);
    assert!(same_patch(&base, &noise, (300, 300), SAME_PATCH_RADIUS));
}

#[test]
fn test_bad_input() {
    let base = screen_default();
    assert!(!same_patch(
        &base,
        &solid_frame(10, 10, [0, 0, 0]),
        (1, 1),
        SAME_PATCH_RADIUS
    ));
    assert!(!same_patch(&base, &base, (5000, 1), SAME_PATCH_RADIUS));
    assert!(same_patch(&base, &base, (0, 0), SAME_PATCH_RADIUS));
}

// ---------------------------------------------------------------------------
// CaptureMaskTests (test_interface.py)
// ---------------------------------------------------------------------------

#[test]
fn test_capsule_is_painted_flat_only_when_there_is_a_mask() {
    let capture_rect = Rect {
        left: 100,
        top: 100,
        right: 200,
        bottom: 200,
    };
    let mut img = solid_frame(100, 100, [255, 0, 0]);
    mask(
        &mut img,
        capture_rect,
        Rect {
            left: 150,
            top: 50,
            right: 400,
            bottom: 120,
        },
    );
    assert_eq!(pixel_rgb(&img, 49, 10), [255, 0, 0]);
    assert_eq!(pixel_rgb(&img, 50, 19), MASK_COLOR_RGB);
    assert_eq!(pixel_rgb(&img, 50, 20), [255, 0, 0]);

    let mut away = solid_frame(100, 100, [255, 0, 0]);
    mask(
        &mut away,
        capture_rect,
        Rect {
            left: 300,
            top: 300,
            right: 400,
            bottom: 400,
        },
    );
    assert_eq!(away, solid_frame(100, 100, [255, 0, 0]));
}

// ---------------------------------------------------------------------------
// test_uia_som_and_compact_list (test_v2.py)
// ---------------------------------------------------------------------------

#[test]
fn test_uia_som_and_compact_list() {
    let el = UIElement {
        element_id: 1,
        role: "Button".to_owned(),
        name: "Avançar".to_owned(),
        rect: Rect {
            left: 200,
            top: 200,
            right: 320,
            bottom: 250,
        },
        rel_rect: Rect {
            left: 100,
            top: 100,
            right: 220,
            bottom: 150,
        },
        clickable: Some((260, 225)),
        patterns: vec![Pattern::Invoke],
        password: false,
        runtime_id: vec![1, 2],
    };
    let txt = compact_list(std::slice::from_ref(&el), None);
    assert!(txt.contains("[1] Button"));
    assert!(txt.contains("Avançar"));

    let base = solid_frame(400, 300, [255, 255, 255]);
    let mut marked = base.clone();
    draw_som(&mut marked, &[el], (100, 100), None);
    assert_eq!((marked.width, marked.height), (base.width, base.height));
    assert_ne!(base.bgrx, marked.bgrx);
    assert!(!same_patch(&base, &marked, (100, 100), SAME_PATCH_RADIUS));
}

// ---------------------------------------------------------------------------
// Demais funções puras: preview_size, crop_box, frames_similar, state_fingerprint, base64
// ---------------------------------------------------------------------------

#[test]
fn test_preview_size_crop_box_fingerprint_and_base64() {
    assert_eq!(preview_size(1600, 900, 1280, 900), (1280, 720));
    assert_eq!(preview_size(800, 600, 1280, 900), (800, 600));
    assert_eq!(
        crop_box(
            2000,
            1200,
            Area {
                x1: 450,
                y1: 450,
                x2: 550,
                y2: 550
            }
        ),
        Some(Rect {
            left: 900,
            top: 540,
            right: 1100,
            bottom: 660
        })
    );
    assert_eq!(
        crop_box(
            1,
            100,
            Area {
                x1: 0,
                y1: 0,
                x2: 500,
                y2: 500
            }
        ),
        None
    );

    let a = solid_frame(111, 73, [120, 80, 40]);
    let b = solid_frame(111, 73, [120, 80, 40]);
    assert!(frames_similar(&a, &b));
    let t = thumbnail(&a);
    assert_eq!(t.len(), 320 * 180);
    assert_eq!(changed_blocks(&t, &t).iter().filter(|&&x| x).count(), 0);
    let fp = state_fingerprint(&a);
    assert!(fp.iter().all(|&v| v == fp[0]));

    assert_eq!(base64(b""), "");
    assert_eq!(base64(b"f"), "Zg==");
    assert_eq!(base64(b"fo"), "Zm8=");
    assert_eq!(base64(b"foo"), "Zm9v");
    assert_eq!(base64(b"foobar"), "Zm9vYmFy");
}
