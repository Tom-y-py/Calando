use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use spike_data::{Album, Theme, time};

struct Bar {
    art: gtk::Picture,
    no_art: gtk::Label,
    title: gtk::Label,
    subtitle: gtk::Label,
    play: gtk::Button,
    seek: gtk::Scale,
    position: gtk::Label,
    length: gtk::Label,
}

struct DetailRow {
    track: usize,
    row: gtk::ListBoxRow,
    number: gtk::Label,
}

struct App {
    albums: Vec<Album>,
    theme: Theme,
    stack: gtk::Stack,
    grid_scroll: gtk::ScrolledWindow,
    detail_scroll: gtk::ScrolledWindow,
    bar: Bar,
    playing: Cell<Option<(usize, usize)>>,
    position: Cell<u32>,
    paused: Cell<bool>,
    detail_album: Cell<Option<usize>>,
    detail_rows: RefCell<Vec<DetailRow>>,
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    l.set_xalign(0.0);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

fn cut(l: &gtk::Label, lines: i32) {
    l.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if lines > 1 {
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_lines(lines);
    }
    l.set_max_width_chars(1);
    l.set_hexpand(true);
}

fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(name));
    b.update_property(&[gtk::accessible::Property::Label(name)]);
    b
}

fn text_button(text: &str) -> gtk::Button {
    gtk::Button::with_label(text)
}

// The art loader checks the widget name on completion so a recycled card does
// not show art that finished loading for the album it held before.
fn load_art(picture: &gtk::Picture, album: &Album, size: u32) {
    let token = format!("art-{}", album.id);
    picture.set_widget_name(&token);
    picture.set_paintable(None::<&gdk::Paintable>);
    let Some(path) = album.art_path() else { return };
    let picture = picture.downgrade();
    glib::spawn_future_local(async move {
        let loaded = gio::spawn_blocking(move || spike_data::load_thumbnail(&path, size))
            .await
            .ok()
            .flatten();
        let (Some(picture), Some((w, h, pixels))) = (picture.upgrade(), loaded) else { return };
        if picture.widget_name() != token {
            return;
        }
        let texture = gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            gdk::MemoryFormat::R8g8b8a8,
            &glib::Bytes::from_owned(pixels),
            (w * 4) as usize,
        );
        picture.set_paintable(Some(&texture));
    });
}

fn art_box(size: i32) -> (gtk::Overlay, gtk::Picture, gtk::Label) {
    let picture = gtk::Picture::new();
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_size_request(size, size);
    picture.add_css_class("art");
    picture.set_overflow(gtk::Overflow::Hidden);
    let no_art = gtk::Label::new(Some("♪"));
    no_art.add_css_class("no-art");
    no_art.set_size_request(size, size);
    no_art.set_overflow(gtk::Overflow::Hidden);
    no_art.set_accessible_role(gtk::AccessibleRole::Presentation);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&picture));
    overlay.add_overlay(&no_art);
    overlay.set_halign(gtk::Align::Start);
    overlay.set_valign(gtk::Align::Start);
    (overlay, picture, no_art)
}

fn show_art(picture: &gtk::Picture, no_art: &gtk::Label, album: &Album, size: i32) {
    no_art.set_visible(!album.has_art);
    load_art(picture, album, size as u32);
}

