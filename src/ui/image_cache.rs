use parking_lot::Mutex;
use rune::{Image, ImageCache, Pixels, Waker};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock, mpsc};

const MAX_URLS: usize = 360;
const FALLBACK_MAX_W: u32 = 854;
const FALLBACK_MAX_H: u32 = 480;

struct LoaderState {
    cache: Option<Arc<ImageCache>>,
    images: HashMap<String, Image>,
    fallback: HashMap<String, Pixels>,
    order: VecDeque<String>,
    pending: HashMap<String, Pixels>,
    icons: HashMap<String, Image>,
}

static STATE: OnceLock<Mutex<LoaderState>> = OnceLock::new();
static FETCH_TX: OnceLock<mpsc::Sender<(String, Pixels)>> = OnceLock::new();

fn state() -> &'static Mutex<LoaderState> {
    STATE.get_or_init(|| {
        Mutex::new(LoaderState {
            cache: None,
            images: HashMap::new(),
            fallback: HashMap::new(),
            order: VecDeque::new(),
            pending: HashMap::new(),
            icons: HashMap::new(),
        })
    })
}

fn touch_lru(order: &mut VecDeque<String>, url: &str) {
    if let Some(pos) = order.iter().position(|u| u == url) {
        order.remove(pos);
    }
    order.push_back(url.to_string());
}

fn evict_over(st: &mut LoaderState, max: usize) {
    while st.order.len() > max {
        if let Some(old) = st.order.pop_front() {
            st.images.remove(&old);
            st.fallback.remove(&old);
        }
    }
}

pub fn init(waker: Waker) {
    let mut s = state().lock();
    if s.cache.is_none() {
        s.cache = Some(Arc::new(ImageCache::new(waker)));
    }
}

fn ensure_workers() -> &'static mpsc::Sender<(String, Pixels)> {
    FETCH_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<(String, Pixels)>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..8 {
            let rx = rx.clone();
            let _ = std::thread::Builder::new()
                .name("img-fetch".into())
                .spawn(move || loop {
                    let job = rx.lock().recv();
                    let Ok((url, pixels)) = job else { break };
                    let Ok(bytes) = crate::api::http::get_bytes(&url, &[]) else {
                        state().lock().pending.remove(&url);
                        continue;
                    };
                    let cache = state().lock().cache.clone();
                    if let Some(cache) = cache {
                        let img = cache.load(Arc::<[u8]>::from(bytes));
                        let mut st = state().lock();
                        st.pending.remove(&url);
                        st.images.insert(url.clone(), img);
                        touch_lru(&mut st.order, &url);
                        evict_over(&mut st, MAX_URLS);
                        crate::events::refresh();
                    } else if let Ok(mut decoded) = image::load_from_memory(&bytes) {
                        if decoded.width() > FALLBACK_MAX_W || decoded.height() > FALLBACK_MAX_H {
                            decoded = decoded.thumbnail(FALLBACK_MAX_W, FALLBACK_MAX_H);
                        }
                        let rgba = decoded.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        pixels.set(w, h, rgba.into_raw());
                        let mut st = state().lock();
                        st.pending.remove(&url);
                        st.fallback.insert(url.clone(), pixels);
                        touch_lru(&mut st.order, &url);
                        evict_over(&mut st, MAX_URLS);
                        crate::events::refresh();
                    } else {
                        state().lock().pending.remove(&url);
                    }
                });
        }
        tx
    })
}

pub fn url_pixels(url: &str) -> Option<Pixels> {
    if url.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
        return None;
    }
    let mut st = state().lock();
    if let Some(px) = st.images.get(url).map(|img| img.pixels().clone()) {
        touch_lru(&mut st.order, url);
        return Some(px);
    }
    if let Some(px) = st.fallback.get(url).cloned() {
        touch_lru(&mut st.order, url);
        return Some(px);
    }
    if let Some(px) = st.pending.get(url) {
        return Some(px.clone());
    }
    let px = Pixels::new();
    st.pending.insert(url.to_string(), px.clone());
    drop(st);
    let _ = ensure_workers().send((url.to_string(), px.clone()));
    Some(px)
}

pub fn icon_pixels(name: &str) -> Option<Pixels> {
    let mut st = state().lock();
    if let Some(img) = st.icons.get(name) {
        return Some(img.pixels().clone());
    }
    let svg = crate::assets::icon_svg(name)?;
    let cache = st.cache.clone()?;
    let img = cache.svg(Arc::<[u8]>::from(svg.into_bytes()), 24.0, 2.0);
    let px = img.pixels().clone();
    st.icons.insert(name.to_string(), img);
    Some(px)
}

pub fn clear_old() {
    let mut st = state().lock();
    evict_over(&mut st, 160);
}
