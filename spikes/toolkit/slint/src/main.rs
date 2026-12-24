use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[path = "../../../engine/src/engine.rs"]
mod engine;
#[path = "../../../engine/src/sym.rs"]
mod sym;

use engine::{Engine, Event};

use slint::{
    Color, ComponentHandle, Image, Model, ModelNotify, ModelRc, ModelTracker, Rgba8Pixel,
    SharedPixelBuffer, Timer, TimerMode, VecModel,
};
use spike_data::{Album, Theme as ThemeFile, time};

slint::slint! {
    #[edition = "1.19"]
    export { AppWindow, Theme, Input, CardData, GridRow, TrackData } from "src/ui.slint";
}

// About as many thumbnails as the GTK grid keeps alive, so the two compare fairly.
const ART_CACHE: usize = 300;

type Queue = Arc<(Mutex<VecDeque<(usize, PathBuf)>>, Condvar)>;

struct GridModel {
    albums: Rc<Vec<Album>>,
    columns: Cell<usize>,
    art: RefCell<HashMap<usize, Image>>,
    order: RefCell<VecDeque<usize>>,
    pending: RefCell<HashSet<usize>>,
    queue: Queue,
    notify: ModelNotify,
}

impl GridModel {
    fn card(&self, id: usize) -> CardData {
        let album = &self.albums[id];
        let art = self.art.borrow().get(&id).cloned();
        if art.is_some() {
            let mut order = self.order.borrow_mut();
            order.retain(|&i| i != id);
            order.push_back(id);
        } else if let Some(path) = album.art_path() {
            if self.pending.borrow_mut().insert(id) {
                let (queue, ready) = &*self.queue;
                queue.lock().unwrap().push_back((id, path));
                ready.notify_one();
            }
        }
        CardData {
            id: id as i32,
            title: album.title.as_str().into(),
            artist: album.display_artist().into(),
            year: if album.year > 0 { album.year.to_string().into() } else { "".into() },
            art: art.unwrap_or_default(),
            has_art: album.has_art,
        }
    }

    fn deliver(&self, id: usize, pixels: SharedPixelBuffer<Rgba8Pixel>) {
        self.pending.borrow_mut().remove(&id);
        self.art.borrow_mut().insert(id, Image::from_rgba8(pixels));
        let mut order = self.order.borrow_mut();
        order.push_back(id);
        while order.len() > ART_CACHE {
            if let Some(old) = order.pop_front() {
                self.art.borrow_mut().remove(&old);
            }
        }
        drop(order);
        self.notify.row_changed(id / self.columns.get());
    }

    fn set_columns(&self, columns: usize) {
        self.columns.set(columns.max(1));
        self.notify.reset();
    }
}

impl Model for GridModel {
    type Data = GridRow;

    fn row_count(&self) -> usize {
        self.albums.len().div_ceil(self.columns.get())
    }

    fn row_data(&self, row: usize) -> Option<GridRow> {
        let cols = self.columns.get();
        let start = row * cols;
        if start >= self.albums.len() {
            return None;
        }
        let end = (start + cols).min(self.albums.len());
        let cards: Vec<CardData> = (start..end).map(|i| self.card(i)).collect();
        Some(GridRow { cards: ModelRc::new(VecModel::from(cards)) })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

thread_local! {
    static GRID: RefCell<Option<Rc<GridModel>>> = const { RefCell::new(None) };
}

fn start_workers(queue: Queue, size: u32) {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    for _ in 0..n {
        let queue = queue.clone();
        std::thread::spawn(move || loop {
            let (id, path) = {
                let (lock, ready) = &*queue;
                let mut q = lock.lock().unwrap();
                while q.is_empty() {
                    q = ready.wait(q).unwrap();
                }
                q.pop_front().unwrap()
            };
            let Some((w, h, pixels)) = spike_data::load_thumbnail(&path, size) else { continue };
            let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, w, h);
            let _ = slint::invoke_from_event_loop(move || {
                GRID.with(|g| {
                    if let Some(grid) = g.borrow().as_ref() {
                        grid.deliver(id, buffer);
                    }
                });
            });
        });
    }
}

fn load_image(album: &Album, size: i32) -> Image {
    album
        .art_path()
        .and_then(|p| spike_data::load_thumbnail(&p, size as u32))
        .map(|(w, h, px)| Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&px, w, h)))
        .unwrap_or_default()
}