fn css(t: &Theme) -> String {
    let c = |k| t.str(k).to_string();
    let n = |k| t.num(k);
    format!(
        r#"
window, .main {{ background-color: {base}; color: {text}; font-size: {body}px; }}
.raised {{ background-color: {raised}; }}
.muted {{ color: {muted}; }}
.small {{ font-size: {small}px; }}
.subtitle {{ font-size: {subtitle}px; }}
.section-title {{ font-size: {section}px; font-weight: bold; }}
.page-title {{ font-size: {page}px; font-weight: bold; }}
.header-title {{ font-size: {header}px; font-weight: bold; }}
.caption {{ font-size: {small}px; font-weight: bold; color: {muted}; }}
.tabular {{ font-feature-settings: "tnum"; }}
.warning {{ color: {warning}; }}
.playing, .playing label {{ color: {accent}; font-weight: bold; }}
button {{ background: none; border: none; box-shadow: none; color: {text};
  border-radius: {rs}px; min-height: 0; min-width: 0; padding: {s1}px {s2}px; }}
button:hover {{ background-color: {hover}; }}
button:checked {{ background-color: {selected}; }}
button.accent {{ background-color: {accent}; color: {on_accent}; font-weight: bold; padding: {s2}px {s5}px; }}
button.nav {{ padding: {s2}px {s3}px; }}
button.nav.current {{ background-color: {selected}; font-weight: bold; }}
*:focus:focus-visible {{ outline: {fw}px solid {accent}; outline-offset: {fo}px; }}
entry {{ background-color: {hover}; color: {text}; border: none; box-shadow: none;
  border-radius: {rs}px; min-height: 32px; outline: none; }}
entry:focus-within {{ outline: {fw}px solid {accent}; outline-offset: {fo}px; }}
entry placeholder {{ color: {muted}; }}
scrolledwindow, viewport, gridview, list {{ background-color: transparent; color: {text}; }}
gridview > child {{ border-radius: {rc}px; padding: {s2}px; background: none; }}
gridview > child:hover {{ background-color: {hover}; }}
gridview > child box {{ margin: 0; border-spacing: 0; }}
button.card, button.card:hover, button.track, button.track:hover {{ padding: 0; background: none; font-weight: inherit; color: inherit; }}
button.track {{ outline-offset: -{fw}px; }}
row {{ border-radius: {rs}px; padding: {s1}px {s2}px; outline-offset: -{fw}px; }}
row:hover {{ background-color: {hover}; }}
row:selected {{ background-color: {selected}; color: {text}; }}
row.disc {{ padding-top: {s4}px; }}
.art {{ border-radius: {rc}px; background-color: {hover}; }}
.art.small-art {{ border-radius: {rs}px; }}
.no-art {{ background-color: {selected}; color: {muted}; border-radius: {rc}px; font-size: {page}px; }}
scale trough {{ background-color: {selected}; min-height: 4px; border-radius: 2px; border: none; }}
scale highlight {{ background-color: {text}; border-radius: 2px; border: none; margin: 0; min-height: 4px; }}
scale:hover highlight {{ background-color: {accent}; }}
scale slider {{ background: {text}; min-width: 12px; min-height: 12px; border-radius: 6px;
  margin: -4px; box-shadow: none; border: none; }}
popover > contents {{ background-color: {raised}; color: {text}; border-radius: {rc}px; }}
popover modelbutton:hover, popover row:hover {{ background-color: {hover}; }}
"#,
        base = c("base_bg"),
        raised = c("raised_bg"),
        hover = c("hover"),
        selected = c("selected"),
        text = c("text"),
        muted = c("muted"),
        accent = c("accent"),
        on_accent = c("on_accent"),
        warning = c("warning"),
        small = n("font_small"),
        body = n("font_body"),
        subtitle = n("font_subtitle"),
        section = n("font_section"),
        page = n("font_page"),
        header = n("font_header"),
        rs = n("radius_small"),
        rc = n("radius_card"),
        fw = n("focus_width"),
        fo = n("focus_offset"),
        s1 = t.space(0),
        s2 = t.space(1),
        s3 = t.space(2),
        s4 = t.space(3),
        s5 = t.space(4),
    )
}

impl App {
    fn play(self: &Rc<Self>, album_id: usize, track: usize) {
        let album = &self.albums[album_id];
        let Some(t) = album.tracks.get(track) else { return };
        self.playing.set(Some((album_id, track)));
        self.position.set(0);
        self.paused.set(false);
        let b = &self.bar;
        b.title.set_text(&t.title);
        b.title.set_tooltip_text(Some(&t.title));
        let artist = if t.artist.is_empty() { album.display_artist() } else { &t.artist };
        b.subtitle.set_text(&format!("{artist} - {}", album.title));
        b.subtitle.set_tooltip_text(Some(&format!("{artist} - {}", album.title)));
        b.seek.set_range(0.0, t.seconds as f64);
        b.seek.set_value(0.0);
        b.position.set_text("0:00");
        b.length.set_text(&time(t.seconds));
        self.set_play_icon();
        show_art(&b.art, &b.no_art, album, self.theme.num("art_bar"));
        self.mark_playing();
    }

