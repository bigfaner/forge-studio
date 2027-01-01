use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::{Context, Task};

use super::Studio;

static DB_WATCH_GEN: AtomicU64 = AtomicU64::new(0);
const DB_WATCH_INTERVAL: Duration = Duration::from_secs(2);

#[cfg(test)]
pub(super) fn current_generation() -> u64 {
    DB_WATCH_GEN.load(Ordering::SeqCst)
}

/// 全局只允许一个 2s 轮询协程：每次启动递增代际令牌，旧协程自动退出。
pub(super) fn spawn_global_db_watch(cx: &mut Context<Studio>) -> Task<()> {
    let generation = DB_WATCH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    cx.spawn(async move |studio, cx| {
        loop {
            cx.background_executor().timer(DB_WATCH_INTERVAL).await;
            if generation != DB_WATCH_GEN.load(Ordering::SeqCst) {
                break;
            }
            let ok = studio
                .update(cx, |studio, cx| {
                    let active = cx.active_window().is_some();
                    studio.poll_db_once(active, cx);
                })
                .is_ok();
            if !ok {
                break;
            }
        }
    })
}
