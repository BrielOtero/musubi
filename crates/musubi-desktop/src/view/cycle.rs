//! `cycle=N` in `MUSUBI_SCENE`: closes and reopens the window N times for
//! scripts/memory-test.sh, which waits on the `memory cycle <i>: closed` log line. Unlike the
//! other scene keys it works in release builds: the test measures an optimised build.

use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui::App;

use crate::model::AppModel;

/// Long enough for the window to draw and settle, and for the script to measure a second
/// after each close.
const EVERY: Duration = Duration::from_secs(3);

fn cycles() -> Option<u32> {
    static CYCLES: OnceLock<Option<u32>> = OnceLock::new();
    *CYCLES.get_or_init(|| {
        let scene = std::env::var("MUSUBI_SCENE").ok()?;
        scene
            .split(',')
            .find_map(|pair| pair.trim().strip_prefix("cycle=")?.trim().parse().ok())
    })
}

/// Starts the cycles when asked, once a run: a window opened again must not start more.
pub(super) fn after_first_frame(cx: &mut App) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    let Some(cycles) = cycles() else {
        return;
    };
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    tracing::info!(cycles, "memory cycles: closing and opening the window");
    cx.spawn(async move |cx| {
        for cycle in 1..=cycles {
            cx.background_executor().timer(EVERY).await;
            cx.update(|cx| {
                let window = cx.global::<AppModel>().0.read(cx).window;
                if let Some(window) = window {
                    let _ = window.update(cx, |_, window, _| window.remove_window());
                }
            });
            tracing::info!("memory cycle {cycle}: closed");
            cx.background_executor().timer(EVERY).await;
            cx.update(crate::open_window);
        }
    })
    .detach();
}