struct Player {
    albums: Rc<Vec<Album>>,
    sizes: (i32, i32),
    playing: Cell<Option<(usize, usize)>>,
    position: Cell<u32>,
    paused: Cell<bool>,
    detail_album: Cell<Option<usize>>,
    tracks: Rc<VecModel<TrackData>>,
    // SPIKE_PLAY_FILE: every track plays this file through the real engine.
    file: Option<PathBuf>,
    engine: RefCell<Option<(sym::SymEngine, Receiver<Event>)>>,
}

impl Player {
    fn play(&self, app: &AppWindow, album_id: usize, track: usize) {
        let album = &self.albums[album_id];
        let Some(t) = album.tracks.get(track) else { return };
        self.playing.set(Some((album_id, track)));
        self.position.set(0);
        self.paused.set(false);
        if let Some(file) = &self.file {
            self.engine.replace(None);
            let (tx, rx) = mpsc::channel();
            match sym::SymEngine::new(tx).and_then(|mut e| e.play(vec![file.clone()]).map(|_| e)) {
                Ok(e) => *self.engine.borrow_mut() = Some((e, rx)),
                Err(m) => eprintln!("engine: {m}"),
            }
        }
        let artist = if t.artist.is_empty() { album.display_artist() } else { &t.artist };
        app.set_now_title(t.title.as_str().into());
        app.set_now_subtitle(format!("{artist} - {}", album.title).into());
        app.set_now_art(load_image(album, self.sizes.0));
        app.set_now_has_art(album.has_art);
        app.set_playing(true);
        app.set_position(0.0);
        app.set_length(t.seconds as f32);
        app.set_position_text("0:00".into());
        app.set_length_text(time(t.seconds).into());
        self.mark_playing();
    }

    fn mark_playing(&self) {
        let playing = self.playing.get();
        let Some(album) = self.detail_album.get() else { return };
        for i in 0..self.tracks.row_count() {
            let mut row = self.tracks.row_data(i).unwrap();
            if !row.header.is_empty() {
                continue;
            }
            let on = playing == Some((album, row.index as usize));
            if row.playing != on {
                row.playing = on;
                self.tracks.set_row_data(i, row);
            }
        }
    }

    fn open_album(&self, app: &AppWindow, album_id: usize) {
        let album = &self.albums[album_id];
        let year = if album.year > 0 { format!(" - {}", album.year) } else { String::new() };
        app.set_detail_title(album.title.as_str().into());
        app.set_detail_byline(format!("{}{year}", album.display_artist()).into());
        app.set_detail_summary(album.summary().into());
        app.set_detail_art(load_image(album, self.sizes.1));
        app.set_detail_has_art(album.has_art);
        let mixed = album.mixed_artists();
        app.set_detail_mixed(mixed);
        let multi_disc = album.disc_count() > 1;
        let mut rows = Vec::new();
        let mut disc = 0;
        for (i, t) in album.tracks.iter().enumerate() {
            if multi_disc && t.disc != disc {
                disc = t.disc;
                rows.push(TrackData { header: format!("Disc {disc}").into(), ..Default::default() });
            }
            let who = if mixed { format!(", {}", t.artist) } else { String::new() };
            rows.push(TrackData {
                index: i as i32,
                header: "".into(),
                number: t.number.to_string().into(),
                title: t.title.as_str().into(),
                artist: t.artist.as_str().into(),
                time: time(t.seconds).into(),
                playing: false,
                name: format!("{} {}{who}, {}", t.number, t.title, time(t.seconds)).into(),
            });
        }
        self.tracks.set_vec(rows);
        self.detail_album.set(Some(album_id));
        self.mark_playing();
        app.set_show_detail(true);
    }