    fn set_play_icon(&self) {
        let (icon, name) = if self.paused.get() || self.playing.get().is_none() {
            ("media-playback-start-symbolic", "Play")
        } else {
            ("media-playback-pause-symbolic", "Pause")
        };
        self.bar.play.set_icon_name(icon);
        self.bar.play.set_tooltip_text(Some(name));
        self.bar.play.update_property(&[gtk::accessible::Property::Label(name)]);
    }

    fn toggle(self: &Rc<Self>) {
        match self.playing.get() {
            None => self.play(0, 0),
            Some(_) => {
                self.paused.set(!self.paused.get());
                self.set_play_icon();
            }
        }
    }

    fn step(self: &Rc<Self>, by: isize) {
        if let Some((a, t)) = self.playing.get() {
            let next = t as isize + by;
            if next >= 0 && (next as usize) < self.albums[a].tracks.len() {
                self.play(a, next as usize);
            }
        }
    }

    fn tick(self: &Rc<Self>) {
        let Some((a, t)) = self.playing.get() else { return };
        if self.paused.get() {
            return;
        }
        let pos = self.position.get() + 1;
        if pos >= self.albums[a].tracks[t].seconds {
            self.step(1);
            return;
        }
        self.position.set(pos);
        self.bar.seek.set_value(pos as f64);
        self.bar.position.set_text(&time(pos));
    }

    fn mark_playing(&self) {
        let playing = self.playing.get();
        for r in self.detail_rows.borrow().iter() {
            let on = playing == self.detail_album.get().map(|a| (a, r.track));
            if on {
                r.row.add_css_class("playing");
                r.number.set_text("▶");
            } else {
                r.row.remove_css_class("playing");
                let n = self.albums[self.detail_album.get().unwrap()].tracks[r.track].number;
                r.number.set_text(&n.to_string());
            }
        }
    }

    fn open_album(self: &Rc<Self>, album_id: usize) {
        let page = self.detail_page(album_id);
        self.detail_scroll.set_child(Some(&page));
        self.detail_scroll.vadjustment().set_value(0.0);
        self.stack.set_visible_child_name("detail");
        self.mark_playing();
    }

