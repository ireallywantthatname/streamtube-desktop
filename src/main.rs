mod api;
mod assets;
mod display;
mod downloads;
mod events;
mod feed;
mod i18n;
mod import;
mod incognito;
mod lan_cast;
mod links;
mod locale;
mod media_session;
mod mpris;
mod perf;
mod player;
mod recommend;
mod store;
mod tray;
mod ui;
mod updater;

use rune::{App, AppSpec};
use ui::state::AppState;

fn saved_window_size() -> (f32, f32) {
    if let Some(v) =
        store::kv_get("window").and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    {
        let w = v.get("w").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
        let h = v.get("h").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
        if w >= 720.0 && h >= 480.0 {
            return (w, h);
        }
    }
    (1440.0, 900.0)
}

fn main() {
    perf::mark("main");
    unsafe {
        std::env::set_var("no_proxy", "127.0.0.1,localhost,::1");
        std::env::set_var("NO_PROXY", "127.0.0.1,localhost,::1");
    }
    let arg = std::env::args().nth(1).unwrap_or_default();
    if !arg.starts_with("--") && !display::relaunched() && links::forward_to_running(&arg) {
        return;
    }
    store::init();
    api::web::sweep_cookie_files();
    perf::mark("store");
    display::choose();
    perf::init();
    links::listen();
    perf::mark("display");

    let size = saved_window_size();
    let spec = AppSpec {
        min_size: Some((720.0, 480.0)),
        setup: Some(ui::app::setup),
        poll: Some(ui::app::poll),
        on_key: Some(ui::app::on_key),
        ..AppSpec::new("Stream Tube", size, AppState::new, ui::app::view)
    };

    let app = App::new(spec)
        .app_id("streamtube")
        .unfocused_fps(0.0)
        .media_keys()
        .keep_running()
        .on_frame_drawn(|_| crate::display::mark_drawn())
        .on_window_geometry(ui::app::on_window_geometry)
        .on_key_capture(ui::app::on_key_capture)
        .on_key_up_capture(ui::app::on_key_up)
        .on_close_request(ui::app::on_close_request)
        .on_quit(|s: &mut AppState, tx| ui::app::flush_on_exit(s, tx));

    let handle = app.handle();
    app.init(move || {
        let mut st = AppState::new();
        st.app_handle = Some(handle);
        st.viewport = size;
        st
    })
    .run();
}