    fn step(&self, app: &AppWindow, by: isize) {
        if let Some((a, t)) = self.playing.get() {
            let next = t as isize + by;
            if next >= 0 && (next as usize) < self.albums[a].tracks.len() {
                self.play(app, a, next as usize);
            }
        }
    }

    fn tick(&self, app: &AppWindow) {
        let Some((a, t)) = self.playing.get() else { return };
        if self.paused.get() {
            return;
        }
        if let Some((_, rx)) = &*self.engine.borrow() {
            while let Ok(event) = rx.try_recv() {
                match event {
                    Event::Position(p) => self.position.set(p.as_secs() as u32),
                    Event::Error(m) => eprintln!("engine: {m}"),
                    _ => {}
                }
            }
            app.set_position(self.position.get() as f32);
            app.set_position_text(time(self.position.get()).into());
            return;
        }
        let pos = self.position.get() + 1;
        if pos >= self.albums[a].tracks[t].seconds {
            self.step(app, 1);
            return;
        }
        self.position.set(pos);
        app.set_position(pos as f32);
        app.set_position_text(time(pos).into());
    }
}

fn apply_theme(app: &AppWindow, t: &ThemeFile) {
    let g = app.global::<Theme>();
    let c = |k| {
        let (r, gr, b) = t.rgb(k);
        Color::from_rgb_u8(r, gr, b)
    };
    let n = |k| t.num(k) as f32;
    let s = |i| t.space(i) as f32;
    g.set_base_bg(c("base_bg"));
    g.set_raised_bg(c("raised_bg"));
    g.set_hover(c("hover"));
    g.set_selected(c("selected"));
    g.set_text(c("text"));
    g.set_muted(c("muted"));
    g.set_accent(c("accent"));
    g.set_on_accent(c("on_accent"));
    g.set_warning(c("warning"));
    g.set_font_family(t.str("font_family").into());
    let (r, gr, b) = t.rgb("base_bg");
    g.set_dark((r as u32 + gr as u32 + b as u32) < 384);
    g.set_font_small(n("font_small"));
    g.set_font_body(n("font_body"));
    g.set_font_subtitle(n("font_subtitle"));
    g.set_font_page(n("font_page"));
    g.set_font_header(n("font_header"));
    g.set_s0(s(0));
    g.set_s1(s(1));
    g.set_s2(s(2));
    g.set_s3(s(3));
    g.set_s4(s(4));
    g.set_s5(s(5));
    g.set_radius_small(n("radius_small"));
    g.set_radius_card(n("radius_card"));
    g.set_focus_width(n("focus_width"));
    g.set_focus_offset(n("focus_offset"));
    g.set_art_bar(n("art_bar"));
    g.set_art_card(n("art_card"));
    g.set_art_header(n("art_header"));
    g.set_topbar_height(n("topbar_height"));
    g.set_bottombar_height(n("bottombar_height"));
    g.set_sidebar_width(n("sidebar_width"));
    app.invoke_apply_scheme();
}