    fn detail_page(self: &Rc<Self>, album_id: usize) -> gtk::Box {
        let t = &self.theme;
        let album = &self.albums[album_id];
        let page = gtk::Box::new(gtk::Orientation::Vertical, t.space(4));
        page.set_margin_top(t.space(5));
        page.set_margin_bottom(t.space(5));
        page.set_margin_start(t.space(5));
        page.set_margin_end(t.space(5));

        let header = gtk::Box::new(gtk::Orientation::Horizontal, t.space(4));
        let size = t.num("art_header");
        let (art, picture, no_art) = art_box(size);
        show_art(&picture, &no_art, album, size);
        header.append(&art);
        let info = gtk::Box::new(gtk::Orientation::Vertical, t.space(1));
        info.set_valign(gtk::Align::End);
        info.append(&label("ALBUM", &["caption"]));
        let title = label(&album.title, &["header-title"]);
        cut(&title, 2);
        title.set_tooltip_text(Some(&album.title));
        info.append(&title);
        let year = if album.year > 0 { format!(" - {}", album.year) } else { String::new() };
        info.append(&label(&format!("{}{year}", album.display_artist()), &["subtitle"]));
        info.append(&label(&album.summary(), &["muted"]));
        info.set_hexpand(true);
        header.append(&info);
        page.append(&header);

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
        let play = text_button("Play");
        play.add_css_class("accent");
        let app = self.clone();
        play.connect_clicked(move |_| app.play(album_id, 0));
        actions.append(&play);
        let shuffle = text_button("Shuffle");
        let app = self.clone();
        shuffle.connect_clicked(move |_| {
            let n = app.albums[album_id].tracks.len();
            app.play(album_id, (glib::random_int() as usize) % n);
        });
        actions.append(&shuffle);
        actions.append(&text_button("Add to queue"));
        actions.append(&icon_button("view-more-symbolic", "More"));
        page.append(&actions);

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.update_property(&[gtk::accessible::Property::Label("Tracks")]);
        let mixed = album.mixed_artists();
        let multi_disc = album.disc_count() > 1;
        let mut rows = Vec::new();
        let mut disc = 0;
        for (i, track) in album.tracks.iter().enumerate() {
            if multi_disc && track.disc != disc {
                disc = track.disc;
                let header = gtk::ListBoxRow::new();
                header.set_activatable(false);
                header.set_selectable(false);
                header.set_focusable(false);
                header.add_css_class("disc");
                header.set_child(Some(&label(&format!("Disc {disc}"), &["caption"])));
                list.append(&header);
            }
            // A button for the same reason as the album cards: rows have no AT-SPI action.
            let row = gtk::ListBoxRow::new();
            row.set_activatable(false);
            row.set_focusable(false);
            let button = gtk::Button::new();
            button.add_css_class("track");
            let app = self.clone();
            button.connect_clicked(move |_| app.play(album_id, i));
            let line = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
            let number = label(&track.number.to_string(), &["muted", "tabular"]);
            number.set_size_request(28, -1);
            number.set_xalign(1.0);
            line.append(&number);
            let name = label(&track.title, &[]);
            cut(&name, 1);
            name.set_tooltip_text(Some(&track.title));
            line.append(&name);
            if mixed {
                let artist = label(&track.artist, &["muted"]);
                artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
                artist.set_max_width_chars(1);
                artist.set_size_request(200, -1);
                artist.set_tooltip_text(Some(&track.artist));
                line.append(&artist);
            }
            let length = label(&time(track.seconds), &["muted", "tabular"]);
            length.set_xalign(1.0);
            length.set_size_request(48, -1);
            line.append(&length);
            button.set_child(Some(&line));
            row.set_child(Some(&button));
            let who = if mixed { format!(", {}", track.artist) } else { String::new() };
            let name = format!("{} {}{who}, {}", track.number, track.title, time(track.seconds));
            button.update_property(&[gtk::accessible::Property::Label(&name)]);
            row.update_property(&[gtk::accessible::Property::Label(&name)]);
            list.append(&row);
            rows.push(DetailRow { track: i, row, number });
        }
        page.append(&list);
        self.detail_album.set(Some(album_id));
        *self.detail_rows.borrow_mut() = rows;
        page
    }
}

fn top_bar(t: &Theme) -> (gtk::Box, gtk::Button, gtk::Button) {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
    bar.add_css_class("raised");
    bar.set_size_request(-1, t.num("topbar_height"));
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
    inner.set_margin_start(t.space(2));
    inner.set_margin_end(t.space(2));
    inner.set_hexpand(true);
    inner.set_valign(gtk::Align::Center);
    let back = icon_button("go-previous-symbolic", "Back");
    let forward = icon_button("go-next-symbolic", "Forward");
    inner.append(&back);
    inner.append(&forward);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search your library...   /"));
    search.set_width_chars(40);
    search.set_margin_start(t.space(4));
    inner.append(&search);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    inner.append(&spacer);
    inner.append(&icon_button("open-menu-symbolic", "Menu"));
    bar.append(&inner);
    (bar, back, forward)
}

fn sidebar(t: &Theme) -> gtk::Box {
    let side = gtk::Box::new(gtk::Orientation::Vertical, t.space(0));
    side.add_css_class("raised");
    side.set_size_request(t.num("sidebar_width"), -1);
    side.set_hexpand(false);
    side.set_margin_top(0);
    let inner = gtk::Box::new(gtk::Orientation::Vertical, t.space(0));
    inner.set_margin_top(t.space(2));
    inner.set_margin_start(t.space(2));
    inner.set_margin_end(t.space(2));
    let nav = |text: &str| {
        let b = text_button(text);
        b.add_css_class("nav");
        if let Some(l) = b.child().and_downcast::<gtk::Label>() {
            l.set_xalign(0.0);
        }
        b
    };
    inner.append(&nav("Home"));
    let library = nav("Library");
    library.add_css_class("current");
    inner.append(&library);
    let problems = gtk::Button::new();
    problems.add_css_class("nav");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let l = label("Problems", &[]);
    l.set_hexpand(true);
    line.append(&l);
    line.append(&label("12", &["warning"]));
    problems.set_child(Some(&line));
    problems.update_property(&[gtk::accessible::Property::Label("Problems, 12")]);
    inner.append(&problems);
    let heading = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    heading.set_margin_top(t.space(4));
    heading.set_margin_start(t.space(2));
    let caption = label("PLAYLISTS", &["caption"]);
    caption.set_hexpand(true);
    heading.append(&caption);
    heading.append(&icon_button("list-add-symbolic", "New playlist"));
    inner.append(&heading);
    for name in ["Road trip", "Work", "    Focus", "    Coding", "Running"] {
        inner.append(&nav(name));
    }
    side.append(&inner);
    side
}

