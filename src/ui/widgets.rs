use super::state::AppState;
use super::{Pal, icon};
use rune::tok::motion;
use rune::{Color, Cursor, El, Tx, el, row, text};

pub fn icon_btn(
    key: impl Into<String>,
    name: &str,
    label: &str,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    el().key(key.into())
        .role("button")
        .label(label)
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .cursor(Cursor::Pointer)
        .hover(p.hover)
        .press(p.pressed)
        .motion(motion::SNAPPY)
        .on_press(on_press)
        .child(icon(name, 18.0, p.text))
}

pub fn pill_btn(
    key: impl Into<String>,
    label: impl Into<String>,
    icon_name: Option<&str>,
    active: bool,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let label = label.into();
    let bg = if active { p.chip_active_bg } else { p.chip };
    let fg = if active { p.chip_active_fg } else { p.text };
    let mut r = row()
        .key(key.into())
        .role("button")
        .label(label.clone())
        .h(34.0)
        .px(14.0)
        .gap(6.0)
        .center_y()
        .radius(17.0)
        .fill(bg)
        .hover(if active { bg } else { p.hover })
        .press(p.pressed)
        .cursor(Cursor::Pointer)
        .motion(motion::SNAPPY)
        .on_press(on_press);
    if let Some(ic) = icon_name {
        r = r.child(icon(ic, 16.0, fg));
    }
    r.child(text(label).font(p.font(13.0, 500.0)).color(fg).a11y_hidden())
}

pub fn accent_btn(
    key: impl Into<String>,
    label: impl Into<String>,
    p: Pal,
    on_press: impl Fn(&mut AppState, &mut Tx) + 'static,
) -> El {
    let label = label.into();
    row()
        .key(key.into())
        .role("button")
        .label(label.clone())
        .h(34.0)
        .px(16.0)
        .gap(6.0)
        .center()
        .radius(17.0)
        .fill(p.accent)
        .hover(p.accent.mix(Color::WHITE, 0.12))
        .press(p.accent.mix(Color::BLACK, 0.15))
        .cursor(Cursor::Pointer)
        .motion(motion::SNAPPY)
        .on_press(on_press)
        .child(text(label).font(p.font(13.0, 600.0)).color(Color::WHITE).a11y_hidden())
}

pub fn badge(label: impl Into<String>, bg: Color, fg: Color, p: Pal) -> El {
    el().px(6.0)
        .py(2.0)
        .radius(4.0)
        .fill(bg)
        .child(text(label.into()).font(p.caption()).color(fg))
}

pub fn toggle_switch(key: impl Into<String>, on: bool, p: Pal, on_press: impl Fn(&mut AppState, &mut Tx) + 'static) -> El {
    let (w, h, k) = (40.0, 22.0, 18.0);
    let inset = (h - k) / 2.0;
    el().key(key.into())
        .role("switch")
        .checked(on)
        .size(w, h)
        .radius(h / 2.0)
        .fill(if on { p.accent } else { p.border })
        .cursor(Cursor::Pointer)
        .motion(motion::SNAPPY)
        .on_press(on_press)
        .child(
            el().key("knob")
                .size(k, k)
                .absolute(if on { w - k - inset } else { inset }, inset)
                .radius(k / 2.0)
                .fill(Color::WHITE)
                .a11y_hidden(),
        )
}

pub fn empty_state(title: &str, subtitle: &str, p: Pal) -> El {
    rune::col()
        .w_full()
        .py(64.0)
        .gap(8.0)
        .center()
        .child(text(title).font(p.title()).color(p.text))
        .child(text(subtitle).font(p.body()).color(p.text2))
}