fn autoscroll(app: &AppWindow) {
    let weak = app.as_weak();
    Timer::single_shot(Duration::from_secs(2), move || {
        let timer = Rc::new(Timer::default());
        let keep = timer.clone();
        let weak = weak.clone();
        timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(app) = weak.upgrade() else { return };
            let range = app.get_grid_scroll_range();
            let next = app.get_grid_y() - app.get_grid_page() / 8.0;
            if -next >= range {
                app.set_grid_y(-range);
                eprintln!("autoscroll done");
                keep.stop();
            } else {
                app.set_grid_y(next);
            }
        });
        std::mem::forget(timer);
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (theme, path) = ThemeFile::from_env()?;
    eprintln!("theme: {}", path.display());
    let app = AppWindow::new()?;
    apply_theme(&app, &theme);

    let albums = Rc::new(spike_data::generate());
    let queue: Queue = Arc::new((Mutex::new(VecDeque::new()), Condvar::new()));
    start_workers(queue.clone(), theme.num("art_card") as u32);
    let grid = Rc::new(GridModel {
        albums: albums.clone(),
        columns: Cell::new(app.get_columns().max(1) as usize),
        art: RefCell::new(HashMap::new()),
        order: RefCell::new(VecDeque::new()),
        pending: RefCell::new(HashSet::new()),
        queue,
        notify: ModelNotify::default(),
    });
    GRID.with(|g| *g.borrow_mut() = Some(grid.clone()));
    app.set_grid_rows(ModelRc::from(grid.clone()));
    app.set_album_count(albums.len() as i32);
    let g = grid.clone();
    app.on_columns_changed(move |c| g.set_columns(c as usize));

    let tracks = Rc::new(VecModel::<TrackData>::default());
    app.set_tracks(ModelRc::from(tracks.clone()));
    let player = Rc::new(Player {
        albums,
        sizes: (theme.num("art_bar"), theme.num("art_header")),
        playing: Cell::new(None),
        position: Cell::new(0),
        paused: Cell::new(false),
        detail_album: Cell::new(None),
        tracks,
        file: std::env::var_os("SPIKE_PLAY_FILE").map(PathBuf::from),
        engine: RefCell::new(None),
    });

    let (p, w) = (player.clone(), app.as_weak());
    app.on_open_album(move |id| p.open_album(&w.unwrap(), id as usize));
    let (p, w) = (player.clone(), app.as_weak());
    app.on_forward(move || {
        if p.detail_album.get().is_some() {
            w.unwrap().set_show_detail(true);
        }
    });
    let w = app.as_weak();
    app.global::<Input>().on_back(move || w.unwrap().set_show_detail(false));
    let w = app.as_weak();
    app.global::<Input>().on_forward(move || w.unwrap().invoke_forward());
    let (p, w) = (player.clone(), app.as_weak());
    app.on_play_track(move |i| {
        if let Some(a) = p.detail_album.get() {
            p.play(&w.unwrap(), a, i as usize);
        }
    });
    let (p, w) = (player.clone(), app.as_weak());
    app.on_play_album(move || {
        if let Some(a) = p.detail_album.get() {
            p.play(&w.unwrap(), a, 0);
        }
    });
    let (p, w) = (player.clone(), app.as_weak());
    app.on_shuffle_album(move || {
        if let Some(a) = p.detail_album.get() {
            let n = p.albums[a].tracks.len();
            let pick = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as usize)
                .unwrap_or(0);
            p.play(&w.unwrap(), a, pick % n);
        }
    });
    let (p, w) = (player.clone(), app.as_weak());
    app.on_toggle_play(move || {
        let app = w.unwrap();
        match p.playing.get() {
            None => p.play(&app, 0, 0),
            Some(_) => {
                p.paused.set(!p.paused.get());
                app.set_playing(!p.paused.get());
                if let Some((e, _)) = &mut *p.engine.borrow_mut() {
                    if p.paused.get() { e.pause() } else { e.resume() }
                }
            }
        }
    });
    let (p, w) = (player.clone(), app.as_weak());
    app.on_previous(move || p.step(&w.unwrap(), -1));
    let (p, w) = (player.clone(), app.as_weak());
    let skipped = Cell::new(0);
    app.on_next(move || {
        let app = w.unwrap();
        p.step(&app, 1);
        skipped.set(skipped.get() + 1);
        app.set_status_text(format!("Skipped broken.mp3 ({})", skipped.get()).into());
    });
    let (p, w) = (player.clone(), app.as_weak());
    app.on_seek(move |v| {
        p.position.set(v as u32);
        w.unwrap().set_position_text(time(v as u32).into());
    });

    let ticker = Timer::default();
    let (p, w) = (player.clone(), app.as_weak());
    ticker.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(app) = w.upgrade() {
            p.tick(&app);
        }
    });

    if std::env::var_os("SPIKE_AUTOSCROLL").is_some() {
        autoscroll(&app);
    }
    app.run()?;
    Ok(())
}