fn bottom_bar(t: &Theme) -> (gtk::Box, Bar, gtk::Button, gtk::Button) {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, t.space(3));
    root.add_css_class("raised");
    root.set_size_request(-1, t.num("bottombar_height"));
    let center_box = gtk::CenterBox::new();
    center_box.set_hexpand(true);
    center_box.set_margin_start(t.space(3));
    center_box.set_margin_end(t.space(3));

    let left = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
    left.set_valign(gtk::Align::Center);
    left.set_size_request(320, -1);
    let size = t.num("art_bar");
    let (art, picture, no_art) = art_box(size);
    picture.add_css_class("small-art");
    no_art.add_css_class("small-art");
    no_art.set_visible(true);
    left.append(&art);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_valign(gtk::Align::Center);
    let title = label("Nothing playing", &[]);
    cut(&title, 1);
    title.set_widget_name("now-playing-title");
    title.update_property(&[gtk::accessible::Property::Description("Now playing title")]);
    let subtitle = label("", &["muted", "small"]);
    cut(&subtitle, 1);
    text.append(&title);
    text.append(&subtitle);
    text.set_hexpand(true);
    left.append(&text);
    center_box.set_start_widget(Some(&left));

    let middle = gtk::Box::new(gtk::Orientation::Vertical, t.space(0));
    middle.set_valign(gtk::Align::Center);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
    buttons.set_halign(gtk::Align::Center);
    let prev = icon_button("media-skip-backward-symbolic", "Previous");
    let play = icon_button("media-playback-start-symbolic", "Play");
    let next = icon_button("media-skip-forward-symbolic", "Next");
    buttons.append(&icon_button("media-playlist-shuffle-symbolic", "Shuffle"));
    buttons.append(&prev);
    buttons.append(&play);
    buttons.append(&next);
    buttons.append(&icon_button("media-playlist-repeat-symbolic", "Repeat"));
    middle.append(&buttons);
    let seek_line = gtk::Box::new(gtk::Orientation::Horizontal, t.space(2));
    let position = label("0:00", &["muted", "small", "tabular"]);
    let seek = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    seek.set_size_request(480, -1);
    seek.set_draw_value(false);
    seek.update_property(&[gtk::accessible::Property::Label("Seek")]);
    let length = label("0:00", &["muted", "small", "tabular"]);
    seek_line.append(&position);
    seek_line.append(&seek);
    seek_line.append(&length);
    middle.append(&seek_line);
    center_box.set_center_widget(Some(&middle));

    let right = gtk::Box::new(gtk::Orientation::Horizontal, t.space(1));
    right.set_valign(gtk::Align::Center);
    right.append(&icon_button("audio-x-generic-symbolic", "Now playing"));
    right.append(&icon_button("view-list-symbolic", "Queue"));
    right.append(&icon_button("preferences-other-symbolic", "Equalizer"));
    right.append(&gtk::Image::from_icon_name("audio-volume-high-symbolic"));
    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 100.0, 1.0);
    volume.set_value(80.0);
    volume.set_size_request(100, -1);
    volume.set_draw_value(false);
    volume.update_property(&[gtk::accessible::Property::Label("Volume")]);
    right.append(&volume);
    center_box.set_end_widget(Some(&right));

    root.append(&center_box);
    let bar = Bar { art: picture, no_art, title, subtitle, play, seek, position, length };
    (root, bar, prev, next)
}

fn album_grid(app: &Rc<App>) -> gtk::Box {
    let t = &app.theme;
    let page = gtk::Box::new(gtk::Orientation::Vertical, t.space(3));
    page.set_margin_top(t.space(5));
    page.set_margin_start(t.space(5));
    page.set_margin_end(t.space(5));
    page.append(&label("Library", &["page-title"]));

    let row = gtk::Box::new(gtk::Orientation::Horizontal, t.space(1));
    let albums = gtk::ToggleButton::with_label("Albums");
    albums.set_active(true);
    let artists = gtk::ToggleButton::with_label("Artists");
    artists.set_group(Some(&albums));
    let tracks = gtk::ToggleButton::with_label("Tracks");
    tracks.set_group(Some(&albums));
    row.append(&albums);
    row.append(&artists);
    row.append(&tracks);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    row.append(&spacer);
    row.append(&label("Sort:", &["muted"]));
    let sort = gtk::DropDown::from_strings(&["Artist", "Album", "Year", "Recently added"]);
    sort.update_property(&[gtk::accessible::Property::Label("Sort")]);
    row.append(&sort);
    page.append(&row);

    let model = gio::ListStore::new::<glib::BoxedAnyObject>();
    let items: Vec<glib::BoxedAnyObject> =
        (0..app.albums.len()).map(glib::BoxedAnyObject::new).collect();
    model.extend_from_slice(&items);

    let card = t.num("art_card");
    let space = t.space(0);
    let factory = gtk::SignalListItemFactory::new();
    let a = app.clone();
    factory.connect_setup(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        // A button, not the bare cell, because GTK grid cells have no AT-SPI
        // action and cannot take focus from AT-SPI, so they cannot be opened by name.
        item.set_focusable(false);
        item.set_activatable(false);
        let button = gtk::Button::new();
        button.add_css_class("card");
        let app = a.clone();
        button.connect_clicked(move |b| {
            if let Ok(index) = b.widget_name().parse::<usize>() {
                app.open_album(index);
            }
        });
        let root = gtk::Box::new(gtk::Orientation::Vertical, space);
        root.set_size_request(card, -1);
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Start);
        let (art, _, _) = art_box(card);
        art.set_margin_bottom(space);
        root.append(&art);
        let title = label("", &[]);
        cut(&title, 2);
        title.set_yalign(0.0);
        root.append(&title);
        let artist = label("", &["muted"]);
        cut(&artist, 2);
        artist.set_yalign(0.0);
        root.append(&artist);
        root.append(&label("", &["muted", "small"]));
        button.set_child(Some(&root));
        item.set_child(Some(&button));
    });
    let a = app.clone();
    factory.connect_bind(move |_, item| {
        let item = item.downcast_ref::<gtk::ListItem>().unwrap();
        let index = *item.item().and_downcast::<glib::BoxedAnyObject>().unwrap().borrow::<usize>();
        let album = &a.albums[index];
        let button = item.child().and_downcast::<gtk::Button>().unwrap();
        button.set_widget_name(&index.to_string());
        let root = button.child().and_downcast::<gtk::Box>().unwrap();
        let art = root.first_child().and_downcast::<gtk::Overlay>().unwrap();
        let picture = art.child().and_downcast::<gtk::Picture>().unwrap();
        let no_art = art.last_child().and_downcast::<gtk::Label>().unwrap();
        show_art(&picture, &no_art, album, card);
        let title = art.next_sibling().and_downcast::<gtk::Label>().unwrap();
        title.set_text(&album.title);
        title.set_tooltip_text(Some(&album.title));
        let artist = title.next_sibling().and_downcast::<gtk::Label>().unwrap();
        artist.set_text(album.display_artist());
        let year = artist.next_sibling().and_downcast::<gtk::Label>().unwrap();
        year.set_text(&if album.year > 0 { album.year.to_string() } else { String::new() });
        let name = format!("{}, {}", album.title, album.display_artist());
        button.update_property(&[gtk::accessible::Property::Label(&name)]);
        item.set_accessible_label(&name);
    });

    let grid = gtk::GridView::new(Some(gtk::NoSelection::new(Some(model))), Some(factory));
    // GTK keeps about 32 rows of cards alive, sized for the maximum column count,
    // so this stays at what a 1920 px wide window needs.
    grid.set_max_columns(9);
    grid.update_property(&[gtk::accessible::Property::Label("Albums")]);
    app.grid_scroll.set_child(Some(&grid));
    app.grid_scroll.set_vexpand(true);
    page.append(&app.grid_scroll);
    page
}

fn autoscroll(scroll: gtk::ScrolledWindow) {
    glib::timeout_add_local_once(Duration::from_secs(2), move || {
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let adj = scroll.vadjustment();
            let next = adj.value() + adj.page_size() / 8.0;
            adj.set_value(next);
            if next + adj.page_size() >= adj.upper() {
                eprintln!("autoscroll done");
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    });
}

fn build(gtk_app: &gtk::Application, theme: Theme, extra_css: Option<PathBuf>) {
    let t = &theme;
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css(t));
    let display = gdk::Display::default().expect("display");
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    if let Some(path) = extra_css {
        let user = gtk::CssProvider::new();
        user.load_from_path(&path);
        gtk::style_context_add_provider_for_display(
            &display,
            &user,
            gtk::STYLE_PROVIDER_PRIORITY_USER,
        );
    }
    let (r, g, b) = t.rgb("base_bg");
    let dark = (r as u32 + g as u32 + b as u32) < 384;
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_icon_theme_name(Some("Adwaita"));
        settings.set_gtk_application_prefer_dark_theme(dark);
    }

    let window = gtk::ApplicationWindow::new(gtk_app);
    window.set_title(Some("Calando (GTK spike)"));
    window.set_default_size(1280, 800);
    window.set_size_request(800, 560);

    let (top, back, forward) = top_bar(t);
    let (bottom, bar, prev, next) = bottom_bar(t);
    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.add_css_class("main");

    let app = Rc::new(App {
        albums: spike_data::generate(),
        theme,
        stack: stack.clone(),
        grid_scroll: gtk::ScrolledWindow::new(),
        detail_scroll: gtk::ScrolledWindow::new(),
        bar,
        playing: Cell::new(None),
        position: Cell::new(0),
        paused: Cell::new(false),
        detail_album: Cell::new(None),
        detail_rows: RefCell::new(Vec::new()),
    });
    let t = &app.theme;

    stack.add_named(&album_grid(&app), Some("grid"));
    app.detail_scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
    stack.add_named(&app.detail_scroll, Some("detail"));
    stack.set_visible_child_name("grid");

    let s = stack.clone();
    back.connect_clicked(move |_| s.set_visible_child_name("grid"));
    let a = app.clone();
    forward.connect_clicked(move |_| {
        if a.detail_album.get().is_some() {
            a.stack.set_visible_child_name("detail");
        }
    });
    let a = app.clone();
    app.bar.play.connect_clicked(move |_| a.toggle());
    let a = app.clone();
    prev.connect_clicked(move |_| a.step(-1));
    let a = app.clone();
    next.connect_clicked(move |_| a.step(1));
    let a = app.clone();
    glib::timeout_add_seconds_local(1, move || {
        a.tick();
        glib::ControlFlow::Continue
    });

    let middle = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    middle.append(&sidebar(t));
    middle.append(&stack);
    middle.set_vexpand(true);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&top);
    root.append(&middle);
    root.append(&bottom);
    window.set_child(Some(&root));
    window.present();

    if std::env::var_os("SPIKE_AUTOSCROLL").is_some() {
        autoscroll(app.grid_scroll.clone());
    }
}

fn main() -> glib::ExitCode {
    // The system theme must not leak into the app's own look. Safe here: no
    // other threads exist yet.
    unsafe { std::env::set_var("GTK_THEME", "Adwaita") };
    let (theme, path) = match Theme::from_env() {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return glib::ExitCode::FAILURE;
        }
    };
    eprintln!("theme: {}", path.display());
    let extra_css = std::env::var_os("SPIKE_CSS").map(PathBuf::from);
    let gtk_app = gtk::Application::builder()
        .application_id("org.calando.SpikeGtk")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let theme = RefCell::new(Some(theme));
    gtk_app.connect_activate(move |a| {
        if let Some(theme) = theme.borrow_mut().take() {
            build(a, theme, extra_css.clone());
        }
    });
    gtk_app.run_with_args::<&str>(&[])
}
